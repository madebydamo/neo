# neo.core.containerImages (nix/modules/core/images.nix, docs/design/nix-images.md).
#
# Eval: an image on two containers sets their image ("<name>:<tag>"), pull =
# never, the preStart loader and stopIfChanged = false; a registry container
# and a container with its own loader (an image string with string context,
# card #214) get nothing and still evaluate; the pre-switch check and the
# cleanup unit (after the containers) are there; the image is listed once; a
# dockerTools image, two images under one name and the removed
# neo.core.images are refused.
#
# Scripts (fake docker): one load for two containers that start together,
# skip when present, a load removes nothing; cleanup removes the old tags,
# keeps the current one, tags in use and other names, and never fails;
# preload never fails the switch and does nothing for `boot`.
{
  config,
  inputs,
  lib,
  ...
}: let
  neoLib = config.flake.lib;
  system = "x86_64-linux";
  n2c = inputs.nix2container.packages.${system}.nix2container;
  pkgs = inputs.nixpkgs.legacyPackages.${system};
  image = n2c.buildImage {
    name = "imgtest";
    config.Cmd = ["${pkgs.busybox}/bin/true"];
  };

  # Another image under the same name.
  otherImage = n2c.buildImage {
    name = "imgtest";
    config.Cmd = ["${pkgs.busybox}/bin/false"];
  };

  # Run by a plugin's own loader, not through neo.core.containerImages.
  oldImage = n2c.buildImage {
    name = "oldloader";
    config.Cmd = ["${pkgs.busybox}/bin/echo"];
  };

  evalWith = extra:
    (inputs.nixpkgs.lib.nixosSystem {
      inherit system;
      specialArgs.lib = neoLib;
      modules = [
        config.flake.nixosModules.default
        {
          boot.isContainer = true;
          fileSystems."/" = {
            device = "x";
            fsType = "ext4";
          };
          system.stateVersion = "24.11";
          neo.services.swag.domain = "example.com";
        }
        extra
      ];
    }).config;

  c = evalWith {
    neo.core.containerImages = {
      imgtest-a = image;
      imgtest-b = image;
    };
    virtualisation.oci-containers.containers = {
      imgtest-c.image = "docker.io/library/nginx:alpine";
      # A plugin's own loader: the ref takes the image's tag, with its string context.
      oldloader.image = "oldloader:${oldImage.imageTag}";
    };
  };

  ctr = c.virtualisation.oci-containers.containers;
  unit = n: c.systemd.services."docker-${n}";
  tag = builtins.unsafeDiscardStringContext image.imageTag;
  hasLoader = n: lib.hasInfix "neo-image-load imgtest ${tag} " (builtins.unsafeDiscardStringContext (unit n).preStart);
  failed = cfg: map (a: a.message) (lib.filter (a: !a.assertion) cfg.assertions);
  refused = cfg: text: lib.any (lib.hasInfix text) (failed cfg);

  badImage = builtins.tryEval (builtins.deepSeq
    (evalWith {
      neo.core.containerImages.bad = pkgs.dockerTools.streamLayeredImage {name = "bad";};
    })
    .virtualisation
    .oci-containers
    .containers
    .bad
    .image
    null);
  conflict = evalWith {
    neo.core.containerImages = {
      imgtest-a = image;
      imgtest-b = otherImage;
    };
  };
  removed = evalWith {neo.core.images.imgtest.image = image;};
  cleanupUnit = c.systemd.services.neo-image-cleanup;

  problems =
    lib.concatMap (n:
      lib.optional (ctr.${n}.image != "imgtest:${tag}") "${n} should run imgtest:<imageTag>, runs ${ctr.${n}.image}"
      ++ lib.optional (!hasLoader n) "docker-${n} has no neo-image-load in its preStart"
      ++ lib.optional (ctr.${n}.pull != "never") "${n} should have pull = never, has ${ctr.${n}.pull}"
      ++ lib.optional ((unit n).stopIfChanged) "docker-${n} should have stopIfChanged = false")
    ["imgtest-a" "imgtest-b"]
    ++ lib.concatMap (n:
      lib.optional (lib.hasInfix "neo-image-load" ((unit n).preStart or "")) "${n} (not a Nix image of Neo) got the loader"
      ++ lib.optional (ctr.${n}.pull == "never") "${n} (not a Nix image of Neo) got pull = never"
      ++ lib.optional (!(unit n).stopIfChanged) "${n} (not a Nix image of Neo) lost stopIfChanged")
    ["imgtest-c" "oldloader"]
    ++ lib.optional (!(lib.hasInfix "neo-image-preload" (c.system.preSwitchChecks.neo-images or ""))) "no neo-images pre-switch check"
    ++ lib.optional (!(lib.elem "docker-imgtest-a.service" cleanupUnit.after)) "neo-image-cleanup does not run after docker-imgtest-a"
    ++ lib.optional (failed c != []) "assertions fail on a valid config: ${toString (failed c)}"
    ++ lib.optional badImage.success "a dockerTools image was accepted"
    ++ lib.optional (!(refused conflict "two different images are named imgtest")) "two images under one name were accepted"
    ++ lib.optional (!(refused removed "neo.core.containerImages")) "the removed neo.core.images was accepted";
  # The image list, read at build time (the pre-switch check's script).
  preloadCmd = lib.head (lib.splitString " " c.system.preSwitchChecks.neo-images);
in {
  perSystem = {pkgs, ...}: {
    checks.nix-images = pkgs.runCommand "nix-images" {nativeBuildInputs = [pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gnugrep pkgs.util-linux];} ''
      ${lib.concatMapStrings (p: "echo ${lib.escapeShellArg "FAIL ${p}"} >&2\n") problems}
      ${lib.optionalString (problems != []) "exit 1"}
      set -euo pipefail

      # Fake docker: images in $D/images, container images in $D/containers.
      D=$PWD/docker; mkdir -p "$D" bin; touch "$D/images" "$D/containers" "$D/loads"
      export D NEO_IMAGE_STATE=$PWD/state
      cat > bin/docker <<'EOF'
      #!/usr/bin/env bash
      case "$1 $2" in
        "image inspect") grep -qxF "$3" "$D/images" ;;
        "image ls") grep "^$3:" "$D/images" | cut -d: -f2 || true ;;
        "ps -a") cat "$D/containers" ;;
        "rmi "*) grep -qxF "$2" "$D/containers" && exit 1
                 grep -vxF "$2" "$D/images" > "$D/i" || true; mv "$D/i" "$D/images" ;;
        "info"*) [ ! -e "$D/down" ] ;;
        *) echo "fake docker: $*" >&2; exit 2 ;;
      esac
      EOF
      # Fake copy-to: docker-daemon:NAME:TAG → one load.
      cat > bin/copy <<'EOF'
      #!/usr/bin/env bash
      sleep 1
      echo "''${1#docker-daemon:}" >> "$D/images"; echo "''${1#docker-daemon:}" >> "$D/loads"
      EOF
      cat > bin/copy-fails <<'EOF'
      #!/usr/bin/env bash
      exit 3
      EOF
      cat > bin/neo-image-load <<EOF
      #!/usr/bin/env bash
      exec bash -euo pipefail ${../modules/core/image-load.sh} "\$@"
      EOF
      cat > bin/neo-image-cleanup <<EOF
      #!/usr/bin/env bash
      exec bash -euo pipefail ${../modules/core/image-cleanup.sh} "\$@"
      EOF
      chmod +x bin/*
      patchShebangs bin >/dev/null
      export PATH=$PWD/bin:$PATH
      copy=$PWD/bin/copy

      fail() { echo "FAIL $*" >&2; exit 1; }
      loads() { grep -cxF "$1" "$D/loads" || true; }

      # Two containers of one image start together: one load.
      neo-image-load app t1 "$copy" & neo-image-load app t1 "$copy" & wait
      [ "$(loads app:t1)" = 1 ] || fail "shared image loaded $(loads app:t1) times"
      echo "ok   shared image loaded once"

      neo-image-load app t1 "$copy" | grep -q "already loaded" || fail "present image not skipped"
      [ "$(loads app:t1)" = 1 ] || fail "present image loaded again"
      echo "ok   present image skipped"

      # A load never removes: t1 stays when t2 is loaded.
      neo-image-load app t2 "$copy" >/dev/null
      grep -qxF app:t1 "$D/images" || fail "a load removed app:t1"
      echo "ok   a load removes nothing"

      # Cleanup with the current tag t4: t1 unused → removed; t2 in use → kept;
      # t4 current → kept; other names untouched.
      printf 'app:t3\napp:t4\nother:x\n' >> "$D/images"
      echo app:t2 > "$D/containers"
      export NEO_IMAGE_LIST=$PWD/list
      printf 'app t4 %s\n' "$copy" > list
      neo-image-cleanup >/dev/null
      grep -qxF app:t1 "$D/images" && fail "unused old tag app:t1 kept"
      grep -qxF app:t3 "$D/images" && fail "unused old tag app:t3 kept"
      grep -qxF app:t2 "$D/images" || fail "tag in use app:t2 removed"
      grep -qxF app:t4 "$D/images" || fail "current tag app:t4 removed"
      grep -qxF other:x "$D/images" || fail "another image's tag removed"
      touch "$D/down"
      neo-image-cleanup >/dev/null || fail "cleanup failed while Docker was down"
      rm "$D/down"
      echo "ok   cleanup removes old tags, keeps current, in use and other names, never fails"

      # Pre-switch: boot does nothing; switch loads, a failure does not fail it.
      export NEO_IMAGE_JOBS=2 NEO_IMAGE_TIMEOUT=1m
      printf 'p1 a %s\np2 a %s\np3 a %s\n' "$copy" "$PWD/bin/copy-fails" "$copy" > list
      bash -euo pipefail ${../modules/core/image-preload.sh} /sys boot
      [ "$(loads p1:a)" = 0 ] || fail "boot preloaded"
      log=$(bash -euo pipefail ${../modules/core/image-preload.sh} /sys switch) || fail "preload failed the switch"
      [ "$(loads p1:a)" = 1 ] && [ "$(loads p3:a)" = 1 ] || fail "switch did not preload p1 and p3"
      grep -q "could not preload p2:a" <<<"$log" || fail "no warning for p2: $log"
      echo "ok   preload loads, warns, never fails, skips boot"

      # The system's list has the image two containers run, once.
      list=$(grep -o '/nix/store/[^"]*neo-images.list' ${preloadCmd} | head -1)
      [ "$(grep -c '^imgtest ' "$list")" = 1 ] || fail "image list should have imgtest once: $(cat "$list")"
      echo "ok   image list: one line per image"

      echo ok > $out
    '';
  };
}
