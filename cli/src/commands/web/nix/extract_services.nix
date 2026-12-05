{neoFlake}: let
  inherit (import ./extract_lib.nix {inherit neoFlake;}) neoConfig safeList sortByRank guidesEnabled listedService;
  inventory = import ./extract_plugin_inventory.nix {inherit neoFlake;};

  configServices = neoConfig.services or {};
  names = builtins.filter (n: listedService configServices.${n}) (builtins.attrNames configServices);

  raw =
    map (n: let
      svc = configServices.${n};
      meta = svc.meta or {};
      enabled = svc.enabled or false;
    in {
      name = n;
      inherit enabled;
      units =
        if enabled
        then safeList (svc.systemdUnits or [])
        else [];
      timers =
        if enabled
        then safeList (svc.systemdTimers or [])
        else [];
      # A path stays a path: toJSON copies it to the store, the web UI serves it at /service-icons/….
      icon = meta.icon or null;
      rank = meta.rank or null;
      category =
        if (meta.category or "") != ""
        then meta.category
        else "Other";
      description = meta.description or "";
      tagline = let
        t = meta.tagline or "";
        first = builtins.match "[[:space:]]*([^\n]*).*" (meta.description or "");
      in
        if t != ""
        then t
        else if first == null
        then ""
        else builtins.head first;
      replaces = safeList (meta.replaces or []);
      deprecated = (meta.deprecated or null) != null;
      pluginIds = inventory.owners.${n} or [];
    })
    names;

  categoryOrder = [
    "Core"
    "Network"
    "Security"
    "Media"
    "Files"
    "Monitoring"
    "Utilities"
    "AI"
    "Other"
  ];

  sortServices = services: let
    enabled = builtins.filter (s: s.enabled) services;
    disabled = builtins.filter (s: !s.enabled) services;
  in
    sortByRank enabled ++ sortByRank disabled;

  orderedCategories = services: let
    present = builtins.attrNames (
      builtins.listToAttrs (
        map (s: {
          name = s.category;
          value = true;
        })
        services
      )
    );
    known = builtins.filter (c: builtins.elem c present) categoryOrder;
    unknown = builtins.sort (a: b: a < b) (
      builtins.filter (c: !(builtins.elem c categoryOrder)) present
    );
  in
    known ++ unknown;

  groupByCategory = services:
    map (cat: let
      svcs = sortServices (builtins.filter (s: s.category == cat) services);
    in {
      name = cat;
      services = svcs;
      hasEnabled = builtins.any (s: s.enabled) svcs;
      hasDisabled = builtins.any (s: !s.enabled) svcs;
    }) (orderedCategories services);
in {
  groups = groupByCategory raw;
  categories = orderedCategories raw;
  pluginInventory = inventory.plugins;
  inherit guidesEnabled;
}
