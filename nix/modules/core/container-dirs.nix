# Host directories a container needs, created at the start of its unit (after the network check
# only). Owner neo uid:gid, mode 0755 unless an entry says otherwise; lists from several modules add up.
{...}: {
  flake.modules.nixos.core-container-dirs = {
    config,
    lib,
    ...
  }: {
    options.neo.core.containerDirs = lib.mkOption {
      type = with lib.types; attrsOf (listOf (either str (attrsOf str)));
      default = {};
      internal = true;
      description = "Host directories created before each container starts (docker-<container> preStart).";
    };

    config.systemd.services = lib.mapAttrs' (container: dirs:
      lib.nameValuePair "docker-${container}" {
        preStart = lib.mkOrder 750 (lib.neo.mkEnsureDirs config dirs);
      })
    (lib.filterAttrs (_: dirs: dirs != []) config.neo.core.containerDirs);
  };
}
