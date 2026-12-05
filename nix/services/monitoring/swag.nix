# proxy.conf already sets Upgrade/Connection and proxy timeouts — do not re-set them.
{...}: {
  flake.modules.nixos.monitoring-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.monitoring;
    tokenSet = lib.neo.isSet cfg.ingestToken;
    authOn = cfg.auth.enabled && config.neo.services.tinyauth.enabled;
    check = lib.neo.secrets.swagSnippet config "monitoring-ingest" ''
      if ($http_authorization != "Bearer ${cfg.ingestToken}") {
        return 401;
      }
    '';
    guard =
      if tokenSet
      then check.include
      else "return 403;";
    ingest = path: app: port: target: ''
      location = ${path} {
        ${guard}
        ${lib.neo.swagUpstream {
        inherit app port;
        # After the `set`s: `break` ends the rewrite directives.
        extra = "rewrite ^ ${target} break;\n";
      }}
      }
    '';
    davLocation = regex: alias: maxBody: createPath: ''
      location ~ "${regex}" {
        ${guard}
        limit_except PUT DELETE {
          deny all;
        }
        client_max_body_size ${maxBody};
        alias ${alias};
        dav_methods PUT DELETE;${lib.optionalString createPath "\n  create_full_put_path on;"}
        dav_access user:rw group:r all:r;
      }'';
  in {
    config.neo.core.secrets.templates = lib.mkIf (cfg.enabled && tokenSet) check.templates;

    # Guarded on SWAG too: a definition under containers.swag would create the container with SWAG off.
    config.systemd.services = lib.mkIf (cfg.enabled && config.neo.services.swag.enabled) {
      docker-swag.preStart = lib.mkAfter (lib.neo.mkEnsureDirs config [cfg.appdata "${cfg.appdata}/apps" "${cfg.appdata}/alerts" "${cfg.appdata}/agents"]);
    };
    config.virtualisation.oci-containers.containers = lib.mkIf (cfg.enabled && config.neo.services.swag.enabled) {
      swag.volumes = [
        "${cfg.appdata}/apps:/neo-app-dashboards"
        "${cfg.appdata}/alerts:/neo-app-alerts"
        "${cfg.appdata}/agents:/neo-agents"
      ];
    };

    config.neo.services.monitoring.proxyConf = lib.mkDefault (lib.neo.mkSwagServer {
      inherit cfg;
      body = ''
        ${ingest "/ingest/loki/api/v1/push" "loki" 3100 "/loki/api/v1/push"}
        ${ingest "/ingest/prometheus/api/v1/write" "prometheus" 9090 "/api/v1/write"}
        # App dashboards from other machines' agents: PUT/DELETE
        # <source>/<uid>.json into apps/ (WebDAV), which Grafana provisions.
        # Quoted: an unquoted `{` in the regex would end the location.
        ${davLocation ''^/ingest/dashboards/(?<neo_src>[a-z0-9][a-z0-9-]{0,62})/(?<neo_dash>app-[a-z0-9-]{1,36}\.json)$'' "/neo-app-dashboards/$neo_src/$neo_dash" "8m" true}
        # App alert rules from other machines' agents: one JSON file per source.
        ${davLocation ''^/ingest/alerts/(?<neo_alert_src>[a-z0-9][a-z0-9-]{0,62})\.json$'' "/neo-app-alerts/$neo_alert_src.json" "4m" false}
        # What each agent reports about itself: its host label and the
        # addresses it checks (agents/<source>.json, monitoring/default.nix).
        ${davLocation ''^/ingest/agents/(?<neo_agent_src>[a-z0-9][a-z0-9-]{0,62})\.json$'' "/neo-agents/$neo_agent_src.json" "1m" false}
        location /ingest/ {
          return 404;
        }

        location / {
          ${lib.neo.swagUpstream {
          app = "grafana";
          port = 3000;
          # Grafana trusts Remote-User: without the login in front, never pass on a header the visitor sent.
          extra = lib.optionalString (!authOn) ''
            proxy_set_header Remote-User "";
            proxy_set_header Remote-Email "";
            proxy_set_header Remote-Name "";
          '';
        }}
          ${lib.neo.authBlock config cfg}
        }

        ${lib.neo.authLocations config cfg}
      '';
    });
  };
}
