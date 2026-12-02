# Monitoring agent: Grafana Alloy on the host network, root, read-only views of
# the journal, /proc, /sys, / (as /rootfs), Docker and SWAG's logs.
#
# It sends to Loki and Prometheus of the Monitoring server: over loopback when
# that runs here, else through <serverUrl>/ingest/… with the ingest token.
# Config: _alloy.nix. Labels and metric names are what monitoring/_grafana.nix
# expects; change both together.
#
# Logs: the journal minus dockerd's journald-driver copy of container output
# (each docker-<c>.service already has it on stdout), SWAG's JSON access log
# (neo-access.log, written while the agent runs), tinyauth audit and sshd
# sign-ins as events. Numbers: node exporter (+ systemd, + a textfile that maps
# units to Neo services), cAdvisor, blackbox checks of this server's apps.
{...}: {
  flake.modules.nixos.monitoring-agent = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.monitoring-agent;
      server = config.neo.services.monitoring;
      swag = config.neo.services.swag;
      tinyauth = config.neo.services.tinyauth;
      domain = swag.domain or null;
      remote = cfg.serverUrl != null && cfg.serverUrl != "";
      base = removeSuffix "/" (lib.defaultTo "" cfg.serverUrl);
      tokenSet = cfg.token != null && cfg.token != "";
      hostName =
        if cfg.name != ""
        then cfg.name
        else config.neo.core.hostname;
      swagLogs = "${swag.appdata}/log/nginx";
      swagLogsOn = swag.enabled;

      proxied = lib.neo.getProxiedServices config;

      # Host name → service, for the `service` label of access logs.
      vhosts =
        concatLists (mapAttrsToList (name: svc:
          optional (domain != null && domain != "") {
            host = "${svc.subdomain}.${domain}";
            service = name;
          }
          ++ map (d: {
            host = d;
            service = name;
          }) (svc.customDomains or []))
        proxied)
        ++ map (d: {
          host = d;
          service = "proxy";
        }) (attrNames (swag.proxyPass or {}));

      # Where an app is checked: / of its web address, or its uptimePath.
      # Behind the login, / answers with the redirect to the login page even
      # when the app is down (issue #31): an app with an uptimePath (a path it
      # answers itself, in auth.publicPaths) is checked there, 2xx only.
      appPath = name: config.neo.monitoring.apps.${name}.uptimePath or null;
      appUrl = name: svc: "https://${svc.subdomain}.${domain}${lib.defaultTo "/" (appPath name)}";
      appModule = name:
        if appPath name == null
        then "http_app"
        else "http_health";
      haveDomain = domain != null && domain != "";

      # Apps reachable from the Internet, checked at their public address: the
      # check takes the same path as a visitor.
      appTargets = optionals haveDomain (mapAttrsToList (name: svc: {
          inherit name;
          address = appUrl name svc;
          module = appModule name;
        })
        (filterAttrs (_: svc: elem "web" (svc.ingress or [])) proxied));

      # Apps that are not published to the Internet: their public address
      # cannot be checked reliably from here, because without private DNS the
      # request arrives with the server's own public address and counts as
      # ingress class `web`, which the vhost denies (SWAG answers with the Neo 404 page). They are checked at
      # SWAG's own TLS listener instead, with the app's host name as SNI and
      # Host header, which makes the request class `local`. An app that is not
      # open to the home network either (NetBird or Tailscale only) is not
      # checked: nothing on this machine may open it.
      selfTargets = optionals (haveDomain && swag.enabled) (mapAttrsToList (name: svc: {
          inherit name;
          address = "https://127.0.0.1:${toString swag.localHttpsPort}${lib.defaultTo "/" (appPath name)}";
          module = appModule name;
          # The blackbox module gets Host and SNI from it, and the `target`
          # label of the series stays the app's real address.
          vhost = "${svc.subdomain}.${domain}";
          url = appUrl name svc;
        })
        (filterAttrs (_: svc: !(elem "web" (svc.ingress or [])) && elem "local" (svc.ingress or [])) proxied));
      extraTargets =
        map (url: {
          name = url;
          address = url;
        })
        cfg.extraUptimeTargets;
      uptimeTargets = optionals cfg.uptimeChecks (appTargets ++ selfTargets ++ extraTargets);

      # neo_service_unit{service, name, kind}: which units make up which app.
      unitName = u:
        if hasInfix "." u
        then u
        else "${u}.service";
      esc = replaceStrings ["\\" "\"" "\n"] ["\\\\" "\\\"" "\\n"];
      serviceUnits = concatLists (mapAttrsToList (service: svc:
        map (u: {
          inherit service;
          name = unitName u;
          kind =
            if hasPrefix "docker-" u
            then "container"
            else "unit";
        }) (svc.systemdUnits or []))
      (filterAttrs (_: svc: (svc.enabled or false) && (svc.systemdUnits or []) != []) config.neo.services));
      textfile = pkgs.writeTextDir "neo.prom" (''
          # HELP neo_service_unit Systemd units that belong to a Neo service.
          # TYPE neo_service_unit gauge
        ''
        + concatMapStrings (u: ''
          neo_service_unit{service="${esc u.service}",name="${esc u.name}",kind="${u.kind}"} 1
        '')
        serviceUnits);

      # What this agent reports about itself to the Monitoring server
      # (agents/<source>.json there, file_sd format): its host label, and the
      # public addresses of its apps, which the Monitoring server checks as
      # well (probe_from = that server), so the apps of a machine that is
      # down still alert. Not extraUptimeTargets: those may be LAN addresses
      # (a router) that only this machine reaches. The first entry names the
      # machine even without checks.
      textfileDir = config.neo.monitoring.textfileDir;
      agentFile = pkgs.writeText "neo-agent.json" (builtins.toJSON ([
          {
            targets = [];
            labels.app_host = hostName;
          }
        ]
        ++ map (t: {
          targets = [t.address];
          labels = {
            # Unique on the server (like _alloy.nix's target names: letters, digits, _).
            name = lib.strings.sanitizeDerivationName (replaceStrings ["://" "/" ":" "." "-"] ["_" "_" "_" "_" "_"] "${source}_${t.name}");
            app = t.name;
            module = t.module or "http_app";
            app_host = hostName;
          };
        })
        (optionals cfg.uptimeChecks appTargets)));
      # The Monitoring server runs here: check the other machines' addresses too.
      central = server.enabled && cfg.uptimeChecks;

      # Checked at build time: a syntax error (e.g. from an app's strings)
      # would otherwise stop the whole agent. Argument errors still only show
      # when Alloy starts.
      alloyConfig = pkgs.runCommand "config.alloy" {nativeBuildInputs = [pkgs.grafana-alloy];} ''
        alloy validate ${alloyConfigRaw}
        cp ${alloyConfigRaw} $out
      '';
      # Scrape credentials (neo.monitoring.apps.*.metrics.*.token) are secret
      # placeholders: only the rendered env file of the container holds them.
      authTargets = filter (t: t.auth != "none") config.neo.monitoring.scrapeTargets;
      scrapeEnv = t: let
        ident = s: toUpper (replaceStrings ["-" "."] ["_" "_"] s);
      in "NEO_SCRAPE_${ident t.service}_${ident t.scrape}";
      alloyText = import ./_alloy.nix {
        inherit lib hostName vhosts uptimeTargets swagLogsOn scrapeEnv central;
        sshKeysOnly = let
          ssh = config.services.openssh;
        in
          ssh.enable && !(ssh.settings.PasswordAuthentication or true) && !(ssh.settings.KbdInteractiveAuthentication or true);
        appTargets = config.neo.monitoring.scrapeTargets;
        tokenSet = remote && tokenSet;
        lokiUrl =
          if remote
          then "${base}/ingest/loki/api/v1/push"
          else "http://127.0.0.1:${toString server.lokiPort}/loki/api/v1/push";
        prometheusUrl =
          if remote
          then "${base}/ingest/prometheus/api/v1/write"
          else "http://127.0.0.1:${toString server.prometheusPort}/api/v1/write";
      };
      alloyConfigRaw = pkgs.writeText "config.alloy" alloyText;

      # App dashboards (neo.monitoring.dashboards) go to the server's
      # apps/<source>/ directory: copied when Monitoring runs here, else PUT to
      # <serverUrl>/ingest/dashboards/<source>/<uid>.json (monitoring/swag.nix).
      # Files this source published before and no longer has are deleted.
      source = let
        s = toLower (replaceStrings [" " "_" "."] ["-" "-" "-"] hostName);
      in
        if builtins.match "[a-z0-9][a-z0-9-]*" s != null
        then s
        else "host-${substring 0 8 (builtins.hashString "sha256" hostName)}";
      dashboardDir = pkgs.runCommand "neo-app-dashboards" {} (''
          mkdir $out
        ''
        + concatStrings (mapAttrsToList (uid: d: ''
            cp ${pkgs.writeText "${uid}.json" (builtins.toJSON d)} $out/${uid}.json
          '')
          config.neo.monitoring.dashboards));
      # App alert rules (neo.monitoring.alertGroups): one file per source,
      # always sent (an empty one removes this source's rules on the server).
      alertsFile = pkgs.writeText "neo-app-alerts.json" (builtins.toJSON config.neo.monitoring.alertGroups);
      tokenFile = config.neo.core.secrets.templates."monitoring-agent-token".path;
      publishOnce =
        if remote
        then ''
          token=$(cat ${tokenFile})
          state=${cfg.appdata}/published-dashboards
          touch "$state"
          for f in ${dashboardDir}/*.json; do
            [ -e "$f" ] || continue
            curl -fsS -o /dev/null -X PUT --data-binary @"$f" -H "Authorization: Bearer $token" \
              ${base}/ingest/dashboards/${source}/"$(basename "$f")"
          done
          while read -r old; do
            [ -n "$old" ] && [ ! -e ${dashboardDir}/"$old" ] || continue
            curl -sS -o /dev/null -X DELETE -H "Authorization: Bearer $token" ${base}/ingest/dashboards/${source}/"$old" || true
          done < "$state"
          ls ${dashboardDir} > "$state"
          code=$(curl -sS -o /dev/null -w '%{http_code}' -X PUT --data-binary @${alertsFile} -H "Authorization: Bearer $token" \
            ${base}/ingest/alerts/${source}.json)
          case "$code" in
            2*) ;;
            # A Monitoring server from before app alerts: dashboards still work.
            404) echo "the Monitoring server does not take app alerts yet (update it)" >&2 ;;
            *) echo "sending alert rules failed: HTTP $code" >&2; exit 1 ;;
          esac
          code=$(curl -sS -o /dev/null -w '%{http_code}' -X PUT --data-binary @${agentFile} -H "Authorization: Bearer $token" \
            ${base}/ingest/agents/${source}.json)
          case "$code" in
            2*) ;;
            # A Monitoring server from before agent files: it falls back to the last day.
            404) echo "the Monitoring server does not take the list of checked addresses yet (update it)" >&2 ;;
            *) echo "sending the list of checked addresses failed: HTTP $code" >&2; exit 1 ;;
          esac
        ''
        else ''
          dest=${server.appdata}/apps/${source}
          install -d -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} ${server.appdata}/apps "$dest"
          for f in "$dest"/*.json; do
            [ -e "$f" ] && [ ! -e ${dashboardDir}/"$(basename "$f")" ] && rm -f "$f"
          done
          for f in ${dashboardDir}/*.json; do
            [ -e "$f" ] || continue
            cmp -s "$f" "$dest/$(basename "$f")" || install -m 0644 -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} "$f" "$dest/"
          done
          alerts=${server.appdata}/alerts
          install -d -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} "$alerts"
          cmp -s ${alertsFile} "$alerts/${source}.json" || install -m 0644 -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} ${alertsFile} "$alerts/${source}.json"
          agents=${server.appdata}/agents
          install -d -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} "$agents"
          cmp -s ${agentFile} "$agents/${source}.json" || install -m 0644 -o ${toString config.neo.core.uid} -g ${toString config.neo.core.gid} ${agentFile} "$agents/${source}.json"
        '';

      accessLogConf = ''
        # Generated by neo (monitoring-agent): JSON access log for the agent.
        log_format neo_json escape=json '{"time":"$time_iso8601","host":"$host","method":"$request_method","uri":"$uri","status":"$status","bytes":$body_bytes_sent,"request_time":$request_time,"remote_addr":"$remote_addr","referer":"$http_referer","user_agent":"$http_user_agent"}';
        access_log /config/log/nginx/neo-access.log neo_json;
      '';
      accessLogPath = "${swag.appdata}/nginx/conf.d/neo-access-log.conf";
    in {
      config = mkMerge [
        (mkIf cfg.enabled {
          assertions = [
            {
              assertion = remote || server.enabled;
              message = "neo.services.monitoring-agent: set serverUrl to your Monitoring server, or turn on Monitoring (services.monitoring) on this server.";
            }
            {
              assertion = !remote || tokenSet;
              message = "neo.services.monitoring-agent.token: set the ingest token of your Monitoring server (its Monitoring settings, Ingest token).";
            }
            {
              assertion = !(lib.neo.secrets.hasPlaceholder alloyText) && all (t: t.token != "" && !(hasInfix t.token alloyText)) authTargets;
              message = "monitoring-agent: a scrape credential is empty or would be written into config.alloy (store). Credentials go through neo.monitoring.apps.<service>.metrics.<scrape>.token only.";
            }
            {
              assertion = !remote || hasPrefix "https://" base || hasPrefix "http://" base;
              message = "neo.services.monitoring-agent.serverUrl must start with https:// (e.g. https://grafana.example.com).";
            }
          ];

          neo.core.containerDirs.alloy = [cfg.appdata];

          virtualisation.oci-containers.containers.alloy = {
            image = cfg.containers.alloy;
            user = "0:0";
            cmd = [
              "run"
              "--server.http.listen-addr=127.0.0.1:${toString cfg.port}"
              "--storage.path=/var/lib/alloy/data"
              "--disable-reporting"
              "/etc/alloy/config.alloy"
            ];
            volumes =
              [
                "${cfg.appdata}:/var/lib/alloy/data"
                "${alloyConfig}:/etc/alloy/config.alloy:ro"
                # neo.prom (copied in preStart) and what other units write there.
                "${textfileDir}:/etc/neo-textfile:ro"
                "/var/log/journal:/var/log/journal:ro"
                "/run/log/journal:/run/log/journal:ro"
                "/etc/machine-id:/etc/machine-id:ro"
                "/:/rootfs:ro,rslave"
                "/sys:/sys:ro"
                "/var/lib/docker:/var/lib/docker:ro"
                "/dev/disk:/dev/disk:ro"
                "/var/run/docker.sock:/var/run/docker.sock:ro"
                # cAdvisor reads containers through Docker's containerd.
                "/run/docker/containerd/containerd.sock:/run/containerd/containerd.sock:ro"
                "/run/dbus/system_bus_socket:/run/dbus/system_bus_socket:ro"
              ]
              ++ optional swagLogsOn "${swagLogs}:/var/log/swag:ro"
              # Other machines' agent files: their addresses are checked from here too.
              ++ optional central "${server.appdata}/agents:/etc/neo-agents:ro";
            environment.TZ = config.neo.core.timeZone;
            networks = ["host"];
            extraOptions = ["--pid=host" "--cgroupns=host"];
          };

          # neo.prom changes with the configuration: this script changes with it,
          # so a switch restarts the agent as before.
          systemd.services.docker-alloy.preStart = mkAfter (''
              mkdir -p ${textfileDir}
              install -m 0644 ${textfile}/neo.prom ${textfileDir}/neo.prom.tmp
              mv -f ${textfileDir}/neo.prom.tmp ${textfileDir}/neo.prom
            ''
            + optionalString central (lib.neo.mkEnsureDirs config [server.appdata "${server.appdata}/agents"]));

          neo.core.secrets.templates."monitoring-agent-token" = mkIf (remote && tokenSet) {
            content = cfg.token;
            mode = "0400";
          };

          # Long-running: publishes now (new dashboards or alerts restart it) and
          # every hour, so the server heals after a reset or a missed upload.
          systemd.services.monitoring-agent-publish = {
            description = "Send this server's app dashboards and alert rules to Monitoring";
            wantedBy = ["multi-user.target"];
            after = ["network-online.target"] ++ optional (!remote) "docker-grafana.service";
            wants = ["network-online.target"];
            path = [pkgs.coreutils pkgs.curl pkgs.diffutils];
            serviceConfig = {
              Type = "simple";
              Restart = "always";
              RestartSec = 60;
            };
            script = let
              once = pkgs.writeShellScript "monitoring-agent-publish-once" ''
                set -euo pipefail
                ${publishOnce}
              '';
            in ''
              while true; do
                if ${once}; then
                  echo "published $(ls ${dashboardDir} | wc -l) dashboard(s) and ${toString (length (attrNames config.neo.monitoring.alertGroups))} alert group(s) as ${source}"
                  sleep 3600
                else
                  echo "publishing failed, retrying in 5 minutes" >&2
                  sleep 300
                fi
              done
            '';
          };

          neo.core.secrets.containerEnv.alloy = let
            env =
              optionalAttrs (remote && tokenSet) {
                NEO_INGEST_TOKEN = cfg.token;
              }
              // listToAttrs (map (t: nameValuePair (scrapeEnv t) t.token) authTargets);
          in
            mkIf (env != {}) env;
        })

        # Sign-in events: tinyauth's audit stream, as JSON the agent parses.
        # Guarded here: containers.tinyauth.* would create the container even
        # with tinyauth off.
        (mkIf (cfg.enabled && tinyauth.enabled) {
          virtualisation.oci-containers.containers.tinyauth.environment = {
            TINYAUTH_LOG_JSON = "true";
            TINYAUTH_LOG_STREAMS_AUDIT_ENABLED = "true";
          };
        })

        # SWAG keeps conf.d across restarts: write or remove the access log conf.
        (mkIf swag.enabled {
          systemd.services.docker-swag.preStart = mkAfter (
            if cfg.enabled
            then
              lib.neo.mkActivationScriptForFile config {
                filePath = accessLogPath;
                content = accessLogConf;
              }
            else "rm -f ${accessLogPath}"
          );
        })
      ];
    };
}
