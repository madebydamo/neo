# Defaults that come from another setting are declared the same way
# everywhere (docs/design/access-and-defaults.md), so the web UI can show where
# a value comes from:
# - a visible option whose default contains the server name or the domain
#   (evaluated with sentinel values) is a lib.neo.mkInheritedOption;
# - a description that says what an empty value falls back to ("Empty uses …",
#   "leave empty to use …") belongs to an option with ui.emptyMeans or one
#   that inherits.
{
  config,
  inputs,
  lib,
  ...
}: let
  host = "inheritsentinelhost";
  domain = "inheritsentineldomain.test";
  e = import ./_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  check = import ./_check.nix {inherit lib;};
  all = e.allEnabled {
    modules = [
      {
        neo.core.hostname = lib.mkForce host;
        neo.services.swag.domain = lib.mkForce domain;
      }
    ];
  };
  inherit (all.eval) options;
  walk = e.visibleOptions {skipReadOnly = true;};

  # Strings in a default (scalars, lists, attrs), [] when it does not evaluate.
  strings = v: let
    r = builtins.tryEval v;
  in
    if !r.success
    then []
    else if builtins.isString r.value
    then let
      s = builtins.tryEval (builtins.deepSeq r.value r.value);
    in
      lib.optional s.success s.value
    else if builtins.isList r.value
    then lib.concatMap strings r.value
    else if builtins.isAttrs r.value && !(lib.isDerivation r.value)
    then lib.concatMap (k: strings r.value.${k}) (lib.attrNames r.value)
    else [];

  fallbackText = "(.*[^A-Za-z])?([Ee]mpty uses|[Ll]eave (it )?empty to use|[Ee]mpty: use|[Ee]mpty = use).*";

  problems =
    lib.concatMap ({
      path,
      o,
      text,
    }: let
      inherits = o ? inherits;
      emptyMeans = (o.ui or {}) ? emptyMeans;
      derived = lib.any (s: lib.hasInfix host s || lib.hasInfix domain s) (strings (o.default or null));
      oneLine = lib.replaceStrings ["\n"] [" "] text;
    in
      lib.optional (derived && !inherits)
      "${path}: the default comes from the server name or domain; declare it with lib.neo.mkInheritedOption"
      ++ lib.optional (builtins.match fallbackText oneLine != null && !inherits && !emptyMeans)
      "${path}: the description names what empty falls back to; use lib.neo.mkInheritedOption or ui.emptyMeans")
    (walk ["services"] options.neo.services
      ++ walk ["core"] options.neo.core
      ++ walk ["access"] (options.neo.access or {}));
in {
  perSystem = {pkgs, ...}: {
    checks.inherited-defaults = check.problemsCheck pkgs "inherited-defaults" "inherited defaults ok" problems;
  };
}
