{...}: {
  flake.modules.nixos.bentopdf-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.bentopdf;
  in {
    config.neo.services.bentopdf.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = "bentopdf";
      port = cfg.port;
    });
  };
}
