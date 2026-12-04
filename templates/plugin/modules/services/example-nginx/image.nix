# The image of the second example, built with nix2container.
#
# - `nix2container` is a module argument from Neo (Neo's pin). Do not add your
#   own nix2container input and do not use dockerTools: Neo refuses both.
# - Declare it in neo.core.images under the service name. Neo loads it into
#   Docker when the container starts, copies a new version before a switch
#   stops the old container, and removes old versions. No loader unit.
# - Declare it outside `mkIf cfg.enabled`: the container option's default
#   (option.nix) reads its ref also while the service is off. An image that no
#   container runs is never built or copied.
{...}: {
  neoPlugin.modules.example-nginx-image = {
    config,
    lib,
    pkgs,
    plugin,
    nix2container,
    ...
  }: let
    name = plugin.name "example-nginx";
    cfg = config.neo.services.${name};

    site = pkgs.writeTextDir "index.html" ''
      <!doctype html>
      <title>Example</title>
      <h1>${lib.escapeXML cfg.greeting}</h1>
    '';

    # Everything nginx writes goes to /tmp (a tmpfs, default.nix) or stderr.
    nginxConf = pkgs.writeText "nginx.conf" ''
      daemon off;
      pid /tmp/nginx.pid;
      error_log stderr;
      events {}
      http {
        include ${pkgs.nginx}/conf/mime.types;
        access_log /dev/stdout;
        client_body_temp_path /tmp/client_body;
        proxy_temp_path /tmp/proxy;
        fastcgi_temp_path /tmp/fastcgi;
        uwsgi_temp_path /tmp/uwsgi;
        scgi_temp_path /tmp/scgi;
        server {
          listen ${toString cfg.port};
          root ${site};
          location = /health {
            default_type text/plain;
            return 200 "ok\n";
          }
        }
      }
    '';
  in {
    neo.core.images.${name}.image = nix2container.buildImage {
      inherit name;
      config = {
        # -e: the built-in error log path does not exist in the image.
        Cmd = ["${pkgs.nginx}/bin/nginx" "-c" "${nginxConf}" "-e" "stderr"];
        # nobody: the app does not run as root in the container.
        User = "65534:65534";
        ExposedPorts."${toString cfg.port}/tcp" = {};
      };
    };
  };
}
