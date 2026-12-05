{...}: {
  flake.modules.nixos.dawarich-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.dawarich;
  in {
    config.neo.services.dawarich.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = "dawarich";
      port = cfg.port;
    });
  };
}
