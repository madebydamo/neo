# Nextcloud service implementation (db, redis, cron, app, collabora). Web UI is behind tinyauth via swag proxy.
{...}: {
  flake.modules.nixos.nextcloud = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.nextcloud;
      appdata = cfg.appdata;
      host = lib.neo.publicHost config cfg;
      appEnv = {
        MYSQL_HOST = "nextcloud-db";
        MYSQL_DATABASE = "nextcloud";
        MYSQL_USER = "nextcloud";
        REDIS_HOST = "nextcloud-redis";
        OVERWRITEPROTOCOL = "https";
        OVERWRITEHOST = host;
        TRUSTED_PROXIES = "0.0.0.0/32";
        NEXTCLOUD_DEFAULT_GROUP = "all_users";
        TZ = config.neo.core.timeZone;
      };
    in {
      config = mkIf cfg.enabled (mkMerge [
        # Cache only, nothing on disk.
        (lib.neo.mkRedisSidecar config {
          name = "nextcloud-redis";
          image = cfg.containers."nextcloud-redis";
        })
        {
          neo.core.containerDirs.nextcloud-db = [
            {
              dirPath = "${appdata}/db";
              user = "999";
              group = "999";
            }
          ];
          neo.core.containerDirs.nextcloud = [
            {
              dirPath = "${appdata}/html";
              user = "33";
              group = "33";
            }
          ];
          # The db password reaches the containers through env files rendered at activation.
          neo.core.secrets.containerEnv = {
            nextcloud-db = {
              MYSQL_ROOT_PASSWORD = cfg.dbPassword;
              MYSQL_PASSWORD = cfg.dbPassword;
            };
            nextcloud.MYSQL_PASSWORD = cfg.dbPassword;
            nextcloud-cron.MYSQL_PASSWORD = cfg.dbPassword;
          };
          virtualisation.oci-containers.containers = {
            nextcloud-db = {
              image = cfg.containers."nextcloud-db";
              cmd = [
                "--transaction-isolation=READ-COMMITTED"
                "--log-bin=binlog"
                "--binlog-format=ROW"
              ];
              environment = {
                MYSQL_DATABASE = "nextcloud";
                MYSQL_USER = "nextcloud";
                # Runs mariadb-upgrade when the image is newer than the data dir (e.g. 10.6 → 11.4).
                MARIADB_AUTO_UPGRADE = "1";
              };
              volumes = [
                "${appdata}/db:/var/lib/mysql"
              ];
            };

            nextcloud = {
              image = cfg.containers."nextcloud";
              environment = appEnv;
              volumes = [
                "${appdata}/html:/var/www/html"
              ];
              # Named here: the link to Collabora replaces the service network default.
              networks = [(lib.neo.docker.serviceNetwork "nextcloud")];
            };

            nextcloud-cron = {
              image = cfg.containers."nextcloud-cron";
              entrypoint = "/cron.sh";
              environment = appEnv;
              volumes = [
                "${appdata}/html:/var/www/html"
              ];
            };
          };

          # Configure Nextcloud via occ (lib.neo.mkSetupService, non-blocking).
          # Runs occ upgrade when needsDbUpgrade is set (image bumps), then
          # defaults/repair. Retries every 60s until done, then stays active
          # (exited). Requires= on the containers re-runs it after an image update.
          systemd.services.nextcloud-setup = lib.neo.mkSetupService {
            inherit pkgs;
            name = "nextcloud-setup";
            description = "Nextcloud post-install configuration (upgrade, maintenance window, defaults)";
            containers = ["nextcloud-db" "nextcloud-redis" "nextcloud"];
            attachTo = ["nextcloud"];
            script = getExe (pkgs.writeShellApplication {
              name = "nextcloud-setup";
              runtimeInputs = [pkgs.docker pkgs.gnugrep];
              runtimeEnv = {
                NEO_MAINTENANCE_WINDOW_START = toString cfg.maintenanceWindowStart;
                NEO_PHONE_REGION = cfg.defaultPhoneRegion;
                NEO_INSTANCE_ID = cfg.instanceId;
                NEO_HOST = toString host;
              };
              text = builtins.readFile ./setup.sh;
            });
          };
        }
      ]);
    };
}
