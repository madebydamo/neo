# Images a plugin builds with Nix (docs/design/nix-images.md).
#
#   neo.core.images.${name}.image = nix2container.buildImage { … };
#   virtualisation.oci-containers.containers.<c>.image = config.neo.core.images.${name}.ref;
#
# Declare the image outside `mkIf cfg.enabled`: the container option's default
# reads its ref also while the service is off. Only images that a container
# runs are built, loaded and preloaded.
#
# The attribute name is the Docker repository (use plugin.name). For every
# container whose image is a declared `ref`, Neo:
#
# - loads the image in the container's preStart (neo-image-load start), from
#   the same generation as the container, under one lock per image, and
#   removes the image's older tags afterwards. Every start retries a failed
#   load; nothing depends on unit ordering (card #132: a separate loader unit
#   could stay active on the old generation's script);
# - copies new images before the switch stops anything, in a pre-switch check
#   (neo-image-preload), so the old containers run during the copy. It never
#   fails the switch;
# - sets pull = "never" and stopIfChanged = false: the image is local, and a
#   changed container is restarted after the activation instead of being
#   stopped before it, so it is down only for its own stop and start;
# - leaves the image out of the docker updater's pulls (docker-updater).
#
# nix2container comes from Neo's own pin, as the module argument
# `nix2container` (and the perSystem argument of flakeModules.plugin).
{inputs, ...}: {
  flake.modules.nixos.core-images = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.core.images;
    system = pkgs.stdenv.hostPlatform.system;

    load = pkgs.writeShellApplication {
      name = "neo-image-load";
      runtimeInputs = [pkgs.coreutils pkgs.docker pkgs.findutils pkgs.gnugrep pkgs.util-linux];
      text = builtins.readFile ./image-load.sh;
    };

    # ref → { name; tag; copyTo; }
    byRef = lib.mapAttrs' (name: img:
      lib.nameValuePair img.ref {
        inherit name;
        tag = builtins.unsafeDiscardStringContext img.image.imageTag;
        copyTo = lib.getExe img.image.copyTo;
      })
    cfg;

    containers = config.virtualisation.oci-containers.containers;
    usesNixImage = c: byRef ? ${c.image};
    nixContainers = lib.filterAttrs (_: usesNixImage) containers;

    # Same rule as neo-plugin-instances: a tag that is a Nix store hash.
    nixTagged = image: builtins.match ".*:[0-9a-z]{32}" image != null;
    undeclared = lib.attrNames (lib.filterAttrs (_: c: nixTagged c.image && !usesNixImage c) containers);

    # Only images a container runs: a plugin declares its image also while the
    # service is off (the container option's default reads its ref), and such
    # an image is neither built nor copied.
    usedRefs = lib.unique (lib.mapAttrsToList (_: c: c.image) nixContainers);
    preloadList = pkgs.writeText "neo-image-preload.list" (lib.concatMapStrings (ref: let
      i = byRef.${ref};
    in
      lib.optionalString cfg.${i.name}.preload "${i.name} ${i.tag} ${i.copyTo}\n")
    usedRefs);

    preload = pkgs.writeShellApplication {
      name = "neo-image-preload";
      runtimeInputs = [load pkgs.coreutils pkgs.docker];
      runtimeEnv = {
        NEO_IMAGE_LIST = preloadList;
        NEO_IMAGE_JOBS = "2";
        NEO_IMAGE_TIMEOUT = "30m";
      };
      text = builtins.readFile ./image-preload.sh;
    };
  in {
    options.neo.core.images = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule ({
        name,
        config,
        ...
      }: {
        options = {
          image = lib.mkOption {
            type = lib.types.package;
            description = "The image, built with nix2container (the `nix2container` module argument).";
          };
          ref = lib.mkOption {
            type = lib.types.str;
            readOnly = true;
            default =
              if config.image ? copyTo && config.image ? imageTag
              # Without string context: the image reaches the system closure
              # through the loader, and refs are attribute names in byRef.
              then "${name}:${builtins.unsafeDiscardStringContext config.image.imageTag}"
              else throw "neo.core.images.${name}.image is not a nix2container image: build it with nix2container.buildImage (the `nix2container` module argument).";
            defaultText = lib.literalExpression ''"<name>:''${image.imageTag}"'';
            description = "The image reference for the containers that run it.";
          };
          preload = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Copy the image during a switch before the old containers stop.";
          };
        };
      }));
      default = {};
      internal = true;
      description = "Images built with Nix, loaded into Docker by Neo (docs/design/nix-images.md).";
    };

    # Only the containers that run a declared image; set from inside each
    # container, since the list of containers cannot depend on itself.
    options.virtualisation.oci-containers.containers = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule ({config, ...}: {
        config.pull = lib.mkIf (byRef ? ${config.image}) "never";
      }));
    };

    config = lib.mkMerge [
      {
        _module.args.nix2container = inputs.nix2container.packages.${system}.nix2container;
      }

      (lib.mkIf (cfg != {}) {
        assertions =
          lib.mapAttrsToList (name: _: {
            assertion = builtins.match "[a-z0-9]+([._-][a-z0-9]+)*" name != null;
            message = "neo.core.images.${name}: the name is a Docker repository: lower-case letters, digits and . _ - between them.";
          })
          cfg;

        systemd.services = lib.mapAttrs' (cname: c: let
          i = byRef.${c.image};
        in
          lib.nameValuePair "docker-${cname}" {
            preStart = lib.mkOrder 800 "${lib.getExe load} start ${i.name} ${i.tag} ${i.copyTo}";
            stopIfChanged = false;
          })
        nixContainers;

        system.preSwitchChecks.neo-images = lib.mkIf (usedRefs != []) "${lib.getExe preload} \"$@\" || true";
      })

      {
        warnings = lib.optional (undeclared != []) (
          "Containers ${lib.concatStringsSep ", " undeclared} run an image built with Nix that is not declared in neo.core.images. "
          + "Declare it there and drop the plugin's own loader: the loader shapes plugins use load the image while the app is down, "
          + "and a separate loader unit can miss a new image (docs/design/nix-images.md)."
        );
      }
    ];
  };
}
