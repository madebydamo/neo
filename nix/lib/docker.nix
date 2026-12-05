# Docker network helpers: one network per service, links between services.
#
# Every built-in service puts its containers on `serviceNetwork "<service>"`
# (`app-<service>`), so containers of different services cannot reach each
# other. SWAG joins the network of every service it proxies. `internal` stays
# a shared network for plugins that use it (everything on it reaches
# everything else on it, SWAG included). Networks are created from the
# containers' `networks` by `neo-docker-network.service`
# (nix/modules/core/docker-network.nix). Design: docs/design/network-isolation.md.
{lib, ...}: let
  inherit ((import ./containers.nix {inherit lib;}).libExtensions.containers.neo) enabledServices;
in {
  libExtensions.docker = {
    neo.docker = rec {
      # Shared network of old configs and plugins. Never removed.
      sharedNetwork = "internal";

      # The network of one service. Plugins pass `plugin.name "<service>"`.
      serviceNetwork = name: "app-${name}";

      # Network of a link (see mkLink).
      linkNetwork = name: "link-${name}";

      # The one way from a container to services on the host itself (neo web,
      # Hermes, Vikunja, …): a network with a fixed bridge name and subnet.
      # The firewall accepts host traffic from this bridge only, so other
      # containers cannot reach host ports. Members (SWAG, Grafana for
      # alerts) reach the host as host.docker.internal = hostGateway.
      hostNetwork = "neo-host";
      hostSubnet = "172.31.255.0/24";
      hostGateway = "172.31.255.1";

      # Module fragment: `container` may reach services on the host as
      # host.docker.internal. Only for containers that must; everything on
      # neo-host can also reach the other members. Merge with lib.mkMerge.
      # docker-network.nix joins it to neo-host; a VPN-routed container has
      # no networks of its own, so gluetun joins instead (vpn/default.nix).
      mkHostAccess = container: {
        neo.core.docker.hostAccess = [container];
      };

      # The `--add-host` option of a container on neo-host.
      hostAlias = "--add-host=host.docker.internal:${hostGateway}";

      # Name of one `networks` entry: "app-x" or "name=app-x,alias=y" → "app-x".
      networkName = entry: let
        m = builtins.match "name=([^,]+).*" entry;
      in
        if m == null
        then entry
        else builtins.head m;

      # Entries that are a Docker network to create (not host, none, the
      # default bridge or another container's namespace).
      isCreatedNetwork = name:
        !(lib.elem name ["host" "none" "bridge" "default"])
        && !(lib.hasPrefix "container:" name);

      # Network names a container joins through `networks` and
      # `--network=…` / `--net=…` in extraOptions.
      containerNetworks = c: let
        fromOptions =
          lib.concatMap (
            o: let
              m = builtins.match "--net(work)?=(.+)" o;
            in
              lib.optional (m != null) (builtins.elemAt m 1)
          )
          (c.extraOptions or []);
      in
        lib.filter isCreatedNetwork (map networkName ((c.networks or []) ++ fromOptions));

      # Network names used by any of `containers` (an oci-containers attrset).
      usedNetworks = containers:
        lib.unique (lib.concatMap containerNetworks (lib.attrValues containers));

      # Module fragment: network `link-<name>` joined by exactly `containers`
      # (container names, core or plugin). For an endpoint only reachable
      # inside Docker (e.g. Collabora's WOPI for Nextcloud); prefer the
      # public URL when the app supports it. Merge with lib.mkMerge.
      # A VPN-routed member lives in gluetun's network namespace: gluetun
      # joins the link with the member's name as alias (vpn/default.nix), so
      # the link keeps working whether the VPN is on or off.
      mkLink = {
        name,
        containers,
      }: {
        virtualisation.oci-containers.containers = lib.genAttrs containers (_: {
          # After the service network: the first network is the one tools read
          # (monitoring, docker inspect).
          networks = lib.mkAfter [(linkNetwork name)];
        });
        neo.core.docker.links.${name} = containers;
      };

      # { <container> = <service>; } for the containers enabled services run:
      # `docker-*` entries of `systemdUnits` (an image option alone does not
      # mean the container exists, e.g. an optional sidecar that is off).
      unitContainers = config:
        lib.foldl' (acc: x: acc // x) {} (
          lib.mapAttrsToList (
            sname: svc:
              lib.genAttrs
              (map (lib.removePrefix "docker-") (lib.filter (lib.hasPrefix "docker-") (svc.systemdUnits or [])))
              (_: sname)
          ) (enabledServices config)
        );

      # Priority of the service network every container of a service gets by
      # default (docker-network.nix): above mkOptionDefault, below mkDefault,
      # so any `networks` a module sets replaces it.
      serviceNetworkPriority = 1200;

      # { <container> = <service>; } for enabled services: keys of
      # `containers` and `docker-*` entries of `systemdUnits`.
      containerService = config:
        lib.foldl' (acc: x: acc // x) {} (
          lib.mapAttrsToList (
            sname: svc: let
              fromImages = lib.attrNames (svc.containers or {});
              fromUnits =
                map (lib.removePrefix "docker-")
                (lib.filter (lib.hasPrefix "docker-") (svc.systemdUnits or []));
            in
              lib.genAttrs (fromImages ++ fromUnits) (_: sname)
          ) (enabledServices config)
        );
    };
  };
}
