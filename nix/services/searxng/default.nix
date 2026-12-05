{...}: {
  flake.modules.nixos.searxng = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.searxng;
      appdata = cfg.appdata;
    in {
      config = mkIf cfg.enabled (mkMerge [
        {neo.core.containerDirs.searxng-redis = [appdata];}
        (lib.neo.mkRedisSidecar config {
          name = "searxng-redis";
          image = cfg.containers."searxng-redis";
          inherit appdata;
          dataDir = "redis";
          cmd = [
            "valkey-server"
            "--save"
            "30"
            "1"
            "--loglevel"
            "warning"
          ];
        })
        {
          neo.core.containerDirs.searxng = [
            appdata
            "${appdata}/searxng"
            "${appdata}/cache"
          ];

          virtualisation.oci-containers.containers = {
            searxng = {
              image = cfg.containers.searxng;
              environment = {
                SEARXNG_BASE_URL = lib.neo.publicUrl config cfg;
                TZ = config.neo.core.timeZone;
              };
              volumes = [
                "${appdata}/searxng:/etc/searxng:rw"
                "${appdata}/cache:/var/cache/searxng:rw"
              ];
            };
          };
        }
      ]);
    };
}
