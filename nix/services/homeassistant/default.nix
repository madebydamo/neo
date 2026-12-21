# Bridge networking on app-homeassistant by default: the app stays isolated
# from other services, at the cost of local discovery (mDNS, SSDP). `discovery`
# switches to host networking; SWAG then reaches it through neo-host, and the
# firewall keeps the port closed to everyone else. With it, TCP 1400 is open to
# the local network for Sonos event callbacks.
{...}: {
  flake.modules.nixos.homeassistant = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib;
    let
      cfg = config.neo.services.homeassistant;
      appdata = cfg.appdata;
      # Only SWAG shares the app's network, and every Docker network is a /24 of
      # this pool, so trusting the pool trusts SWAG whichever /24 it gets.
      configure = pkgs.writeShellApplication {
        name = "homeassistant-config";
        runtimeInputs = [pkgs.coreutils pkgs.gnugrep pkgs.gawk pkgs.jq pkgs.docker];
        runtimeEnv = {
          NEO_CONFIG_DIR = appdata;
          NEO_UID = toString config.neo.core.uid;
          NEO_GID = toString config.neo.core.gid;
          NEO_TRUSTED_PROXY = lib.neo.docker.addressPool;
          # 2026.12 keeps its HTTP settings in .storage/http instead of configuration.yaml
          NEO_IMAGE = cfg.containers.homeassistant;
          NEO_PROMETHEUS =
            if config.neo.monitoring.collecting
            then "1"
            else "0";
        };
        text = builtins.readFile ./config.sh;
      };
      checkDevices = pkgs.writeShellApplication {
        name = "homeassistant-devices";
        runtimeEnv.NEO_DEVICES = concatStringsSep "\n" cfg.devices;
        text = builtins.readFile ./devices.sh;
      };
      privateRanges = ["10.0.0.0/8" "172.16.0.0/12" "192.168.0.0/16"];
      ssdpReply = action: range: "iptables ${action} nixos-fw -p udp -s ${range} --sport 1900 -j nixos-fw-accept";
      # Sonos speakers push state changes to Home Assistant's event listener
      # (TCP 1400); without it the integration falls back to polling. Accepted
      # from the local network (private ranges, as the ingress "local" class),
      # but not from Docker bridges (containers have private addresses too) or
      # the NetBird range (VPN peers are not speakers).
      sonosChain = "neo-ha-sonos";
      sonosUnhook = ''
        iptables -D nixos-fw -p tcp --dport 1400 -j ${sonosChain} 2>/dev/null || true
        iptables -F ${sonosChain} 2>/dev/null || true
        iptables -X ${sonosChain} 2>/dev/null || true
      '';
      sonosHook = ''
        ${sonosUnhook}
        iptables -N ${sonosChain}
        ${concatMapStrings (i: "iptables -A ${sonosChain} -i ${i} -j RETURN\n") ["br+" "docker0"]}
        ${concatMapStrings (r: "iptables -A ${sonosChain} -s ${r} -j RETURN\n") (filter (r: !hasInfix ":" r) (lib.neo.netbirdRanges config))}
        ${concatMapStrings (r: "iptables -A ${sonosChain} -s ${r} -j nixos-fw-accept\n") privateRanges}
        iptables -A nixos-fw -p tcp --dport 1400 -j ${sonosChain}
      '';
    in {
      config = mkMerge [
        {
          neo.services.homeassistant.proxyTo = mkIf (cfg.enabled && cfg.discovery) (mkForce {
            proxyPass = "http://host.docker.internal:${toString cfg.port}";
          });
        }
        (mkIf cfg.enabled (mkMerge [
          {
            neo.core.containerDirs.homeassistant = [appdata];

            systemd.services.docker-homeassistant.preStart = mkAfter ''
              ${getExe configure}
              ${optionalString (cfg.devices != []) (getExe checkDevices)}
            '';

            virtualisation.oci-containers.containers.homeassistant = {
              image = cfg.containers.homeassistant;
              environment =
                lib.neo.linuxserverEnv config
                // optionalAttrs (cfg.devices != []) {
                  ATTACHED_DEVICES_PERMS = "${concatStringsSep " " cfg.devices} -type c";
                };
              volumes = [
                "${appdata}:/config"
              ];
              extraOptions =
                lib.neo.dockerHealthOptions {
                  # /manifest.json needs no login.
                  cmd = "curl -fsS -o /dev/null http://127.0.0.1:${toString cfg.port}/manifest.json";
                  interval = "30s";
                  timeout = "5s";
                  retries = 5;
                  startPeriod = "120s";
                }
                ++ map (d: "--device=${d}:${d}") cfg.devices;
            };
          }
          (mkIf cfg.bluetooth {
            hardware.bluetooth.enable = true;
            virtualisation.oci-containers.containers.homeassistant = {
              volumes = ["/run/dbus:/run/dbus:ro"];
              extraOptions = ["--cap-add=NET_ADMIN" "--cap-add=NET_RAW"];
            };
          })
          (mkIf cfg.discovery {
            virtualisation.oci-containers.containers.homeassistant.networks = ["host"];
            networking.firewall.allowedUDPPorts = [5353 1900];
            networking.firewall.extraCommands = concatMapStringsSep "\n" (ssdpReply "-A") privateRanges + "\n" + sonosHook;
            networking.firewall.extraStopCommands = concatMapStringsSep "\n" (r: "${ssdpReply "-D" r} 2>/dev/null || true") privateRanges + "\n" + sonosUnhook;
            neo.exposure.ports = {
              homeassistant-mdns = {
                port = 5353;
                protocol = "udp";
                label = "Home Assistant finds devices that announce themselves (mDNS)";
                service = "homeassistant";
                login = "None: devices on the network announce themselves";
                open = true;
              };
              # Only from the local network (sonosHook above), so the
              # firewall report does not list it; declared for the Access page.
              homeassistant-sonos = {
                port = 1400;
                protocol = "tcp";
                label = "Sonos speakers tell Home Assistant what they play (home network only)";
                service = "homeassistant";
                login = "None: Home Assistant only accepts updates from speakers it follows";
                open = true;
              };
              homeassistant-ssdp = {
                port = 1900;
                protocol = "udp";
                label = "Home Assistant finds devices that announce themselves (SSDP)";
                service = "homeassistant";
                login = "None: devices on the network announce themselves";
                open = true;
              };
            };
          })
        ]))
      ];
    };
}
