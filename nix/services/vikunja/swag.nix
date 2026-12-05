# proxy.conf already sets Upgrade/Connection and X-Forwarded-* — do not re-set them.
{...}: {
  flake.modules.nixos.vikunja-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.vikunja;
  in {
    config.neo.services.vikunja.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      proxyPass = "http://host.docker.internal:${toString cfg.port}/";
    });
  };
}
