# Docker networks for the apps (docs/design/network-isolation.md).
# swag-ipv6 (IPv6 only, SWAG alone): without it Docker's userland proxy hands IPv6 visitors
# to SWAG over IPv4 from the gateway, a home network address. The apps stay on IPv4.
{...}: {
  flake.modules.nixos.docker-network = {
    config,
    lib,
    pkgs,
    ...
  }: let
    inherit (lib.neo) docker;
    dockerBin = "${config.virtualisation.docker.package}/bin/docker";
    ipv6Net = lib.neo.swagIpv6Network;
    cfg = config.neo.core.docker;
    containers = config.virtualisation.oci-containers.containers;

    # Created by Neo before networks were labelled. Removed like managed ones
    # once no one declares them and they are empty. Never `internal`.
    # Remove after 2027-01: by then every server ran this since 2026-11-14 and dropped it.
    legacyNetworks = ["monitoring"];

    ipv4Networks = lib.filterAttrs (n: _: n != ipv6Net) cfg.networks;

    # VPN-routed containers have no networks of their own (container:vpn):
    # gluetun joins their links and neo-host for them (vpn/default.nix).
    routed = lib.neo.vpnRoutedContainers config;

    # Fixed subnets first, before the pool hands their range to another network.
    networkLines = map (name: let
      net = ipv4Networks.${name};
      field = v: toString (lib.defaultTo "" v);
    in "${name}|${lib.boolToString net.internal}|${field net.subnet}|${field net.gateway}|${field net.bridgeName}")
    (lib.sort (a: b: (ipv4Networks.${a}.subnet != null) && (ipv4Networks.${b}.subnet == null)) (lib.attrNames ipv4Networks));

    envFile = "neo/docker-networks.env";
    envText = ''
      NEO_NETWORKS=${lib.escapeShellArg (lib.concatStringsSep "\n" networkLines)}
      NEO_IPV6_NETWORK=${lib.escapeShellArg ipv6Net}
      NEO_SHARED_NETWORK=${lib.escapeShellArg docker.sharedNetwork}
      NEO_DECLARED=${lib.escapeShellArg (lib.concatStringsSep " " (lib.attrNames cfg.networks))}
      NEO_LEGACY=${lib.escapeShellArg (lib.concatStringsSep "\n" legacyNetworks)}
    '';

    # Static wrapper: reads /etc/neo/docker-networks.env at runtime so
    # container preStart units do not change hash when another service adds a network.
    script = lib.getExe (pkgs.writeShellApplication {
      name = "neo-docker-network";
      runtimeInputs = [config.virtualisation.docker.package pkgs.coreutils pkgs.gawk pkgs.gnugrep pkgs.iproute2];
      text = builtins.readFile ./docker-network.sh;
    });
  in {
    options.neo.core = {
      docker = {
        networkScript = lib.mkOption {
          type = lib.types.str;
          readOnly = true;
          default = script;
          internal = true;
          description = "Path to the static neo-docker-network script (run under /run/neo-docker-network.lock).";
        };
        networks = lib.mkOption {
          type = lib.types.attrsOf (lib.types.submodule {
            options = {
              internal = lib.mkOption {
                type = lib.types.bool;
                default = false;
                description = "Docker --internal: containers on it get no route to the internet.";
              };
              subnet = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                description = "Fixed IPv4 subnet; null takes one from the address pool.";
              };
              gateway = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                description = "Gateway address with a fixed subnet.";
              };
              bridgeName = lib.mkOption {
                type = lib.types.nullOr (lib.types.strMatching "[a-z][a-z0-9-]{0,14}");
                default = null;
                description = "Fixed Linux bridge interface name, for firewall rules (at most 15 characters).";
              };
            };
          });
          default = {};
          internal = true;
          description = "Docker networks to create. Filled from the containers' networks; set flags here.";
        };
        links = lib.mkOption {
          type = lib.types.attrsOf (lib.types.listOf lib.types.str);
          default = {};
          internal = true;
          description = "Links between services (lib.neo.docker.mkLink): link name → containers on link-<name>.";
        };
        hostAccess = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [];
          internal = true;
          description = "Containers that reach host services through neo-host (lib.neo.docker.mkHostAccess).";
        };
      };
      dockerNetworks = lib.mkOption {
        type = lib.types.listOf (lib.types.strMatching "[a-z][a-z0-9-]*");
        default = [];
        internal = true;
        description = "Deprecated: extra Docker networks to create. Use neo.core.docker.networks, or just name the network in a container's networks.";
      };
    };

    config = {
      virtualisation.oci-containers.containers = lib.mkMerge [
        # Every container of a service is on the service's network unless a
        # module names its networks (any priority above this default wins:
        # explicit lists, VPN routing, vpn.networks).
        (lib.mapAttrs (_: service: {
          networks = lib.mkOverride docker.serviceNetworkPriority [(docker.serviceNetwork service)];
        }) (docker.unitContainers config))
        # A link or host access adds a network at normal priority, which would replace the default
        # above and take the container off its service network: so the service network comes first.
        (lib.mapAttrs (_: service: {
            networks = lib.mkBefore [(docker.serviceNetwork service)];
          }) (lib.filterAttrs (c: _: !(lib.elem c routed) && lib.elem c (lib.concatLists (lib.attrValues cfg.links) ++ cfg.hostAccess))
            (docker.unitContainers config)))
        (lib.genAttrs (lib.filter (c: !(lib.elem c routed)) (lib.unique cfg.hostAccess)) (_: {
          networks = lib.mkAfter [docker.hostNetwork];
          extraOptions = [docker.hostAlias];
        }))
      ];

      neo.core.docker.networks = lib.mkMerge [
        (lib.genAttrs
          ([docker.sharedNetwork ipv6Net] ++ config.neo.core.dockerNetworks ++ docker.usedNetworks containers)
          (_: {}))
        (lib.mkIf (lib.elem docker.hostNetwork (docker.usedNetworks containers)) {
          ${docker.hostNetwork} = {
            subnet = docker.hostSubnet;
            gateway = docker.hostGateway;
            bridgeName = docker.hostNetwork;
          };
        })
      ];

      # Containers reach host ports from neo-host only (see above). Docker's
      # own rules still forward published ports and the internet.
      networking.firewall.extraCommands = ''
        iptables -I nixos-fw 1 -i ${docker.hostNetwork} -j ACCEPT
      '';
      networking.firewall.extraStopCommands = ''
        iptables -D nixos-fw -i ${docker.hostNetwork} -j ACCEPT 2>/dev/null || true
      '';

      # Docker's default pools allow about 31 bridge networks and hand out
      # 192.168.x.0/20 slices that collide with home networks. /24s of
      # 172.16.0.0/12 give 4096, in the range the NetBird check reserves for
      # Docker. Existing networks keep their subnets.
      virtualisation.docker.daemon.settings.default-address-pools = [
        {
          base = docker.addressPool;
          size = 24;
        }
      ];

      # A routed member counts when gluetun (container vpn) joins the link for it.
      assertions = lib.flatten (lib.mapAttrsToList (link: members:
        map (c: let
          joins = n: containers ? ${n} && lib.elem (docker.linkNetwork link) (docker.containerNetworks containers.${n});
        in {
          assertion =
            containers
            ? ${c}
            && (
              if lib.elem c routed
              then joins "vpn"
              else joins c
            );
          message = "Docker link ${link}: container ${c} does not exist, or does not join ${docker.linkNetwork link}.";
        })
        members)
      cfg.links);

      environment.etc.${envFile}.text = envText;

      systemd.services = lib.mkMerge [
        {
          neo-docker-network = {
            description = "Docker networks for the apps";
            after = ["docker.service"];
            requires = ["docker.service"];
            # Runs again when Docker restarts or the declared network list changes.
            partOf = ["docker.service"];
            wantedBy = ["multi-user.target"];
            restartTriggers = [config.environment.etc.${envFile}.source];
            serviceConfig = {
              Type = "oneshot";
              RemainAfterExit = true;
              ExecStart = "${pkgs.util-linux}/bin/flock /run/neo-docker-network.lock ${script}";
            };
          };
        }
        # Wants, not Requires: a new script must not restart every container. partOf docker: they
        # restart with Docker. preStart: a missing network would fail the start, so create it (locked).
        (lib.mapAttrs' (
            _: container:
              lib.nameValuePair container.serviceName {
                after = ["neo-docker-network.service"];
                wants = ["neo-docker-network.service"];
                partOf = ["docker.service"];
                preStart = lib.mkBefore ''
                  for net in ${lib.escapeShellArgs (docker.containerNetworks container)}; do
                    if ! ${dockerBin} network inspect "$net" >/dev/null 2>&1; then
                      echo "network $net missing, creating the app networks"
                      ${pkgs.util-linux}/bin/flock /run/neo-docker-network.lock ${script} || true
                      break
                    fi
                  done
                '';
              }
          )
          containers)
      ];
    };
  };
}
