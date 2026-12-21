{...}: {
  flake.modules.nixos.core-postgres-upgrade = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.core.postgresUpgrades;
    upgrade = pkgs.writeShellApplication {
      name = "neo-postgres-upgrade";
      runtimeInputs = [config.virtualisation.docker.package pkgs.coreutils pkgs.gnused pkgs.gnugrep];
      text = builtins.readFile ./postgres-upgrade.sh;
    };
  in {
    options.neo.core.postgresUpgrades = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule {
        options = {
          hostDir = lib.mkOption {type = lib.types.str;};
          dataPath = lib.mkOption {type = lib.types.str;};
          user = lib.mkOption {type = lib.types.str;};
          db = lib.mkOption {type = lib.types.str;};
        };
      });
      default = {};
      internal = true;
      description = "PostgreSQL containers whose cluster is upgraded in place with the image's -upgrade variant when the image is a newer major version.";
    };

    config.systemd.services = lib.mapAttrs' (container: u:
      lib.nameValuePair "docker-${container}" {
        preStart = lib.mkOrder 900 (lib.escapeShellArgs [
          (lib.getExe upgrade)
          container
          config.virtualisation.oci-containers.containers.${container}.image
          u.hostDir
          u.dataPath
          u.user
          u.db
        ]);
      })
    cfg;
  };
}
