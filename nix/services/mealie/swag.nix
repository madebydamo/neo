{...}: {
  flake.modules.nixos.mealie-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.mealie;
  in {
    config.neo.services.mealie.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = "mealie";
      port = cfg.port;
    });
  };
}
