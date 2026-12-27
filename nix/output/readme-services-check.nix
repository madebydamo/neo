{lib, ...}: let
  check = import ./_check.nix {inherit lib;};
  unlisted = [
    "beszel-agent"
    "cluster-hub"
    "cluster-node"
    "docker-updater"
    "immich-drop"
    "monitoring-agent"
    "neo"
    "stirling-pdf"
    "system-updater"
  ];
  names = lib.subtractLists unlisted (
    lib.attrNames (lib.filterAttrs (_: t: t == "directory") (builtins.readDir ../services))
  );
  normalize = s: lib.toLower (lib.concatStrings (lib.filter lib.isString (builtins.split "[^A-Za-z0-9]+" s)));
  parts = lib.splitString "\n## " (builtins.readFile ../../README.md);
  apps = normalize (lib.concatStrings (lib.filter (lib.hasPrefix "Apps\n") parts));
  missing = lib.filter (n: !lib.hasInfix (normalize n) apps) names;
in {
  perSystem = {pkgs, ...}: {
    checks.readme-services =
      check.problemsCheck pkgs "readme-services" "${toString (lib.length names)} services named in the README"
      (map (n: "services.${n} is not in the Apps section of README.md") missing);
  };
}
