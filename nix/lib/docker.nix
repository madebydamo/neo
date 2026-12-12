# One Docker network per service, links between services (docs/design/network-isolation.md).
{lib, ...}: let
  inherit ((import ./containers.nix {inherit lib;}).libExtensions.containers.neo) enabledServices;
in {
  libExtensions.docker = {
    neo.docker = rec {
      sharedNetwork = "internal";

      serviceNetwork = name: "app-${name}";

      linkNetwork = name: "link-${name}";

      # The firewall accepts host traffic from this bridge only.
      hostNetwork = "neo-host";
      hostSubnet = "172.31.255.0/24";
      hostGateway = "172.31.255.1";

      # Docker's address pool: every created network gets a /24 from it.
      addressPool = "172.16.0.0/12";

      # A VPN-routed container has no networks of its own: gluetun joins neo-host instead.
      mkHostAccess = container: {
        neo.core.docker.hostAccess = [container];
      };

      hostAlias = "--add-host=host.docker.internal:${hostGateway}";

      networkName = entry: let
        m = builtins.match "name=([^,]+).*" entry;
      in
        if m == null
        then entry
        else builtins.head m;

      isCreatedNetwork = name:
        !(lib.elem name ["host" "none" "bridge" "default"])
        && !(lib.hasPrefix "container:" name);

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

      usedNetworks = containers:
        lib.unique (lib.concatMap containerNetworks (lib.attrValues containers));

      # A VPN-routed member: gluetun joins the link under the member's name.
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

      # An image option alone does not mean the container runs (an optional sidecar that is off).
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
