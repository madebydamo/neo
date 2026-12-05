# Intercepts Hermes /login with an auto-login page so only tinyauth is user-facing.
{...}: {
  flake.modules.nixos.hermes-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.hermes;
  in {
    config.neo.services.hermes.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      proxyPass = "http://host.docker.internal:${toString cfg.dashboardPort}/";
      extraLocations = ''

        location = /login {
          default_type text/html;
          charset utf-8;
          add_header Cache-Control "no-store, no-cache, must-revalidate";
          alias /config/www/hermes-autologin.html;
          ${lib.neo.authBlock config cfg}
        }
      '';
    });
  };
}
