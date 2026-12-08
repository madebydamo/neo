{...}: {
  flake.modules.nixos.monitoring = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.monitoring;
      hermes = config.neo.services.hermes;
      uidgid = "${toString config.neo.core.uid}:${toString config.neo.core.gid}";
      grafanaDir = "${cfg.appdata}/grafana";
      prometheusDir = "${cfg.appdata}/prometheus";
      lokiDir = "${cfg.appdata}/loki";

      # Shared only with SWAG: Loki and Prometheus have no authentication and Grafana trusts Remote-User.
      network = lib.neo.docker.serviceNetwork "monitoring";

      alertsOn = cfg.assistantAlerts && hermes.enabled;
      hermesSecretPath = "/etc/grafana/neo/hermes-webhook.secret";
      telegramTokenPath = "/etc/grafana/neo/telegram-bot.token";
      deliver =
        if lib.neo.isSet hermes.telegramBotToken && hermes.telegramAllowedUserId != []
        then "telegram"
        else "log";
      criticalOn = alertsOn && cfg.criticalAlertsDirect && deliver == "telegram";
      criticalReceiver = "Assistant and Telegram";

      grafanaLib = import ./_grafana.nix {inherit lib;};
      yaml = pkgs.formats.yaml {};

      datasources = yaml.generate "datasources.yaml" {
        apiVersion = 1;
        deleteDatasources = [];
        datasources = [
          {
            name = "Prometheus";
            uid = "prometheus";
            type = "prometheus";
            access = "proxy";
            url = "http://prometheus:9090";
            isDefault = true;
            editable = false;
            jsonData.timeInterval = "30s";
          }
          {
            name = "Loki";
            uid = "loki";
            type = "loki";
            access = "proxy";
            url = "http://loki:3100";
            editable = false;
            jsonData.maxLines = 5000;
          }
        ];
      };

      appsDir = "${cfg.appdata}/apps";

      # Grafana reads alert rule files only at start and keeps rules a file dropped: app rules go in through the API.
      alertsDir = "${cfg.appdata}/alerts";
      appsFolder = "neo-apps";
      alertSyncScript = getExe (pkgs.writeShellApplication {
        name = "grafana-app-alerts-sync";
        runtimeInputs = [pkgs.docker pkgs.jq pkgs.coreutils pkgs.gnused];
        runtimeEnv = {
          NEO_ALERTS_DIR = alertsDir;
          NEO_APPS_FOLDER = appsFolder;
          NEO_GRAFANA_API = "http://127.0.0.1:3000";
          NEO_ALERT_MERGE_JQ = "${./alert-sync-merge.jq}";
        };
        text = builtins.readFile ./grafana-api.sh + builtins.readFile ./alert-sync.sh;
      });

      agentsDir = "${cfg.appdata}/agents";
      expectedHostsScript = getExe (pkgs.writeShellApplication {
        name = "monitoring-expected-hosts";
        runtimeInputs = [pkgs.jq pkgs.coreutils];
        runtimeEnv = {
          NEO_AGENTS_DIR = agentsDir;
          NEO_METRICS_OUT = "${config.neo.monitoring.textfileDir}/neo-monitoring-hosts.prom";
        };
        text = builtins.readFile ./expected-hosts.sh;
      });

      dashboardDirs = pkgs.runCommand "neo-grafana-dashboards" {} (''
          mkdir $out
        ''
        + concatStrings (mapAttrsToList (uid: _: ''
            mkdir $out/${uid}
          '')
          grafanaLib.folders)
        + concatStrings (mapAttrsToList (name: d: ''
            cp ${pkgs.writeText "${name}.json" (builtins.toJSON d.dashboard)} $out/${d.folder}/${name}.json
          '')
          grafanaLib.dashboards));

      provider = name: folder: folderUid: updateIntervalSeconds: path: {
        inherit name folder folderUid updateIntervalSeconds;
        type = "file";
        disableDeletion = false;
        allowUiUpdates = false;
        options.path = path;
      };
      dashboardProviders = yaml.generate "dashboards.yaml" {
        apiVersion = 1;
        providers =
          mapAttrsToList (uid: f: provider uid f.title uid 60 "/var/lib/neo-dashboards/${uid}") grafanaLib.folders
          ++ [(provider "apps" "Apps" "neo-apps" 30 "/var/lib/neo-apps")];
      };

      alertRules = let
        groups = groupBy (r: "${r.folderUID}/${r.ruleGroup}") grafanaLib.alertRules;
      in
        yaml.generate "rules.yaml" {
          apiVersion = 1;
          groups =
            mapAttrsToList (_: rules: let
              r0 = head rules;
            in {
              orgId = 1;
              name = r0.ruleGroup;
              folder = grafanaLib.folders.${r0.folderUID}.title;
              interval = "1m";
              rules = map (r: removeAttrs r ["folderUID" "ruleGroup" "orgID"]) rules;
            })
            groups;
        };

      policy = pkgs.writeText "policy.json" (builtins.toJSON {
        receiver = "Assistant";
        group_by = ["grafana_folder" "alertname" "host"];
        group_wait = "30s";
        group_interval = "5m";
        repeat_interval = "12h";
        routes = optional criticalOn {
          receiver = criticalReceiver;
          object_matchers = [["severity" "=" "critical"]];
        };
      });

      seedScript = getExe (pkgs.writeShellApplication {
        name = "grafana-seed";
        runtimeInputs = [pkgs.docker pkgs.jq pkgs.systemd];
        runtimeEnv = {
          NEO_GRAFANA_API = "http://127.0.0.1:3000";
          NEO_FOLDERS_FILE = pkgs.writeText "grafana-folders.json" (builtins.toJSON (mapAttrs (_: f: f.title) grafanaLib.folders));
          NEO_CRITICAL_ON = boolToString criticalOn;
          NEO_POLICY_FILE = optionalString alertsOn "${policy}";
        };
        text = builtins.readFile ./grafana-api.sh + builtins.readFile ./grafana-seed.sh;
      });

      watchLoop = dir: script: ''
        while true; do
          if ${script}; then wait=3600; else wait=60; fi
          inotifywait -qq -t "$wait" -e close_write,moved_to,delete ${dir} || true
          sleep 2
        done
      '';

      # Signed like Hermes' generic V1 webhook. No link: Telegram would preview Grafana's home page under every alert.
      alertTitle = ''{{ if eq .Status "firing" }}🔴 {{ .CommonLabels.alertname }}{{ else }}✅ Resolved: {{ .CommonLabels.alertname }}{{ end }}'';
      alertBody = ''{{ range .Alerts }}{{ if eq .Status "resolved" }}(resolved) {{ end }}{{ or .Annotations.summary .Labels.alertname }}{{ "\n" }}{{ end }}'';
      hermesReceiver = uid: {
        inherit uid;
        type = "webhook";
        disableResolveMessage = false;
        settings = {
          url = "http://host.docker.internal:${toString hermes.webhook.port}/webhooks/grafana";
          httpMethod = "POST";
          hmacConfig = {
            secret = "$__file{${hermesSecretPath}}";
            header = "X-Webhook-Signature";
          };
          title = alertTitle;
          message = alertBody;
        };
      };
      # Plain text: a summary may contain < or &, which Telegram rejects in HTML mode.
      telegramReceiver = {
        uid = "neo-telegram";
        type = "telegram";
        disableResolveMessage = false;
        settings = {
          bottoken = "$__file{${telegramTokenPath}}";
          chatid = toString (head hermes.telegramAllowedUserId);
          parse_mode = "None";
          message = "${alertTitle}\n${alertBody}";
        };
      };
      contactPoints = yaml.generate "contact-points.yaml" {
        apiVersion = 1;
        contactPoints =
          [
            {
              orgId = 1;
              name = "Assistant";
              receivers = [(hermesReceiver "neo-hermes")];
            }
          ]
          ++ optional criticalOn {
            orgId = 1;
            name = criticalReceiver;
            receivers = [(hermesReceiver "neo-hermes-critical") telegramReceiver];
          };
      };

      provisioning = pkgs.runCommand "neo-grafana-provisioning" {} ''
        mkdir -p $out/datasources $out/dashboards $out/alerting $out/plugins $out/notifiers
        cp ${datasources} $out/datasources/neo.yaml
        cp ${dashboardProviders} $out/dashboards/neo.yaml
        cp ${alertRules} $out/alerting/rules.yaml
        ${optionalString alertsOn "cp ${contactPoints} $out/alerting/contact-points.yaml"}
      '';

      lokiConfig = yaml.generate "loki.yaml" {
        auth_enabled = false;
        server = {
          http_listen_port = 3100;
          grpc_listen_port = 9096;
          log_level = "warn";
        };
        common = {
          instance_addr = "127.0.0.1";
          path_prefix = "/loki";
          storage.filesystem = {
            chunks_directory = "/loki/chunks";
            rules_directory = "/loki/rules";
          };
          replication_factor = 1;
          ring.kvstore.store = "inmemory";
        };
        schema_config.configs = [
          {
            from = "2024-01-01";
            store = "tsdb";
            object_store = "filesystem";
            schema = "v13";
            index = {
              prefix = "index_";
              period = "24h";
            };
          }
        ];
        limits_config = {
          retention_period = "${toString (cfg.logRetentionDays * 24)}h";
          allow_structured_metadata = true;
          volume_enabled = true;
          # "by (path)" / "by (ip)" panels group over many values.
          max_query_series = 10000;
          reject_old_samples = true;
          reject_old_samples_max_age = "168h";
          ingestion_rate_mb = 16;
          ingestion_burst_size_mb = 32;
        };
        ingester.max_chunk_age = "24h";
        compactor = {
          working_directory = "/loki/compactor";
          retention_enabled = true;
          delete_request_store = "filesystem";
        };
        pattern_ingester.enabled = true;
        analytics.reporting_enabled = false;
      };

      prometheusConfig = yaml.generate "prometheus.yml" {
        global = {
          scrape_interval = "30s";
          evaluation_interval = "30s";
        };
        scrape_configs = [];
      };
    in {
      config = mkIf cfg.enabled {
        assertions = [
          {
            assertion = config.neo.services.swag.enabled;
            message = "neo.services.monitoring needs SWAG (services.swag.enabled) for Grafana and the ingest endpoints.";
          }
        ];

        neo.core.containerDirs.grafana = [cfg.appdata grafanaDir appsDir alertsDir];
        neo.core.containerDirs.prometheus = [cfg.appdata prometheusDir];
        neo.core.containerDirs.loki = [cfg.appdata lokiDir];

        neo.core.secrets.templates."grafana-telegram-token" = mkIf criticalOn {
          content = hermes.telegramBotToken;
          owner = "homeserver";
          group = "homeserver";
          mode = "0400";
          restartUnits = ["docker-grafana.service"];
        };

        virtualisation.oci-containers.containers = {
          grafana = {
            image = cfg.containers.grafana;
            user = uidgid;
            volumes =
              [
                "${grafanaDir}:/var/lib/grafana"
                "${provisioning}:/etc/grafana/provisioning:ro"
                "${dashboardDirs}:/var/lib/neo-dashboards:ro"
                "${appsDir}:/var/lib/neo-apps:ro"
              ]
              ++ optional alertsOn "${hermes.webhook.secretFile}:${hermesSecretPath}:ro"
              ++ optional criticalOn "${config.neo.core.secrets.templates."grafana-telegram-token".path}:${telegramTokenPath}:ro";
            environment = {
              TZ = config.neo.core.timeZone;
              GF_SERVER_ROOT_URL = lib.neo.publicUrl config cfg;
              GF_PATHS_DATA = "/var/lib/grafana";
              GF_PATHS_PROVISIONING = "/etc/grafana/provisioning";
              # SWAG sets Remote-User after the tinyauth subrequest and clears it when login is off (swag.nix).
              GF_AUTH_PROXY_ENABLED = "true";
              GF_AUTH_PROXY_HEADER_NAME = "Remote-User";
              GF_AUTH_PROXY_HEADER_PROPERTY = "username";
              GF_AUTH_PROXY_HEADERS = "Email:Remote-Email Name:Remote-Name";
              GF_AUTH_PROXY_AUTO_SIGN_UP = "true";
              GF_AUTH_PROXY_ENABLE_LOGIN_TOKEN = "false";
              GF_AUTH_DISABLE_LOGIN_FORM = "true";
              GF_AUTH_DISABLE_SIGNOUT_MENU = "true";
              GF_USERS_ALLOW_SIGN_UP = "false";
              GF_USERS_AUTO_ASSIGN_ORG_ROLE = "Admin";
              GF_SECURITY_DISABLE_INITIAL_ADMIN_CREATION = "true";
              GF_ANALYTICS_REPORTING_ENABLED = "false";
              GF_ANALYTICS_CHECK_FOR_UPDATES = "false";
              GF_ANALYTICS_CHECK_FOR_PLUGIN_UPDATES = "false";
              GF_NEWS_NEWS_FEED_ENABLED = "false";
              GF_UNIFIED_ALERTING_ENABLED = "true";
            };
            networks = [network] ++ optional alertsOn lib.neo.docker.hostNetwork;
            extraOptions = optional alertsOn "--add-host=host.docker.internal:${lib.neo.docker.hostGateway}";
          };

          prometheus = {
            image = cfg.containers.prometheus;
            user = uidgid;
            cmd = [
              "--config.file=/etc/prometheus/prometheus.yml"
              "--storage.tsdb.path=/prometheus"
              "--storage.tsdb.retention.time=${toString cfg.metricRetentionDays}d"
              "--web.enable-remote-write-receiver"
              "--web.console.libraries=/usr/share/prometheus/console_libraries"
              "--web.console.templates=/usr/share/prometheus/consoles"
            ];
            volumes = [
              "${prometheusDir}:/prometheus"
              "${prometheusConfig}:/etc/prometheus/prometheus.yml:ro"
            ];
            ports = ["127.0.0.1:${toString cfg.prometheusPort}:9090"];
          };

          loki = {
            image = cfg.containers.loki;
            user = uidgid;
            cmd = ["-config.file=/etc/loki/neo.yaml"];
            volumes = [
              "${lokiDir}:/loki"
              "${lokiConfig}:/etc/loki/neo.yaml:ro"
            ];
            ports = ["127.0.0.1:${toString cfg.lokiPort}:3100"];
          };
        };

        systemd.services.grafana-seed = lib.neo.mkSetupService {
          inherit pkgs;
          name = "grafana-seed";
          description = "Set Grafana's home dashboard and alert routing while they are defaults";
          containers = ["grafana"];
          retryInterval = 15;
          script = seedScript;
        };

        systemd.services.grafana-app-alerts = {
          description = "Put the apps' alert rules into Grafana";
          wantedBy = ["multi-user.target"];
          after = ["docker-grafana.service"];
          requires = ["docker-grafana.service"];
          partOf = ["docker-grafana.service"];
          path = [pkgs.docker pkgs.jq pkgs.coreutils pkgs.gnused pkgs.inotify-tools];
          serviceConfig = {
            Type = "simple";
            Restart = "always";
            RestartSec = 30;
            RuntimeDirectory = "grafana-app-alerts";
          };
          script = watchLoop alertsDir alertSyncScript;
        };

        systemd.services.monitoring-expected-hosts = {
          description = "List the machines Monitoring expects to hear from";
          wantedBy = ["multi-user.target"];
          after = ["local-fs.target" "systemd-tmpfiles-setup.service"];
          path = [pkgs.coreutils pkgs.inotify-tools];
          serviceConfig = {
            Type = "simple";
            Restart = "always";
            RestartSec = 30;
          };
          script = ''
            ${lib.neo.mkEnsureDirs config [cfg.appdata agentsDir]}
            ${watchLoop agentsDir expectedHostsScript}
          '';
        };

        neo.services.hermes.webhook.routes = mkIf alertsOn {
          grafana =
            {inherit deliver;}
            // (
              if cfg.assistantInvestigates && deliver != "log"
              then {
                skills = ["neo-monitoring"];
                # Webhook turns get only web tools by default; looking into an alert needs the terminal.
                toolsets = ["terminal"];
                prompt = ''
                  Grafana alert ({status}). Find out what is broken on this homeserver: check the unit, target or
                  container named in the labels, its recent logs and whether it already recovered (commands and APIs
                  in the neo-monitoring skill). Read only: do not restart or change anything.

                  Your reply is a Telegram message to the owner and must be at most two short lines, no headings,
                  no lists, no Markdown: what is broken (app and host), then the cause in a few words if you found
                  one. Add a fix only when it is one obvious step. If it already recovered, say so in one line.
                  If the status is resolved, reply only "✅ <alert name> resolved".

                  {__raw__}
                '';
              }
              else {
                deliver_only = deliver != "log";
                prompt = ''
                  {title}
                  {message}
                '';
              }
            );
        };
      };
    };
}
