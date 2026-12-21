{lib, ...}: let
  neoUi = (import ./ui.nix {inherit lib;}).libExtensions.ui.neo.ui;
in {
  libExtensions.containers = {
    neo = rec {
      enabledServices = config: lib.filterAttrs (_: svc: svc.enabled or false) (config.neo.services or {});

      dockerHealthOptions = {
        cmd,
        interval,
        timeout,
        retries,
        startPeriod ? null,
      }:
        [
          "--health-cmd=${cmd}"
          "--health-interval=${interval}"
          "--health-timeout=${timeout}"
          "--health-retries=${toString retries}"
        ]
        ++ lib.optional (startPeriod != null) "--health-start-period=${startPeriod}";

      # The image and dataPath are tied to the data on disk. A cluster only opens with its
      # own major version: the image tag carries it (postgres:19-vectorchord1.5.0,
      # postgres:16-alpine), and a newer major on an existing cluster refuses to start with a
      # FATAL from the image. Images built for Immich, Supabase and Neo's own sidecars ship an
      # `-upgrade` variant of the same tag (e.g. postgres:19-vectorchord1.5.0-upgrade) that runs
      # pg_upgrade once, archives the old cluster as <dataDir>/<old major>.bak and logs "switch
      # to the same tag without -upgrade"; set the container tag to that variant (settings.toml
      # or the Access page), activate, then set it back. The dataPath is different: moving it
      # needs a dump and restore.
      mkPostgresSidecar = config: {
        name,
        image,
        appdata,
        db,
        user ? db,
        password ? null,
        dataPath ? "/var/lib/postgresql/data",
        dataDir ? "pgdata",
        environment ? {},
        health ? null,
        extraOptions ? [],
        network ? null,
      }: {
        neo.core.containerDirs.${name} = ["${appdata}/${dataDir}"];
        neo.core.secrets.containerEnv = lib.optionalAttrs (password != null) {
          ${name}.POSTGRES_PASSWORD = password;
        };
        virtualisation.oci-containers.containers.${name} = {
          inherit image;
          environment =
            {
              POSTGRES_DB = db;
              POSTGRES_USER = user;
            }
            // environment;
          volumes = ["${appdata}/${dataDir}:${dataPath}"];
          extraOptions =
            extraOptions
            ++ lib.optionals (health != null) (dockerHealthOptions ({cmd = "pg_isready -U ${user} -d ${db}";} // health));
          networks = lib.mkIf (network != null) [network];
        };
      };

      # Without appdata it keeps nothing on disk.
      mkRedisSidecar = config: {
        name,
        image,
        appdata ? null,
        dataDir ? "redisdata",
        cmd ? [],
        health ? null,
        network ? null,
      }: {
        neo.core.containerDirs = lib.optionalAttrs (appdata != null) {
          ${name} = ["${appdata}/${dataDir}"];
        };
        virtualisation.oci-containers.containers.${name} = {
          inherit image cmd;
          volumes = lib.optional (appdata != null) "${appdata}/${dataDir}:/data";
          extraOptions = lib.optionals (health != null) (dockerHealthOptions ({cmd = "redis-cli ping";} // health));
          networks = lib.mkIf (network != null) [network];
        };
      };

      # A container with a Nix-built image (neo.core.containerImages) takes null: a unit, no image setting.
      # Do not call mkSystemdUnits after this.
      mkContainerDefinitions = argset:
        with lib; let
          extraUnits = argset.extraUnits or [];
          timerUnits = argset.timerUnits or [];
          rank = argset.rank or 300;
          containers = removeAttrs argset ["extraUnits" "rank" "timerUnits"];
          dockerUnits = map (n: "docker-${n}") (attrNames containers);
        in
          {
            containers =
              mkOption {
                type = types.submodule {
                  options =
                    mapAttrs (
                      name: image:
                        mkOption {
                          type = types.str;
                          default = image;
                          description = "Which version of the app to run (image name and tag). Change only if you need a specific version.";
                        }
                    )
                    (filterAttrs (_: image: image != null) containers);
                };
                default = {};
                description = "Which version of each part of this app runs.";
              }
              // {
                inherit rank;
                ui = neoUi.mkUi {group = neoUi.groups.advanced;};
              };
          }
          // mkSystemdUnits (dockerUnits ++ extraUnits ++ timerUnits)
          // mkSystemdTimers timerUnits;

      linuxserverEnv = config: {
        PUID = toString config.neo.core.uid;
        PGID = toString config.neo.core.gid;
        TZ = config.neo.core.timeZone;
      };

      mkSystemdUnits = units:
        with lib; {
          systemdUnits = mkOption {
            type = types.listOf types.str;
            default = units;
            internal = true;
            description = "Systemd unit names (without .service) managed by this service for neo web UI status/logs/control.";
          };
        };

      mkSystemdTimers = timers:
        with lib; {
          systemdTimers = mkOption {
            type = types.listOf types.str;
            default = timers;
            internal = true;
            description = "Timer-backed units. The service target arms the matching .timer and does not start or restart the job.";
          };
        };

      mkAppdata = path:
        with lib; {
          appdata = mkOption {
            type = types.nullOr types.str;
            default = path;
            internal = true;
            description = "Host path of this service's appdata directory; used by neo web UI clear-appdata (stop related units, remove recursively, start again).";
          };
        };

      # Use with toOciBindMounts in default.nix.
      mkAdditionalMountPoints = {
        rank ? 20,
        app ? "the app",
        example ? "/data/Holiday photos",
        description ? "More folders from your server to show in ${app}.",
      }:
        with lib; {
          additionalMountPoints =
            mkOption {
              type = types.listOf (types.submodule {
                options = {
                  localPath =
                    mkOption {
                      type = types.str;
                      description = "The folder on your server, e.g. /var/neo/DATA/Media/Movies.";
                    }
                    // {
                      rank = 0;
                      ui = neoUi.mkUi {label = "Folder on the server";};
                    };
                  containerPath =
                    mkOption {
                      type = types.str;
                      description = "Where the folder shows up in ${app}, e.g. ${example}.";
                    }
                    // {
                      rank = 10;
                      ui = neoUi.mkUi {label = "Shown in ${app} as";};
                    };
                };
              });
              default = [];
              description = description;
            }
            // {
              inherit rank;
              ui = neoUi.mkUi {label = "Extra folders";};
            };
        };

      toOciBindMounts = mounts:
        map (m: "${m.localPath}:${m.containerPath}") mounts;

      # Only docker-<c> listed in systemdUnits: a sidecar gated out of them is not pulled or restarted.
      getAllContainers = config:
        lib.concatLists (
          lib.mapAttrsToList (
            sname: svc:
              lib.filter (c: lib.elem c.unit (svc.systemdUnits or [])) (
                lib.mapAttrsToList (
                  cname: cimg: {
                    service = sname;
                    container = cname;
                    image = cimg;
                    unit = "docker-${cname}";
                  }
                ) (svc.containers or {})
              )
          ) (enabledServices config)
        );
    };
  };
}
