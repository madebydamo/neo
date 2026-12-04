# Second example: run the image from image.nix. Same shape as a registry image;
# Neo adds the load, `pull = never` and the restart behaviour itself because the
# image is the ref of a declared image (neo.core.images, image.nix).
# The container is on its service network app-<name>; SWAG reaches it as
# http://<name>:8080.
{...}: {
  neoPlugin.modules.example-nginx = {
    config,
    lib,
    plugin,
    ...
  }: let
    name = plugin.name "example-nginx";
    cfg = config.neo.services.${name};
  in {
    config = lib.mkIf cfg.enabled {
      virtualisation.oci-containers.containers.${name} = {
        image = cfg.containers.${name};
        # The image has no writable directory; nginx keeps its pid and
        # temporary files here.
        extraOptions = ["--tmpfs=/tmp"];
      };
    };
  };
}
