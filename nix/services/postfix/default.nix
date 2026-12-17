{...}: {
  flake.modules.nixos.postfix = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.postfix;
      swag = config.neo.services.swag;
      domain = swag.domain or null;
      hostname = lib.neo.publicHost config cfg;
      port = 587;
      chain = "neo-postfix";
      login = name:
        if hasInfix "@" name
        then name
        else "${name}@${toString domain}";
      validName = name: builtins.match "[A-Za-z0-9._@-]+" name != null;
      allows = place: elem place cfg.ingress;
      allPlaces = all allows lib.neo.ingressVariants;
      netbird = config.neo.services.netbird.enabled or false;
      tailscale = config.neo.services.tailscale.enabled or false;
      places = [
        {
          place = "netbird";
          ranges = lib.neo.netbirdRanges config;
        }
        {
          place = "tailscale";
          ranges = ["100.64.0.0/10" "fd7a:115c:a1e0::/48"];
        }
        {
          place = "local";
          ranges = ["10.0.0.0/8" "172.16.0.0/12" "192.168.0.0/16" "127.0.0.0/8" "::1/128" "fc00::/7" "fe80::/10"];
        }
      ];
      tool = range:
        if hasInfix ":" range
        then "ip6tables"
        else "iptables";
      target = place:
        if allows place
        then "nixos-fw-accept"
        else "RETURN";
      placeRules = concatMapStrings (p:
        concatMapStrings (r: "${tool r} -A ${chain} -s ${r} -j ${target p.place}\n") p.ranges)
      places;
      unhook = ''
        ip46tables -D nixos-fw -p tcp --dport ${toString port} -j ${chain} 2>/dev/null || true
        ip46tables -F ${chain} 2>/dev/null || true
        ip46tables -X ${chain} 2>/dev/null || true
      '';
      initScript = pkgs.writeText "neo-postfix-init.sh" ''
        postconf -M# smtp/inet
      '';
    in {
      config = mkIf cfg.enabled {
        assertions =
          [
            {
              assertion = swag.enabled && domain != null && domain != "";
              message = "neo.services.postfix needs SWAG with a domain: it uses SWAG's certificate for mail.<domain>.";
            }
            {
              assertion = cfg.senderDomains != [];
              message = "neo.services.postfix.senderDomains must list at least one domain.";
            }
          ]
          ++ mapAttrsToList (name: _: {
            assertion = validName name;
            message = "neo.services.postfix.clients.\"${name}\": use only letters, digits, dots, hyphens, underscores and @.";
          })
          cfg.clients;

        warnings =
          optional (cfg.clients == {}) "Postfix is on, but Allowed senders is empty: it refuses every email."
          ++ optional (cfg.ingress == []) "Postfix is on, but Reachable from is empty: no server can send through it.";

        neo.core.containerDirs.postfix = [
          cfg.appdata
          "${cfg.appdata}/spool"
        ];

        networking.firewall = mkMerge [
          {
            extraCommands = ''
              ${unhook}
              ip46tables -N ${chain}
              ${placeRules}${optionalString (allows "web") "ip46tables -A ${chain} -j nixos-fw-accept\n"}
              ip46tables -A nixos-fw -p tcp --dport ${toString port} -j ${chain}
            '';
            extraStopCommands = unhook;
          }
          (mkIf allPlaces {allowedTCPPorts = [port];})
          (mkIf (!allPlaces && allows "netbird" && netbird) {
            interfaces.${config.services.netbird.clients.default.interface or "wt0"}.allowedTCPPorts = [port];
          })
          (mkIf (!allPlaces && allows "tailscale" && tailscale) {
            interfaces.${config.services.tailscale.interfaceName}.allowedTCPPorts = [port];
          })
        ];

        neo.exposure.ports.postfix = {
          inherit port;
          protocol = "tcp";
          label = "Mail relay for your other servers";
          service = "postfix";
          login = "One password per sender, encrypted connection only";
        };

        neo.core.secrets.containerEnv.postfix =
          optionalAttrs (cfg.clients != {}) {
            SMTPD_SASL_USERS = concatStringsSep "," (mapAttrsToList (name: c: "${login name}:${c.password}") cfg.clients);
          }
          // optionalAttrs (cfg.relayHost != "" && cfg.relayUsername != "") {
            RELAYHOST_PASSWORD = cfg.relayPassword;
          };

        virtualisation.oci-containers.containers.postfix = {
          image = cfg.containers.postfix;
          networks = ["host"];
          environment =
            {
              TZ = config.neo.core.timeZone;
              ALLOWED_SENDER_DOMAINS = concatStringsSep " " cfg.senderDomains;
              POSTFIX_myhostname = toString hostname;
              POSTFIX_mynetworks = "127.0.0.1/32";
              POSTFIX_smtpd_client_restrictions = "permit_sasl_authenticated,reject";
              POSTFIX_smtpd_sender_restrictions = "reject_non_fqdn_sender,check_sender_access lmdb:/etc/postfix/allowed_senders,reject";
              POSTFIX_smtpd_relay_restrictions = "permit_sasl_authenticated,reject";
              POSTFIX_smtpd_recipient_restrictions = "reject_non_fqdn_recipient,reject_unknown_recipient_domain,permit_sasl_authenticated,reject";
              POSTFIX_smtpd_tls_cert_file = "/swag/keys/cert.crt";
              POSTFIX_smtpd_tls_key_file = "/swag/keys/cert.key";
              POSTFIX_smtpd_tls_security_level = "encrypt";
              POSTFIX_smtpd_tls_auth_only = "yes";
              POSTFIX_smtpd_client_auth_rate_limit = "10";
              POSTFIX_smtp_tls_security_level = "may";
            }
            // optionalAttrs (cfg.relayHost != "") {
              RELAYHOST = "[${cfg.relayHost}]:${toString cfg.relayPort}";
            }
            // optionalAttrs (cfg.relayHost != "" && cfg.relayUsername != "") {
              RELAYHOST_USERNAME = cfg.relayUsername;
            };
          volumes = [
            "${cfg.appdata}/spool:/var/spool/postfix"
            "${swag.appdata}/keys:/swag/keys:ro"
            "${swag.appdata}/etc/letsencrypt:/swag/etc/letsencrypt:ro"
            "${initScript}:/docker-init.d/neo.sh:ro"
          ];
        };
      };
    };
}
