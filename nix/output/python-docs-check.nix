# Homeserver builds must not pull broken python3.doc HTML (nixpkgs#607229):
# base disables documentation.doc and overlays preBuildSphinx until the channel
# carries nixpkgs#607275.
{
  config,
  inputs,
  lib,
  ...
}: let
  e = import ./_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  check = import ./_check.nix {inherit lib;};
  pkgs = inputs.nixpkgs.legacyPackages.x86_64-linux;

  cfg = (e.evalNeo {base = true;}).config;

  # Apply base overlays to a fresh package set (evalNeo forces nixpkgs.pkgs from
  # legacyPackages, so config.pkgs would not show the fix).
  pkgsFixed = import inputs.nixpkgs {
    system = "x86_64-linux";
    overlays = cfg.nixpkgs.overlays;
  };

  docFixed =
    (pkgsFixed.python3.doc.preBuildSphinx or null)
    != null
    || lib.versionOlder pkgsFixed.python3.pythonVersion "3.14";
in {
  flake.checks.x86_64-linux.python-docs = check.problemsCheck pkgs "python-docs-check" "python docs guarded" (
    lib.optional cfg.documentation.doc.enable
    "documentation.doc.enable must be false on neo base (python3.doc breaks system builds)"
    ++ lib.optional (!docFixed)
    "base overlay must set python3.doc.preBuildSphinx (or python must be older than 3.14)"
  );
}
