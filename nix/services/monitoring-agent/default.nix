# Labels and metric names (_alloy.nix) are what monitoring/_grafana.nix expects: change both together.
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
      remote = lib.neo.isSet cfg.serverUrl;
      base = removeSuffix "/" (lib.defaultTo "" cfg.serverUrl);
      tokenSet = lib.neo.isSet cfg.token;
      hostName =
        if cfg.name != ""
        then cfg.name
        else config.neo.core.hostname;
      swagLogs = "${swag.appdata}/log/nginx";
      swagLogsOn = swag.enabled;

      proxied = lib.neo.getProxiedServices config;

      vhosts =
        concatLists (mapAttrsToList (name: svc:
          optional haveDomain {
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

      # Behind the login / answers with the redirect even when the app is down: an app with an uptimePath is checked there.
      appPath = name: config.neo.monitoring.apps.${name}.uptimePath or null;
      appUrl = name: svc: "https://${svc.subdomain}.${domain}${lib.defaultTo "/" (appPath name)}";
      appModule = name:
        if appPath name == null
        then "http_app"
        else "http_health";
      haveDomain = lib.neo.isSet domain;

      appTargets = optionals haveDomain (mapAttrsToList (name: svc: {
          inherit name;
          address = appUrl name svc;
          module = appModule name;
        })
        (filterAttrs (_: svc: elem "web" (svc.ingress or [])) proxied));

      # Apps not open to the web: checked at SWAG's TLS listener with their host name as SNI and Host (class local); NetBird/Tailscale-only apps are not checked.
      selfTargets = optionals (haveDomain && swag.enabled) (mapAttrsToList (name: svc: {
          inherit name;
          address = "https://127.0.0.1:${toString swag.localHttpsPort}${lib.defaultTo "/" (appPath name)}";
          module = appModule name;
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

      # Host label and public app addresses for the Monitoring server, which checks them too (not extraUptimeTargets: may be LAN-only).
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
            name = targetName "${source}_${t.name}";
            app = t.name;
            module = t.module or "http_app";
            app_host = hostName;
          };
        })
        (optionals cfg.uptimeChecks appTargets)));
      central = server.enabled && cfg.uptimeChecks;

      # Validated at build time: a syntax error (e.g. from an app's strings) would stop the whole agent.
      alloyConfig = pkgs.runCommand "config.alloy" {nativeBuildInputs = [pkgs.grafana-alloy];} ''
        alloy validate ${alloyConfigRaw}
        cp ${alloyConfigRaw} $out
      '';
      authTargets = filter (t: t.auth != "none") config.neo.monitoring.scrapeTargets;
      scrapeEnv = t: "NEO_SCRAPE_${toUpper (ident t.service)}_${toUpper (ident t.scrape)}";
      # Target names end up in the job label: letters, digits and _ only.
      targetName = n: lib.strings.sanitizeDerivationName (replaceStrings ["://" "/" ":" "." "-"] ["_" "_" "_" "_" "_"] n);
      ident = replaceStrings ["-" "."] ["_" "_"];
      alloyText = import ./_alloy.nix {
        inherit lib hostName vhosts uptimeTargets swagLogsOn scrapeEnv central targetName ident;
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
      # Always sent: an empty file removes this source's rules on the server.
      alertsFile = pkgs.writeText "neo-app-alerts.json" (builtins.toJSON config.neo.monitoring.alertGroups);
      tokenFile = config.neo.core.secrets.templates."monitoring-agent-token".path;
      publishOnce = getExe (pkgs.writeShellApplication {
        name = "monitoring-agent-publish-once";
        runtimeInputs = [pkgs.coreutils pkgs.curl pkgs.diffutils];
        runtimeEnv = {
          NEO_REMOTE = optionalString remote "1";
          NEO_BASE = base;
          NEO_SOURCE = source;
          NEO_DASHBOARD_DIR = dashboardDir;
          NEO_ALERTS_FILE = alertsFile;
          NEO_AGENT_FILE = agentFile;
          NEO_TOKEN_FILE = optionalString remote tokenFile;
          NEO_STATE = "${cfg.appdata}/published-dashboards";
          NEO_SERVER_APPDATA = server.appdata;
          NEO_UID = toString config.neo.core.uid;
          NEO_GID = toString config.neo.core.gid;
        };
        text = builtins.readFile ./publish.sh;
      });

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
                "${textfileDir}:/etc/neo-textfile:ro"
                "/var/log/journal:/var/log/journal:ro"
                "/run/log/journal:/run/log/journal:ro"
                "/etc/machine-id:/etc/machine-id:ro"
                "/:/rootfs:ro,rslave"
                "/sys:/sys:ro"
                "/var/lib/docker:/var/lib/docker:ro"
                "/dev/disk:/dev/disk:ro"
                "/var/run/docker.sock:/var/run/docker.sock:ro"
                "/run/docker/containerd/containerd.sock:/run/containerd/containerd.sock:ro"
                "/run/dbus/system_bus_socket:/run/dbus/system_bus_socket:ro"
              ]
              ++ optional swagLogsOn "${swagLogs}:/var/log/swag:ro"
              ++ optional central "${server.appdata}/agents:/etc/neo-agents:ro";
            environment.TZ = config.neo.core.timeZone;
            networks = ["host"];
            extraOptions = ["--pid=host" "--cgroupns=host"];
          };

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
            script = ''
              while true; do
                if ${publishOnce}; then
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

        # Guarded here: containers.tinyauth.* would create the container even with tinyauth off.
        (mkIf (cfg.enabled && tinyauth.enabled) {
          virtualisation.oci-containers.containers.tinyauth.environment = {
            TINYAUTH_LOG_JSON = "true";
            TINYAUTH_LOG_STREAMS_AUDIT_ENABLED = "true";
          };
        })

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
