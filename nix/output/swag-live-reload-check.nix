# Regression: config, app, network, geo, ingress, fail2ban, monitoring-agent,
# and swagSnippet secret changes must reload SWAG live via swag-config.service
# (or ExecReload) without changing docker-swag.service or restarting unrelated
# containers. Real container changes (image, CrowdSec) must still restart it.
{
  config,
  inputs,
  lib,
  ...
}: let
  e = import ./_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  check = import ./_check.nix {inherit lib;};

  common = {
    neo.services = {
      swag = {
        enabled = true;
        domain = "example.com";
        email = "admin@example.com";
      };
      tinyauth.enabled = true;
      neo.enabled = true;
      filebrowser.enabled = true;
    };
  };

  evalCfg = extra:
    (e.evalNeo {modules = [common extra];}).config;

  base = evalCfg {};

  changed = evalCfg {
    neo.access.defaultGeo.countryWhitelist = ["CH" "DE"];
    neo.services = {
      swag = {
        email = lib.mkForce "certs@example.com";
        onlySubdomains = false;
        autoBan = {
          banTime = 900;
          ignoreIps = ["203.0.113.7"];
        };
        proxyPass."extra.example.com" = "http://192.168.1.50:8080";
      };
      tinyauth.ingress = ["local" "tailscale"];
      pastebin = {
        enabled = true;
        customDomains = ["paste.example.org"];
        geo.countryBlacklist = ["RU"];
      };
      # Uses lib.neo.secrets.swagSnippet (reloadUnits = ["docker-swag.service"]).
      dufs = {
        enabled = true;
        username = "alice";
        password = "test-password-1234";
      };
      monitoring-agent = {
        enabled = true;
        serverUrl = "https://monitoring.example.com";
        token = "agent-token-1234567890";
      };
    };
  };

  crowdsecOn = evalCfg {
    neo.services.swag.crowdsec.enabled = true;
  };

  # Everything systemd/switch-to-configuration compares to decide whether a unit
  # must restart (excluding reloadTriggers, which trigger `systemctl reload`).
  unitRestartShape = u:
    builtins.unsafeDiscardStringContext (builtins.toJSON {
      inherit
        (u)
        script
        preStart
        postStart
        preStop
        postStop
        environment
        after
        wants
        requires
        partOf
        bindsTo
        restartTriggers
        ;
      serviceConfig = u.serviceConfig;
    });

  baseSwag = base.systemd.services.docker-swag;
  changedSwag = changed.systemd.services.docker-swag;
  crowdsecSwag = crowdsecOn.systemd.services.docker-swag;

  baseUnrelated = base.systemd.services.docker-filebrowser;
  changedUnrelated = changed.systemd.services.docker-filebrowser;

  baseConfigUnit = base.systemd.services.swag-config;
  changedConfigUnit = changed.systemd.services.swag-config;

  problems =
    lib.optional (unitRestartShape baseSwag != unitRestartShape changedSwag)
    "docker-swag.service changed when only apps/routes/geo/fail2ban/monitoring-agent/swagSnippet changed (would cause ~36s container restart instead of 0s nginx reload)"
    ++ lib.optional (unitRestartShape baseUnrelated != unitRestartShape changedUnrelated)
    "docker-filebrowser.service changed when another service/network was added (neo-docker-network script leaked into container preStart)"
    ++ lib.optional (unitRestartShape baseConfigUnit == unitRestartShape changedConfigUnit)
    "swag-config.service did not change when SWAG config changed"
    ++ lib.optional (unitRestartShape baseSwag == unitRestartShape crowdsecSwag)
    "docker-swag.service did not change when CrowdSec was enabled (DOCKER_MODS change must still restart container)"
    ++ lib.optional (!(baseSwag.serviceConfig ? ExecReload))
    "docker-swag.service is missing ExecReload"
    ++ lib.optional ((baseSwag.serviceConfig.ExecStartPost or []) == [])
    "docker-swag.service is missing ExecStartPost (swag-attach-networks)"
    ++ lib.optional ((changedSwag.restartTriggers or []) != [])
    "docker-swag.service has restartTriggers on swagSnippet change; expected reloadTriggers only"
    ++ lib.optional ((changedSwag.reloadTriggers or []) == [])
    "docker-swag.service has no reloadTriggers when dufs swagSnippet is active";
in {
  perSystem = {pkgs, ...}: {
    checks.swag-live-reload =
      pkgs.runCommand "swag-live-reload" {
        nativeBuildInputs = [
          pkgs.coreutils
          pkgs.diffutils
          pkgs.findutils
          pkgs.gawk
          pkgs.gnugrep
          pkgs.gnused
        ];
      } ''
        set -euo pipefail
        ${lib.optionalString (problems != []) ''
          echo "FAIL swag-live-reload:" >&2
          ${lib.concatMapStrings (p: "echo ${lib.escapeShellArg "  - ${p}"} >&2\n") problems}
          exit 1
        ''}

        # Runtime check of swag-config.sh: atomic sync, stale file cleanup,
        # preservation of certificates / stock SWAG files / neo-secrets / .sample.
        tmp=$(mktemp -d)
        appdata="$tmp/appdata"
        tree1="$tmp/tree1"
        tree2="$tmp/tree2"

        mkdir -p \
          "$appdata/etc/letsencrypt/live/example.com" \
          "$appdata/keys/letsencrypt" \
          "$appdata/nginx/proxy-confs" \
          "$appdata/nginx/site-confs" \
          "$appdata/nginx/conf.d" \
          "$appdata/nginx/neo-secrets" \
          "$appdata/www/neo-404/p"

        echo "LIVE-CERT" > "$appdata/etc/letsencrypt/live/example.com/fullchain.pem"
        echo "LIVE-KEY" > "$appdata/keys/letsencrypt/privkey.pem"
        echo 'ORIGURL="example.com"' > "$appdata/.donoteditthisfile.conf"
        echo "STOCK-NGINX" > "$appdata/nginx/nginx.conf"
        echo "STOCK-PROXY" > "$appdata/nginx/proxy.conf"
        echo "STOCK-SAMPLE" > "$appdata/nginx/proxy-confs/app.subdomain.conf.sample"
        echo "SECRET-LINE" > "$appdata/nginx/neo-secrets/dufs-auth.conf"
        echo "UNMANAGED-CONFD" > "$appdata/nginx/conf.d/custom.conf"
        echo "STALE-APP" > "$appdata/nginx/proxy-confs/removed.subdomain.conf"
        echo "STALE-SITE" > "$appdata/nginx/site-confs/old.example.com.conf"
        echo "STALE-ACCESS-LOG" > "$appdata/nginx/conf.d/neo-access-log.conf"

        mkdir -p "$tree1/nginx/proxy-confs" "$tree1/nginx/site-confs" "$tree1/nginx/conf.d" "$tree1/fail2ban" "$tree1/www/neo-404/p" "$tree1/neo"
        echo "PASTEBIN" > "$tree1/nginx/proxy-confs/pastebin.subdomain.conf"
        echo "DEFAULT" > "$tree1/nginx/site-confs/default.conf"
        echo "REALIP" > "$tree1/nginx/conf.d/real-ip.conf"
        echo "LOG1" > "$tree1/nginx/conf.d/neo-access-log.conf"
        echo "JAIL1" > "$tree1/fail2ban/jail.local"
        echo "404HTML" > "$tree1/www/neo-404/p/index.html"
        printf 'URL=example.com\nSUBDOMAINS=pastebin\n' > "$tree1/neo/swag-domains.env"
        printf 'app-pastebin\n' > "$tree1/neo/swag-networks.list"

        APPDATA="$appdata" \
        CONFIG_TREE="$tree1" \
        NEO_UID="$(id -u)" \
        NEO_GID="$(id -g)" \
        CONTAINER_NAME="swag" \
        NETWORK_SCRIPT="/bin/true" \
        RELOAD_SCRIPT="/bin/true" \
        EXPECT_URL="example.com" \
        EXPECT_SUBDOMAINS="pastebin" \
        EXPECT_EXTRA_DOMAINS="" \
        EXPECT_ONLY_SUBDOMAINS="true" \
        EXPECT_CERTPROVIDER="letsencrypt" \
        SWAG_CONFIG_SYNC_ONLY=1 \
        bash ${../services/swag/swag-config.sh}

        test "$(cat "$appdata/nginx/proxy-confs/pastebin.subdomain.conf")" = "PASTEBIN"
        test "$(cat "$appdata/nginx/site-confs/default.conf")" = "DEFAULT"
        test "$(cat "$appdata/nginx/conf.d/neo-access-log.conf")" = "LOG1"
        test "$(cat "$appdata/www/neo-404/p/index.html")" = "404HTML"
        test ! -e "$appdata/nginx/proxy-confs/removed.subdomain.conf"
        test ! -e "$appdata/nginx/site-confs/old.example.com.conf"
        # Protected files untouched
        test "$(cat "$appdata/etc/letsencrypt/live/example.com/fullchain.pem")" = "LIVE-CERT"
        test "$(cat "$appdata/keys/letsencrypt/privkey.pem")" = "LIVE-KEY"
        test "$(cat "$appdata/.donoteditthisfile.conf")" = 'ORIGURL="example.com"'
        test "$(cat "$appdata/nginx/nginx.conf")" = "STOCK-NGINX"
        test "$(cat "$appdata/nginx/proxy.conf")" = "STOCK-PROXY"
        test "$(cat "$appdata/nginx/proxy-confs/app.subdomain.conf.sample")" = "STOCK-SAMPLE"
        test "$(cat "$appdata/nginx/neo-secrets/dufs-auth.conf")" = "SECRET-LINE"
        test "$(cat "$appdata/nginx/conf.d/custom.conf")" = "UNMANAGED-CONFD"

        # Second sync drops neo-access-log.conf: manifest cleanup removes it, keeps custom.conf.
        cp -a "$tree1" "$tree2"
        rm -f "$tree2/nginx/conf.d/neo-access-log.conf"

        APPDATA="$appdata" \
        CONFIG_TREE="$tree2" \
        NEO_UID="$(id -u)" \
        NEO_GID="$(id -g)" \
        CONTAINER_NAME="swag" \
        NETWORK_SCRIPT="/bin/true" \
        RELOAD_SCRIPT="/bin/true" \
        EXPECT_URL="example.com" \
        EXPECT_SUBDOMAINS="pastebin" \
        EXPECT_EXTRA_DOMAINS="" \
        EXPECT_ONLY_SUBDOMAINS="true" \
        EXPECT_CERTPROVIDER="letsencrypt" \
        SWAG_CONFIG_SYNC_ONLY=1 \
        bash ${../services/swag/swag-config.sh}

        test ! -e "$appdata/nginx/conf.d/neo-access-log.conf"
        test "$(cat "$appdata/nginx/conf.d/custom.conf")" = "UNMANAGED-CONFD"
        test "$(cat "$appdata/etc/letsencrypt/live/example.com/fullchain.pem")" = "LIVE-CERT"

        rm -rf "$tmp"
        echo "ok swag-live-reload (docker-swag & docker-filebrowser invariant, sync & cleanup verified)"
        touch "$out"
      '';
  };
}
