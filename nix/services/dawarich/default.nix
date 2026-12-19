{...}: {
  flake.modules.nixos.dawarich = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.dawarich;
      appdata = cfg.appdata;
      dbUser = "dawarich";
      dbName = "dawarich";
      publicHost = lib.defaultTo "" (lib.neo.publicHost config cfg);
      # Production rejects Host values that are not listed. Healthchecks use 127.0.0.1.
      applicationHosts = concatStringsSep "," (unique (
        ["localhost" "127.0.0.1" "::1" publicHost] ++ cfg.customDomains
      ));
      inherit (cfg) dbPassword;
    in {
      config = mkIf cfg.enabled (mkMerge [
        (lib.neo.mkPostgresSidecar config {
          name = "dawarich-db";
          image = cfg.containers."dawarich-db";
          inherit appdata;
          db = dbName;
          user = dbUser;
          password = dbPassword;
          # Upstream shm_size. The official image enables PostGIS on POSTGRES_DB at first init.
          extraOptions = ["--shm-size=1g"];
          health = {
            interval = "10s";
            timeout = "10s";
            retries = 5;
            startPeriod = "30s";
          };
        })
        (lib.neo.mkRedisSidecar config {
          name = "dawarich-redis";
          image = cfg.containers."dawarich-redis";
          inherit appdata;
          # Upstream RDB snapshots. AOF is off so a crash can drop the newest jobs.
          cmd = [
            "redis-server"
            "--save"
            "3600"
            "1"
            "--appendonly"
            "no"
          ];
          health = {
            cmd = "redis-cli -e ping";
            interval = "10s";
            timeout = "10s";
            retries = 5;
            startPeriod = "30s";
          };
        })
        {
          assertions =
            lib.neo.requireSecrets "dawarich" cfg [
              "dbPassword"
              {
                name = "secretKeyBase";
                minLength = 32;
                forbid = ["CHANGE_ME"];
              }
            ]
            ++ [
              {
                assertion = publicHost != "";
                message = "neo.services.dawarich: subdomain and services.swag.domain must be set when enabled.";
              }
            ];

          neo.core.containerDirs.dawarich = [
            "${appdata}/public"
            "${appdata}/storage"
            "${appdata}/watched"
          ];

          neo.core.secrets.containerEnv.dawarich = {
            SECRET_KEY_BASE = cfg.secretKeyBase;
            DATABASE_PASSWORD = dbPassword;
          };

          virtualisation.oci-containers.containers.dawarich = {
            image = cfg.containers.dawarich;
            # Image ENTRYPOINT is `bundle exec`. The web script migrates, seeds, then execs the command.
            entrypoint = "web-entrypoint.sh";
            cmd = ["bin/rails" "server" "-p" (toString cfg.port) "-b" "::"];
            dependsOn = ["dawarich-db" "dawarich-redis"];
            environment = {
              RAILS_ENV = "production";
              RAILS_LOG_TO_STDOUT = "true";
              SELF_HOSTED = "true";
              STORE_GEODATA = "true";
              APPLICATION_PROTOCOL = "https";
              APPLICATION_HOSTS = applicationHosts;
              # Absolute links in mail (invites, password reset). No scheme, no slash.
              DOMAIN = publicHost;
              TIME_ZONE = config.neo.core.timeZone;
              REDIS_URL = "redis://dawarich-redis:6379";
              DATABASE_HOST = "dawarich-db";
              DATABASE_PORT = "5432";
              DATABASE_USERNAME = dbUser;
              DATABASE_NAME = dbName;
              SIDEKIQ_EMBEDDED = "true";
              WEB_CONCURRENCY = "0";
              BACKGROUND_PROCESSING_CONCURRENCY = "2";
            };
            volumes = [
              "${appdata}/public:/var/app/public"
              "${appdata}/watched:/var/app/tmp/imports/watched"
              "${appdata}/storage:/var/app/storage"
            ];
            extraOptions =
              ["--stop-timeout=60"]
              ++ lib.neo.dockerHealthOptions {
                # APPLICATION_PROTOCOL=https turns on force_ssl, so plain HTTP is a 301.
                # The header is what SWAG sends. Without it wget follows https://127.0.0.1 and fails.
                cmd = "wget -qO - --header=X-Forwarded-Proto:https http://127.0.0.1:${toString cfg.port}/api/v1/health";
                interval = "10s";
                timeout = "10s";
                retries = 30;
                startPeriod = "60s";
              };
          };
        }
      ]);
    };
}
