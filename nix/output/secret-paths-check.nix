{
  config,
  lib,
  ...
}: let
  check = import ./_check.nix {inherit lib;};
  extract = neoFlake: import ../../cli/src/commands/web/nix/extract_secret_paths.nix {inherit neoFlake;};
  fromFlake = (extract config.flake).paths;
  fromString = builtins.tryEval (builtins.deepSeq (extract "git+file:///nonexistent").paths null);
in {
  perSystem = {pkgs, ...}: {
    checks.secret-paths = check.casesCheck pkgs "secret-paths" {
      finds-secret-settings = builtins.elem ["core" "git" "tokens"] fromFlake;
      fails-without-a-flake = !fromString.success;
    };
  };
}
