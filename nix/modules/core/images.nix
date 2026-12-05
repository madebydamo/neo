# Images built with Nix, one per container (docs/design/nix-images.md): loaded in the container's
# preStart (no loader unit to go stale), preloaded before a switch, old tags removed after it.
{inputs, ...}: {
  flake.modules.nixos.core-images = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.core.containerImages;
    system = pkgs.stdenv.hostPlatform.system;

    # container → { name; tag; copyTo; ref; }. Name and tag without string
    # context: they are Docker names, and the image reaches the system closure
    # through copyTo.
    images = lib.mapAttrs (container: image:
      if image ? copyTo && image ? imageTag && image ? imageName
      then rec {
        name = builtins.unsafeDiscardStringContext image.imageName;
        tag = builtins.unsafeDiscardStringContext image.imageTag;
        ref = "${name}:${tag}";
        copyTo = lib.getExe image.copyTo;
      }
      else throw "neo.core.containerImages.${container} is not a nix2container image: build it with nix2container.buildImage (the `nix2container` module argument).")
    cfg;

    # One line per image name: "NAME TAG COPY_TO".
    byName = lib.groupBy (i: i.name) (lib.attrValues images);
    imageList = pkgs.writeText "neo-images.list" (lib.concatMapStrings (is: let
      i = lib.head is;
    in "${i.name} ${i.tag} ${i.copyTo}\n") (lib.attrValues byName));
    conflicts = lib.filterAttrs (_: is: lib.length (lib.unique (map (i: i.tag) is)) > 1) byName;

    load = pkgs.writeShellApplication {
      name = "neo-image-load";
      runtimeInputs = [pkgs.coreutils pkgs.docker pkgs.util-linux];
      runtimeEnv.NEO_IMAGE_STATE = "/run/neo/images";
      text = builtins.readFile ./image-load.sh;
    };

    preload = pkgs.writeShellApplication {
      name = "neo-image-preload";
      runtimeInputs = [load pkgs.coreutils pkgs.docker];
      runtimeEnv = {
        NEO_IMAGE_LIST = imageList;
        NEO_IMAGE_JOBS = "2";
        NEO_IMAGE_TIMEOUT = "30m";
      };
      text = builtins.readFile ./image-preload.sh;
    };

    cleanup = pkgs.writeShellApplication {
      name = "neo-image-cleanup";
      runtimeInputs = [pkgs.coreutils pkgs.docker pkgs.gnugrep pkgs.util-linux];
      runtimeEnv = {
        NEO_IMAGE_LIST = imageList;
        NEO_IMAGE_STATE = "/run/neo/images";
      };
      text = builtins.readFile ./image-cleanup.sh;
    };
  in {
    imports = [
      # Remove after 2027-03 (neo.core.images went away 2026-12).
      (lib.mkRemovedOptionModule ["neo" "core" "images"] "Set the image on the container instead: neo.core.containerImages.<container> = nix2container.buildImage { name = plugin.name \"<service>\"; … }, inside mkIf cfg.enabled, and list the container with null in mkContainerDefinitions (docs/design/nix-images.md).")
    ];

    options.neo.core.containerImages = lib.mkOption {
      type = lib.types.attrsOf lib.types.package;
      default = {};
      internal = true;
      description = "Images built with nix2container, by container name. Neo sets the container's image and loads it into Docker (docs/design/nix-images.md).";
    };

    config = lib.mkMerge [
      {
        _module.args.nix2container = inputs.nix2container.packages.${system}.nix2container;
      }

      (lib.mkIf (cfg != {}) {
        assertions =
          lib.mapAttrsToList (name: _: {
            assertion = builtins.match "[a-z0-9]+([._-][a-z0-9]+)*" name != null;
            message = "neo.core.containerImages: the image name ${name} is a Docker repository: lower-case letters, digits and . _ - between them.";
          })
          byName
          ++ lib.mapAttrsToList (name: is: {
            assertion = false;
            message = "neo.core.containerImages: two different images are named ${name} (${lib.concatMapStringsSep ", " (i: i.ref) is}). Give each image its own name.";
          })
          conflicts;

        virtualisation.oci-containers.containers =
          lib.mapAttrs (_: i: {
            image = i.ref;
            pull = "never";
          })
          images;

        systemd.services = lib.mapAttrs' (container: i:
          lib.nameValuePair "docker-${container}" {
            preStart = lib.mkOrder 800 "${lib.getExe load} ${i.name} ${i.tag} ${i.copyTo}";
            stopIfChanged = false;
          })
        images;

        system.preSwitchChecks.neo-images = "${lib.getExe preload} \"$@\" || true";
      })

      # Always there, also without images: it is Neo's own unit, and plugin
      # checks (neo-plugin-instances) compare a host with and without the
      # plugin. Without images it removes nothing. It runs again whenever the
      # list changes, after the switch has restarted the containers (After=: a
      # start waits for their jobs).
      {
        systemd.services.neo-image-cleanup = {
          description = "Remove old versions of the images built with Nix";
          wantedBy = ["multi-user.target"];
          after = ["docker.service"] ++ map (c: "docker-${c}.service") (lib.attrNames images);
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            ExecStart = lib.getExe cleanup;
          };
        };
      }
    ];
  };
}
