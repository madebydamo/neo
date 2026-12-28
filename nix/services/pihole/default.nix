{...}: {
  flake.modules.nixos.pihole = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.pihole;
      piholeData = cfg.appdata;
      splitDnsActive = lib.neo.splitDnsActive config;
      # NetBird's resolver binds port 53 on a loopback address, which a wildcard publish would take.
      netbirdDnsActive = lib.neo.netbirdDnsActive config;
      names = lib.neo.localDnsNamesFromConfig config;
      # Exact host-record per name: dnsmasq's `address=/domain/ip` is a wildcard
      # that would also hijack unrelated subdomains hosted on another server.
      dnsMasqLines = concatStringsSep ";" (
        map (n: "host-record=${n},${cfg.localIP}") names
      );
    in {
      config = mkIf cfg.enabled {
        assertions = [
          {
            assertion = !(splitDnsActive && cfg.localIP == null);
            message = "neo.services.pihole.localIP must be set when Tailscale split DNS is enabled, so Pi-hole binds only the LAN address and leaves the Tailscale IP for dnsmasq.";
          }
          {
            assertion = !(netbirdDnsActive && cfg.localIP == null);
            message = "neo.services.pihole.localIP must be set when NetBird's \"Use NetBird DNS\" is on, so Pi-hole binds only the LAN address and leaves port 53 on loopback for NetBird's resolver.";
          }
        ];

        neo.core.containerDirs.pihole = [
          piholeData
        ];

        networking.firewall = {
          allowedTCPPorts = [53];
          allowedUDPPorts = [53];
        };
        neo.exposure.ports = let
          dns = protocol: {
            port = 53;
            inherit protocol;
            label = "DNS with ad blocking for your home";
            service = "pihole";
            login = "None: answers every device that asks";
            open = true;
          };
        in {
          pihole-dns-tcp = dns "tcp";
          pihole-dns-udp = dns "udp";
        };

        neo.core.secrets.containerEnv.pihole.FTLCONF_webserver_api_password = cfg.webPassword;

        virtualisation.oci-containers.containers.pihole = {
          image = cfg.containers.pihole;
          environment =
            {
              TZ = config.neo.core.timeZone;
              FTLCONF_dns_listeningMode = "ALL";
              FTLCONF_dns_upstreams = cfg.upstream;
            }
            // optionalAttrs (cfg.localIP != null) {
              FTLCONF_misc_dnsmasq_lines = dnsMasqLines;
            };
          volumes = [
            "${piholeData}:/etc/pihole"
          ];
          ports = lib.neo.piholeDnsPublishPorts {
            splitDnsActive = splitDnsActive || netbirdDnsActive;
            localIP = cfg.localIP;
          };
          extraOptions = lib.neo.dockerHealthOptions {
            cmd = "dig +short +norecurse +retry=0 @127.0.0.1 pi.hole || exit 1";
            interval = "30s";
            timeout = "5s";
            retries = 3;
          };
        };

        systemd.services."pihole-update-gravity" = {
          description = "Update Pi-hole gravity lists";
          serviceConfig = {
            Type = "oneshot";
            ExecStart = "${pkgs.docker}/bin/docker exec pihole pihole updateGravity";
          };
        };

        systemd.timers."pihole-update-gravity" = {
          wantedBy = ["timers.target"];
          timerConfig = {
            OnCalendar = "03:00";
            Persistent = true;
          };
        };
      };
    };
}
