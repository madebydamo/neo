# Shared helpers for the extract_*.nix evaluators (written next to them).
{neoFlake}: rec {
  f = neoFlake;

  cfgNames = builtins.attrNames (f.nixosConfigurations or {});
  cfg =
    if builtins.elem "homeserver" cfgNames
    then "homeserver"
    else if builtins.elem "neo" cfgNames
    then "neo"
    else if cfgNames != []
    then builtins.head cfgNames
    else null;

  nixos =
    if cfg != null
    then f.nixosConfigurations.${cfg}
    else {
      config = {};
      options = {};
    };

  neoConfig = nixos.config.neo or {};

  tryOr = def: x: let
    r = builtins.tryEval x;
  in
    if r.success
    then r.value
    else def;

  # A broken unit list on one service must not take down a whole page.
  safeList = v: let
    r = builtins.tryEval (builtins.deepSeq v v);
  in
    if r.success && builtins.isList r.value
    then r.value
    else [];

  isOption = o: builtins.isAttrs o && (o._type or null) == "option";

  pubNames = o: builtins.filter (k: builtins.substring 0 1 k != "_") (builtins.attrNames o);

  splitPath = p: builtins.filter builtins.isString (builtins.split "\\." p);

  # Deprecated services are listed only while enabled.
  listedService = svc:
    tryOr false (svc.enabled or false)
    || tryOr null ((svc.meta or {}).deprecated or null) == null;

  # Ranked first (asc), then unranked by name.
  sortByRank = services: let
    ranked = builtins.filter (s: s.rank != null) services;
    unranked = builtins.filter (s: s.rank == null) services;
  in
    builtins.sort (a: b: a.rank < b.rank) ranked
    ++ builtins.sort (a: b: a.name < b.name) unranked;

  guidesEnabled = let
    g = (neoConfig.services or {}).neo.guides or true;
  in
    !(builtins.isBool g) || g;

  theme = let
    t = (neoConfig.services or {}).neo.theme or "light";
  in
    if t == "dark"
    then "dark"
    else "light";
}
