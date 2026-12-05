{...}: {
  flake.modules.nixos.convertx-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.convertx;
  in {
    config.neo.services.convertx.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = "convertx";
      port = cfg.port;
    });
  };
}
