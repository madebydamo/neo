# Second example: a web page served by nginx from an image this plugin builds
# itself with nix2container (image.nix). Use it as the start for your own app
# image; the first example (../example) runs a ready-made registry image.
# Every file under modules/ is auto-imported (import-tree). Do not `imports` siblings.
{...}: {
  neoPlugin.modules.example-nginx-option = {
    lib,
    plugin,
    ...
  }:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; let
      name = plugin.name "example-nginx";
    in {
      options.neo.services.${name} = mkOption {
        type = types.submodule {
          options =
            {
              enabled = mkEnableOption "Example web page from a self-built image${plugin.label}" {rank = 0;};
              # nginx runs as an unprivileged user in the image, so not on 80.
              port = mkOption {
                type = types.port;
                internal = true;
                default = 8080;
                description = "Port the container listens on inside its Docker network";
              };
              greeting = mkOption {
                type = types.str;
                default = "Hello from an image built with Nix";
                rank = 10;
                # The page is part of the image: a new text builds a new image,
                # which Neo copies into Docker before it restarts the app.
                description = "Text shown on the example page";
              };
            }
            // lib.neo.mkReverseProxyOptions {
              subdomain = name;
              # SWAG vhost https://<subdomain>.<domain> -> http://<name>:<port> (port defaults to the port setting).
              proxyTo.app = name;
              auth.publicPaths = ["^/health$"];
            }
            # null: the image is built in image.nix (neo.core.containerImages),
            # so the container gets its unit but no image setting.
            // lib.neo.mkContainerDefinitions {
              ${name} = null;
            }
            // lib.neo.mkServiceMeta {
              category = "Utilities";
              icon = ./icon.svg;
              tagline = "An example page from a self-built image${plugin.label}";
              description = ''
                Example plugin service: a page served by nginx from an image the plugin builds itself.
                Replace this with what your service does for the people using it.
              '';
              notes = ''
                The page and the web server are built into the image. Changing the text builds a new image.
              '';
              projectUrl = "https://nginx.org/";
              license = {
                spdx = "BSD-2-Clause";
                url = "https://nginx.org/LICENSE";
              };
            };
        };
        default = {};
        description = "Example service with a self-built image";
      };
    };
}
