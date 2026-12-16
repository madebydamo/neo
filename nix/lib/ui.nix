# `ui` metadata of options for the web UI (fields, widgets, choice providers: docs/design/web-ui-options.md).
{lib, ...}: let
  mkKeysFrom = {
    option,
    extract ? "identity",
  }:
    assert lib.assertMsg (builtins.isString option && option != "")
    "neo.ui.keysFrom: option must be a non-empty string";
    assert lib.assertMsg (extract == "identity" || extract == "beforeColon")
    "neo.ui.keysFrom: extract must be identity|beforeColon"; {
      inherit option extract;
    };

  mkMode = {
    id,
    label,
    active ? [],
    listLabel ? null,
    hintEmpty ? null,
    hintFilled ? null,
    badge ? null,
  }:
    assert lib.assertMsg (builtins.isString id && id != "")
    "neo.ui.mode: id required";
    assert lib.assertMsg (builtins.isString label && label != "")
    "neo.ui.mode: label required";
      {
        inherit id label active;
      }
      // lib.optionalAttrs (listLabel != null) {inherit listLabel;}
      // lib.optionalAttrs (hintEmpty != null) {inherit hintEmpty;}
      // lib.optionalAttrs (hintFilled != null) {inherit hintFilled;}
      // lib.optionalAttrs (badge != null) {inherit badge;};

  mkSave = {
    pruneEmptyEntries ? false,
    omitIfEmpty ? false,
  }: {
    inherit pruneEmptyEntries omitIfEmpty;
  };

  # providerAuth OAuth actions; the web UI runs `script` with sudo as `runAs`.
  mkOauth = {
    script,
    runAs ? null,
    env ? {},
  }:
    assert lib.assertMsg (script != null)
    "neo.ui.oauth: script is required";
      {
        inherit script env;
      }
      // lib.optionalAttrs (runAs != null && runAs != "") {inherit runAs;};

  icons = lib.mapAttrs' (file: _: lib.nameValuePair (lib.removeSuffix ".svg" file) (./icons + "/${file}")) (
    lib.filterAttrs (file: kind: kind == "regular" && lib.hasSuffix ".svg" file) (builtins.readDir ./icons)
  );

  # Options inherit the group of their nearest ancestor that declares one.
  mkGroup = {
    id,
    label,
    description ? null,
    icon ? null,
    rank ? 100,
  }:
    assert lib.assertMsg (builtins.isString id && id != "")
    "neo.ui.group: id required";
    assert lib.assertMsg (icon == null || builtins.isPath icon || builtins.isString icon)
    "neo.ui.group: icon must be a path or URL string";
      {
        inherit id label rank;
      }
      // lib.optionalAttrs (description != null) {inherit description;}
      // lib.optionalAttrs (icon != null) {inherit icon;};

  # Groups of the option sets lib.neo generates; plugins may reuse them.
  groups = {
    access = mkGroup {
      id = "access";
      label = "Access & security";
      description = "Web address, where the service can be reached from, and login protection";
      icon = icons.globe;
      rank = 100;
    };
    geo = mkGroup {
      id = "geo";
      label = "Geo & IP filter";
      description = "Allow or block visitors by country, continent or IP range";
      icon = icons.map;
      rank = 110;
    };
    assistant = mkGroup {
      id = "assistant";
      label = "AI assistant";
      description = "Let the Hermes assistant use this service";
      icon = icons.sparkles;
      rank = 200;
    };
    advanced = mkGroup {
      id = "advanced";
      label = "Advanced";
      description = "Container images and other expert settings";
      icon = icons.wrench;
      rank = 300;
    };
  };

  mkUi = {
    widget ? null,
    choices ? null,
    keysFrom ? null,
    modes ? null,
    save ? null,
    emptyHint ? null,
    entryLabel ? null,
    choiceEmptyHint ? null,
    catalog ? null,
    oauth ? null,
    group ? null,
    label ? null,
    summary ? null,
    choiceLabels ? null,
    visibleWhen ? null,
    emptyMeans ? null,
  }:
    lib.filterAttrs (_: v: v != null) {
      inherit
        emptyMeans
        group
        label
        summary
        choiceLabels
        visibleWhen
        widget
        choices
        keysFrom
        modes
        save
        emptyHint
        entryLabel
        choiceEmptyHint
        catalog
        oauth
        ;
    };
in {
  libExtensions.ui = {
    neo = {
      ui = {
        inherit
          mkUi
          mkKeysFrom
          mkMode
          mkSave
          mkOauth
          mkGroup
          groups
          icons
          ;
      };
    };
  };
}
