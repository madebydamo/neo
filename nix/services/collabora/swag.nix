# Collabora reverse proxy configuration for SWAG.
{...}: {
  flake.modules.nixos.collabora-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.collabora;
    upstream = args:
      lib.neo.swagUpstream ({
          app = "collabora";
          port = 9980;
        }
        // args);
  in {
    config.neo.services.collabora.proxyConf = lib.mkDefault (lib.neo.mkSwagServer {
      inherit cfg;
      maxBodySize = null;
      body = ''
        location / {
          ${upstream {}}
          # proxy.conf already sets Host/Upgrade/Connection/X-Forwarded-*;
          # re-setting Upgrade would send "websocket, websocket" and break WS.
        }

        location ^~ /hosting/ {
          ${upstream {proxyConf = false;}}
          proxy_set_header Host $host;
          proxy_set_header X-Real-IP $remote_addr;
          proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
          proxy_set_header X-Forwarded-Proto $scheme;
        }

        location ^~ /browser/ {
          ${upstream {proxyConf = false;}}
          proxy_set_header Host $host;
          proxy_set_header X-Real-IP $remote_addr;
          proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        }

        location ^~ /cool/ {
          ${upstream {webSocket = true;}}
        }
      '';
    });
  };
}
