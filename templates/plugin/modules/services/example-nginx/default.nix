# Second example: run the image from image.nix. Neo sets `image` and
# `pull = never` and adds the load and the restart behaviour, because image.nix
# sets neo.core.containerImages for this container.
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
        # The image has no writable directory; nginx keeps its pid and
        # temporary files here.
        extraOptions = ["--tmpfs=/tmp"];
      };
    };
  };
}
