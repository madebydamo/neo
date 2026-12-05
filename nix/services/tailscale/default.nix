# Tailscale service implementation.
{...}: {
  flake.modules.nixos.tailscale = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.tailscale;
    in {
      config = mkIf cfg.enabled (mkMerge [
        {
          services.tailscale.enable = true;

          neo.core.secrets.templates = mkIf (cfg.authKey != null) {
            "tailscale-auth-key" = {
              content = "${cfg.authKey}\n";
              mode = "0600";
            };
          };

          # Blocking setup (lib.neo.mkSetupService): neo-host-dns and
          # tailscale-split-dns order After= it and need the tailnet up.
          # systemd restarts it on failure (no in-script retry loop).
          systemd.services.tailscale-up =
            lib.neo.mkSetupService {
              inherit pkgs;
              name = "tailscale-up";
              description = "Configure Tailscale with user settings";
              blocking = true;
              retryInterval = null;
              after = [
                "tailscaled.service"
                "network.target"
              ];
              wantedBy = ["tailscaled.service"];
              script = getExe (pkgs.writeShellApplication {
                name = "tailscale-up";
                runtimeInputs = [config.services.tailscale.package pkgs.gnugrep];
                runtimeEnv = {
                  NEO_AUTH_KEY_FILE = optionalString (cfg.authKey != null) config.neo.core.secrets.templates."tailscale-auth-key".path;
                  NEO_FLAGS = concatStringsSep "\n" (
                    optional (!cfg.acceptDns) "--accept-dns=false"
                    ++ optional cfg.acceptRoutes "--accept-routes"
                    ++ optional cfg.advertiseExitNode "--advertise-exit-node"
                    ++ optional (cfg.advertiseRoutes != []) "--advertise-routes=${concatStringsSep "," cfg.advertiseRoutes}"
                    ++ optional (cfg.exitNode != null) "--exit-node=${cfg.exitNode}"
                    ++ optional cfg.exitNodeAllowLanAccess "--exit-node-allow-lan-access"
                    ++ ["--hostname=${cfg.hostname}"]
                    ++ optional (cfg.loginServer != "https://controlplane.tailscale.com") "--login-server=${cfg.loginServer}"
                    ++ optional cfg.ssh "--ssh"
                  );
                };
                text = builtins.readFile ./up.sh;
              });
              serviceConfig = {
                RestartSec = 5;
                StartLimitBurst = 3;
                StartLimitIntervalSec = 300;
              };
            }
            # Settings changes apply at the next start (boot), as when up.sh lived in /etc.
            // {restartIfChanged = false;};
        }
        (mkIf cfg.splitDns (let
          names = lib.neo.localDnsNamesFromConfig config;
          namesFile = pkgs.writeText "tailscale-split-dns-names" (
            concatStringsSep "\n" names
            + optionalString (names != []) "\n"
          );
          iface = config.services.tailscale.interfaceName;
        in {
          assertions = [
            {
              assertion = (config.neo.services.swag.domain or null) != null;
              message = "neo.services.tailscale.splitDns requires services.swag.domain (the zone served on the tailnet).";
            }
          ];

          systemd.tmpfiles.rules = [
            "d /run/tailscale-split-dns 0755 root root -"
          ];

          services.dnsmasq = {
            enable = true;
            resolveLocalQueries = false;
            alwaysKeepRunning = true;
            settings = {
              bind-interfaces = true;
              except-interface = "lo";
              no-resolv = true;
              no-hosts = true;
              conf-dir = "/run/tailscale-split-dns";
            };
          };

          networking.firewall.interfaces.${iface} = {
            allowedTCPPorts = [53];
            allowedUDPPorts = [53];
          };
          neo.exposure.ports = let
            dns = protocol: {
              port = 53;
              inherit protocol;
              interface = iface;
              label = "App names for Tailscale devices";
              service = "tailscale";
              login = "Only devices in your Tailscale network";
              open = true;
            };
          in {
            tailscale-dns-tcp = dns "tcp";
            tailscale-dns-udp = dns "udp";
          };

          # Wants, not Requires: stopping tailscale-split-dns (it BindsTo
          # tailscaled, and the Tailscale target stops tailscaled) must not
          # take dnsmasq down with it. dnsmasq is host DNS; its zone is under
          # /run and its leases are under /var/lib/dnsmasq, not Neo appdata.
          systemd.services.dnsmasq = {
            after = ["tailscale-split-dns.service"];
            wants = ["tailscale-split-dns.service"];
          };

          # Blocking setup (lib.neo.mkSetupService): Before=dnsmasq so boot
          # writes the zone first. systemd restarts it until tailscale has an IP.
          systemd.services.tailscale-split-dns = lib.neo.mkSetupService {
            inherit pkgs;
            name = "tailscale-split-dns";
            description = "Generate Tailscale split-DNS dnsmasq zone from tailnet IPs";
            blocking = true;
            retryInterval = null;
            after = [
              "tailscale-up.service"
              "tailscaled.service"
            ];
            wants = ["tailscale-up.service"];
            bindsTo = ["tailscaled.service"];
            before = ["dnsmasq.service"];
            wantedBy = [
              "multi-user.target"
              "tailscaled.service"
            ];
            unitConfig.StartLimitIntervalSec = 0;
            serviceConfig = {
              RestartSec = 5;
              StartLimitIntervalSec = 0;
              # Oneshot default is infinity. A stuck start holds
              # neo-tailscale.target in its activating job.
              TimeoutStartSec = "1min";
            };
            script = getExe (pkgs.writeShellApplication {
              name = "tailscale-split-dns";
              runtimeInputs = [config.services.tailscale.package pkgs.coreutils pkgs.systemd];
              runtimeEnv.NEO_NAMES_FILE = namesFile;
              text = builtins.readFile ./split-dns.sh;
            });
          };
        }))
      ]);
    };
}
