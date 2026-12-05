# lib.neo.mkOption: lib.mkOption plus web UI metadata (rank, helper, ui). Rank bands: AGENTS.md.
{lib, ...}: let
  mkOption = {
    rank ? null,
    helper ? null,
    ui ? null,
    ...
  } @ args: let
  in
    lib.mkOption (removeAttrs args ["rank" "helper" "ui"])
    // lib.optionalAttrs (rank != null) {inherit rank;}
    // lib.optionalAttrs (helper != null) {inherit helper;}
    // lib.optionalAttrs (ui != null) {inherit ui;};
in {
  libExtensions.option = {
    neo = {
      inherit mkOption;

      # Options inside neo.services.<name> (its submodule), {} for anything else.
      serviceSubOptions = options: name: let
        o = options.neo.services.${name} or null;
      in
        if lib.isOption o && (o.type.name or "") == "submodule"
        then o.type.getSubOptions []
        else {};

      # `default` is the real value computed from `from`; with `fromModule` a module
      # sets it with mkDefault (nix/modules/core/access.nix) and `default` is a fallback.
      mkInheritedOption = {
        from,
        fromLabel ? null,
        fromModule ? false,
        ...
      } @ args:
        assert lib.assertMsg (builtins.isString from && from != "")
        "lib.neo.mkInheritedOption: from must be a settings path such as \"core.hostname\"";
          (mkOption (
            {defaultText = "same as ${from}";}
            // removeAttrs args ["from" "fromLabel" "fromModule"]
          ))
          // {
            inherits =
              {path = from;}
              // lib.optionalAttrs (fromLabel != null) {label = fromLabel;}
              // lib.optionalAttrs fromModule {fromModule = true;};
          };

      mkEnableOption = text: args: let
        t = lib.trim text;
        first = builtins.substring 0 1 t;
        sentence = lib.toUpper first + builtins.substring 1 (-1) t;
        last = builtins.substring (builtins.stringLength t - 1) 1 t;
      in
        lib.mkOption {
          type = lib.types.bool;
          default = false;
          example = true;
          description =
            if builtins.elem last ["." "!" "?" ")"]
            then sentence
            else "${sentence}.";
        }
        // args;
    };
  };
}
