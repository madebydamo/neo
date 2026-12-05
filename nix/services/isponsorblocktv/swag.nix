{...}: {
  flake.modules.nixos.isponsorblocktv-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.isponsorblocktv;
  in {
    config.neo.services.isponsorblocktv.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      proxyPass = "http://host.docker.internal:${toString cfg.port}";
      maxBodySize = null;
    });
  };
}
