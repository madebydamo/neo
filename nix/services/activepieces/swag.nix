{...}: {
  flake.modules.nixos.activepieces-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.activepieces;
  in {
    config.neo.services.activepieces.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = "activepieces";
      port = cfg.port;
    });
  };
}
