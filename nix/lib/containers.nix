# Container, systemd unit, and appdata helpers for image configurability, auto-updates, and neo web UI.
# containers.* uses rank 300 so the group sits after skill (200) in the service form.
{lib, ...}: let
  neoUi = (import ./ui.nix {inherit lib;}).libExtensions.ui.neo.ui;
in {
  libExtensions.containers = {
    neo = rec {
      # Docker healthcheck flags for a container's extraOptions.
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

      # Postgres container for one service: the container, its data directory and
      # POSTGRES_PASSWORD through the secrets. A module fragment for mkMerge.
      # The image and dataPath are tied to the data on disk: never change them
      # for an existing install without a dump and restore.
      # `health` takes the dockerHealthOptions arguments; cmd defaults to pg_isready.
      # `network`: null (default) leaves `networks` to the service network
      # default (docker-network.nix), which needs the sidecar's docker-<name>
      # unit in the service's systemdUnits (list it in mkContainerDefinitions).
      # A network name puts it there instead (`"internal"` was the default
      # before 2026-11).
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

      # Redis container for one service. Without appdata it keeps nothing on disk.
      # A module fragment for mkMerge. `health` takes the dockerHealthOptions
      # arguments; cmd defaults to redis-cli ping. `network` as for mkPostgresSidecar.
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

      # Declares a fixed set of container image options (containers.<name> : str).
      # Only the image string is overridable; keys cannot be added or removed from settings.
      # A container whose image is built with Nix (neo.core.containerImages)
      # takes `null`: it gets its unit, but no image setting (there is no other
      # version to pick, and the docker updater leaves it alone).
      # Optional `rank` (default 300) places the whole containers.* block among top-level siblings.
      # Pass extraUnits for non-docker systemd units.
      # Pass timerUnits for timer-backed oneshots: they stay in the unit list,
      # and the service target arms the timer instead of starting the job.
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
                          # Docker image ("repo:tag") for container ${name}; read by the updater and web UI.
                          description = "Which version of the app to run (image name and tag). Change only if you need a specific version.";
                        }
                    )
                    (filterAttrs (_: image: image != null) containers);
                };
                default = {};
                # Docker image overrides for this service's declared containers.
                description = "Which version of each part of this app runs.";
              }
              // {
                inherit rank;
                ui = neoUi.mkUi {group = neoUi.groups.advanced;};
              };
          }
          // mkSystemdUnits (dockerUnits ++ extraUnits ++ timerUnits)
          // mkSystemdTimers timerUnits;

      # Environment most images (LinuxServer and others) read for file ownership
      # and the operator's time zone. Merge with `//`.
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

      # Subset of systemdUnits whose .timer the service target arms and stops.
      # The matching .service is not started or restarted with the target.
      mkSystemdTimers = timers:
        with lib; {
          systemdTimers = mkOption {
            type = types.listOf types.str;
            default = timers;
            internal = true;
            description = "Timer-backed units. The service target arms the matching .timer and does not start or restart the job.";
          };
        };

      # Declares the host directory that holds this service's mutable app data.
      # Neo web uses it for "Clear appdata" (stop units → rm -rf → start units).
      # Pass an absolute path, typically "${config.neo.core.volumes.appdata}/<name>".
      mkAppdata = path:
        with lib; {
          appdata = mkOption {
            type = types.nullOr types.str;
            default = path;
            internal = true;
            description = "Host path of this service's appdata directory; used by neo web UI clear-appdata (stop related units, remove recursively, start again).";
          };
        };

      # Extra host→container bind mounts as a list of { localPath, containerPath }.
      # Better UI/TOML than attrsOf string: each entry has two clear fields.
      # Merge into a service submodule:
      #   // lib.neo.mkAdditionalMountPoints { rank = 20; app = "Dufs"; example = "/data/Holiday photos"; }
      # Apply in default.nix:
      #   volumes = [ ... ] ++ lib.neo.toOciBindMounts cfg.additionalMountPoints;
      mkAdditionalMountPoints = {
        rank ? 20,
        # App name used in the texts ("Shown in Dufs as").
        app ? "the app",
        # Example containerPath under the app's folder root.
        example ? "/data/Holiday photos",
        # Host directories bind-mounted into the container (localPath:containerPath).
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

      # Turn additionalMountPoints entries into docker/OCI volume specs ("host:container").
      toOciBindMounts = mounts:
        map (m: "${m.localPath}:${m.containerPath}") mounts;

      # Enabled services' container image registry for docker-updater.
      # Only containers whose docker-<name> unit is listed in systemdUnits are
      # included, so optional sidecars gated out of systemdUnits (e.g. tinyauth
      # Entra bridge when entra is off) are not pulled or restarted.
      # Prefer the systemdUnits intersection over the raw containers attrset: image
      # options may still exist for UI overrides while the unit is mkIf'd off.
      getAllContainers = config:
        lib.concatLists (
          lib.mapAttrsToList (
            sname: svc:
              if (svc.enabled or false)
              then let
                units = svc.systemdUnits or [];
              in
                lib.filter (c: lib.elem c.unit units) (
                  lib.mapAttrsToList (
                    cname: cimg: {
                      service = sname;
                      container = cname;
                      image = cimg;
                      unit = "docker-${cname}";
                    }
                  ) (svc.containers or {})
                )
              else []
          ) (config.neo.services or {})
        );
    };
  };
}
