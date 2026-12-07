# Settings paths of every lib.neo.mkSecretOption below neo (docs/design/secrets.md);
# "*" stands for any key of an attrsOf.
{neoFlake}: let
  inherit (import ./extract_lib.nix {inherit neoFlake;}) f cfg tryOr isOption pubNames;
  # No tryOr at the top: an evaluation error must fail the save, never yield
  # an empty list (that would write secrets inline).

  walk = path: o:
    if isOption o
    then
      if tryOr false (o.secret or false)
      then [path]
      else sub path (tryOr null (o.type or null))
    else if builtins.isAttrs o
    then builtins.concatMap (k: walk (path ++ [k]) o.${k}) (pubNames o)
    else [];

  # Lists stay opaque.
  sub = path: t: let
    name = tryOr "" (t.name or "");
    elem = tryOr null (t.nestedTypes.elemType or null);
  in
    if t == null
    then []
    else if name == "submodule"
    then walk path (tryOr {} (t.getSubOptions []))
    else if builtins.elem name ["attrsOf" "lazyAttrsOf"]
    then sub (path ++ ["*"]) elem
    else if name == "nullOr"
    then sub path elem
    else [];

  neoOptions =
    if cfg == null
    then throw "no nixosConfigurations in the config flake"
    else f.nixosConfigurations.${cfg}.options.neo;
in {
  paths = walk [] neoOptions;
}
