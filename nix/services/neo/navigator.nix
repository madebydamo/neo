# Sidebar data built with the system at a stable /etc path: neo-web needs no nix eval, and a changed list does not restart it.
{...}: {
  flake.modules.nixos.neo-navigator = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.services.neo;
    services = config.neo.services;
    etcPath = "neo-web/navigator.json";

    proxiedNames = builtins.attrNames (lib.neo.getProxiedServices config);

    entries =
      map (n: let
        svc = services.${n};
        meta = svc.meta or {};
      in {
        name = n;
        units = svc.systemdUnits or [];
        timers = svc.systemdTimers or [];
        subdomain = svc.subdomain;
        icon = meta.icon or null;
        rank = meta.rank or null;
        iframeCompatible = meta.iframeCompatible or true;
      })
      proxiedNames;

    ranked = builtins.filter (s: s.rank != null) entries;
    unranked = builtins.filter (s: s.rank == null) entries;
    sorted =
      builtins.sort (a: b: a.rank < b.rank) ranked
      ++ builtins.sort (a: b: a.name < b.name) unranked;

    navigator = pkgs.writeText "neo-navigator.json" (builtins.toJSON {
      domain = services.swag.domain or null;
      hostname = config.neo.core.hostname or "nixos";
      inherit (cfg) theme;
      services = sorted;
    });
  in {
    config = lib.mkIf cfg.enabled {
      environment.etc.${etcPath}.source = navigator;
      systemd.services.neo-web.environment.NEO_NAVIGATOR_PATH = "/etc/${etcPath}";
    };
  };
}
