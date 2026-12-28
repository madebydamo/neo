{...}: {
  flake.modules.nixos.rathole-option = {lib, ...}:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; let
      tunnelsOf = import ./_tunnels.nix {inherit lib;};
      inherit (lib.neo.ui) mkUi groups;

      port = {
        type = types.port;
        default = 2223;
        description = "Port of the tunnel server. Leave at 2223 unless your tunnel server uses another one.";
        ui = {
          label = "Tunnel server port";
          group = groups.advanced;
        };
      };
      certificateOnly = {
        type = types.bool;
        default = false;
        description = "Use the tunnel only to get HTTPS certificates; your apps stay reachable only at home or over Tailscale or NetBird. Needs Pi-hole with Home network address set, App names over Tailscale, or App names over NetBird.";
        ui.label = "Certificates only (keep apps private)";
      };
      extraServices = {
        type = types.attrsOf (types.submodule {
          options = {
            # rathole local_addr.
            localAddr = mkOption {
              type = types.str;
              description = "Address and port on this homeserver to pass through (e.g. 127.0.0.1:2222 for Gitea SSH).";
              ui = mkUi {label = "Local address";};
            };
          };
        });
        default = {};
        description = "Extra connections to pass through the tunnel besides web traffic, by name. Each name needs a matching entry on the tunnel server.";
        ui = {
          label = "Extra tunnels";
          group = groups.advanced;
        };
      };
      field = base: rank: ui:
        mkOption (base
          // {
            inherit rank;
            ui = mkUi (base.ui // ui);
          });
      single = {visibleWhen = "remoteAddr";};

      server.options = {
        enabled = mkOption {
          type = types.bool;
          default = true;
          rank = 0;
          description = "Keep a tunnel open to this server. Switched off, your apps are not reachable through it.";
          ui = mkUi {label = "Use this server";};
        };
        # rathole [client] remote_addr host part.
        remoteAddr = mkOption {
          type = types.str;
          rank = 10;
          example = "edge1.example.com";
          description = "Address of your public tunnel server (VPS) that passes internet traffic to your homeserver.";
          ui = mkUi {label = "Tunnel server address";};
        };
        # The Neo streamproxy tunnel port is 2223.
        port = field port 20 {};
        # Prefix of the rathole service names (<name>_http, <name>_https, <name>_<extra>).
        name = mkOption {
          type = types.str;
          rank = 30;
          example = "home";
          description = "Name of this homeserver on the tunnel server. Must match the tunnel server's entry.";
          ui = mkUi {label = "Homeserver name";};
        };
        # Same token for every [client.services.*] entry.
        token = lib.neo.mkSecretOption {
          rank = 40;
          description = "Shared password between this homeserver and the tunnel server. Use the same value on both; if they differ, the tunnel does not connect.";
          helper = lib.neo.helpers.randomToken;
          ui = mkUi {label = "Tunnel password";};
        };
        # Tunnels only HTTP (Let's Encrypt HTTP-01); the _https service is dropped.
        # Asserted: needs Pi-hole with localIP, Tailscale split DNS or NetBird app
        # names, so hostnames still resolve privately.
        certificateOnly = field certificateOnly 50 {};
        extraServices = field extraServices 60 {};
      };
    in {
      options.neo.services.rathole = mkOption {
        type = types.submodule ({config, ...}: {
          options =
            {
              enabled = mkEnableOption "a tunnel through your own public server, so your apps are reachable from the internet without opening ports at home" {rank = 0;};
              servers = mkOption {
                type = types.attrsOf (types.submodule server);
                default = {};
                rank = 10;
                example = literalExpression ''
                  {
                    edge1 = { remoteAddr = "edge1.example.com"; name = "home"; token = "…"; };
                    edge2 = { remoteAddr = "edge2.example.com"; name = "home"; token = "…"; };
                  }
                '';
                description = "Public servers that pass internet traffic to your homeserver, by name. With two or more, your apps stay reachable when one of them is down, if your domain points at all of them.";
                ui = mkUi {label = "Tunnel servers";};
              };
              # Force SWAG's PROXY-protocol listener to ingress class `web`,
              # ignoring private/NetBird/Tailscale visitor addresses from the tunnel edge.
              isWeb = mkOption {
                type = types.bool;
                default = false;
                description = "Always count traffic arriving through the tunnel as Internet. Turn this on if the tunnel server is shared or its private network should not count as your home network or NetBird.";
                rank = 55;
                ui = mkUi {
                  label = "Treat tunnel traffic as Internet";
                  group = groups.advanced;
                };
              };

              remoteAddr = mkOption {
                type = types.nullOr types.str;
                default = null;
                rank = 70;
                description = "Older way to set one tunnel server. Leave it empty and use Tunnel servers instead.";
                ui = mkUi {
                  label = "Single tunnel server address";
                  group = groups.advanced;
                };
              };
              name = mkOption {
                type = types.nullOr types.str;
                default = null;
                rank = 71;
                description = "Name of this homeserver on the single tunnel server. Must match the tunnel server's entry.";
                ui = mkUi ({label = "Homeserver name";} // single);
              };
              token = lib.neo.mkSecretOption {
                type = types.nullOr types.str;
                default = null;
                rank = 72;
                description = "Shared password between this homeserver and the single tunnel server. Use the same value on both; if they differ, the tunnel does not connect.";
                helper = lib.neo.helpers.randomToken;
                ui = mkUi ({label = "Tunnel password";} // single);
              };
              port = field port 73 single;
              certificateOnly = field certificateOnly 74 single;
              extraServices = field extraServices 75 single;
            }
            // lib.neo.mkSystemdUnits (attrNames (tunnelsOf config))
            // lib.neo.mkServiceMeta {
              category = "Network";
              license = {
                spdx = "Apache-2.0";
                url = "https://github.com/rathole-org/rathole/blob/main/LICENSE";
              };
              icon = ./icon.png;
              tagline = "Makes your apps reachable from the internet without opening your router";
              description = ''
                Connects your homeserver to a small rented server with a public address (a VPS), so your apps can be reached from anywhere.
                Works even when your internet provider does not allow incoming connections.
              '';
              notes = ''
                Rathole client: tunnels HTTP (port 80) and HTTPS (SWAG's PROXY-protocol port) to each rathole server, authenticated with per-service tokens. No port forwards or inbound firewall rules needed.
                Every tunnel server has its own tunnel, so one that is down does not affect the others. For failover, give your domain an A (and AAAA) record for each of them.
                Pair it with a streamproxy server. Supports TCP/UDP and optional TLS or Noise encryption.
              '';
              githubUrl = "https://github.com/rathole-org/rathole";
              releaseUrl = "https://github.com/rathole-org/rathole/releases";
            }
            // lib.neo.mkSkillOptions {};
        });
        default = {};
        description = "Rathole client configuration";
      };
    };
}
