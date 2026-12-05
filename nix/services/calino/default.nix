# No volumes: Calino keeps its data in the browser.
{...}: {
  flake.modules.nixos.calino = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.calino;
    in {
      config = mkIf cfg.enabled {
        virtualisation.oci-containers.containers.calino = {
          image = cfg.containers.calino;
          environment = {
            TZ = config.neo.core.timeZone;
          };
        };
      };
    };
}
