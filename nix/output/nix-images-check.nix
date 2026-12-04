# neo.core.images (nix/modules/core/images.nix, docs/design/nix-images.md).
#
# Eval: a declared image gives its containers the preStart loader, pull=never
# and stopIfChanged=false, also when two containers share it; a container whose
# image is overridden with a registry image gets nothing; the pre-switch check
# is there; an undeclared Nix-built image warns; a dockerTools image is refused.
#
# Scripts (fake docker): load once, skip when present, one load for two
# containers that start together, cleanup keeps tags in use and the preloaded
# tag, preload never cleans and never fails the switch, and does nothing for
# `boot`.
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
    name = "anything";
    config.Cmd = ["${pkgs.busybox}/bin/true"];
  };

  idleImage = n2c.buildImage {
    name = "idle";
    config.Cmd = ["${pkgs.busybox}/bin/false"];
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

  c = evalWith ({config, ...}: let
    ref = config.neo.core.images.imgtest.ref;
  in {
    neo.core.images.imgtest.image = image;
    # Declared, but no container runs it (a plugin whose service is off).
    neo.core.images.idle.image = idleImage;
    virtualisation.oci-containers.containers = {
      imgtest-a.image = ref;
      imgtest-b.image = ref;
      imgtest-c.image = "docker.io/library/nginx:alpine";
      oldloader.image = "oldloader:0123456789abcdefghijklmnopqrstuv";
    };
  });

  ref = c.neo.core.images.imgtest.ref;
  ctr = c.virtualisation.oci-containers.containers;
  unit = n: c.systemd.services."docker-${n}";
  tag = builtins.unsafeDiscardStringContext image.imageTag;
  hasLoader = n: lib.hasInfix "neo-image-load start imgtest ${tag} " (builtins.unsafeDiscardStringContext (unit n).preStart);

  badImage =
    builtins.tryEval
    (evalWith {
      neo.core.images.bad.image = pkgs.dockerTools.streamLayeredImage {name = "bad";};
    }).neo.core.images.bad.ref;

  problems =
    lib.optional (ref != "imgtest:${tag}") "ref should be imgtest:<imageTag>, is ${ref}"
    ++ lib.concatMap (n:
      lib.optional (!hasLoader n) "docker-${n} has no neo-image-load in its preStart"
      ++ lib.optional (ctr.${n}.pull != "never") "${n} should have pull = never, has ${ctr.${n}.pull}"
      ++ lib.optional ((unit n).stopIfChanged) "docker-${n} should have stopIfChanged = false")
    ["imgtest-a" "imgtest-b"]
    ++ lib.optional (lib.hasInfix "neo-image-load" ((unit "imgtest-c").preStart or "")) "imgtest-c (registry image) got the loader"
    ++ lib.optional (ctr.imgtest-c.pull == "never") "imgtest-c (registry image) got pull = never"
    ++ lib.optional (!(unit "imgtest-c").stopIfChanged) "imgtest-c (registry image) lost stopIfChanged"
    ++ lib.optional (!(lib.hasInfix "neo-image-preload" (c.system.preSwitchChecks.neo-images or ""))) "no neo-images pre-switch check"
    ++ lib.optional (!(lib.any (lib.hasInfix "oldloader") c.warnings)) "no warning for the undeclared Nix-built image of oldloader"
    ++ lib.optional (lib.any (lib.hasInfix "imgtest") c.warnings) "a declared image warns"
    ++ lib.optional badImage.success "a dockerTools image was accepted"
    ++ lib.optional (c.neo.core.images.idle.ref != "idle:${builtins.unsafeDiscardStringContext idleImage.imageTag}") "an unused image has no ref";
  # The preload list, read at build time (the pre-switch check's script).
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
        "info"*) exit 0 ;;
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
      chmod +x bin/*
      patchShebangs bin >/dev/null
      export PATH=$PWD/bin:$PATH
      copy=$PWD/bin/copy

      fail() { echo "FAIL $*" >&2; exit 1; }
      loads() { grep -cxF "$1" "$D/loads" || true; }

      # Two containers of one image start together: one load.
      neo-image-load start app t1 "$copy" & neo-image-load start app t1 "$copy" & wait
      [ "$(loads app:t1)" = 1 ] || fail "shared image loaded $(loads app:t1) times"
      echo "ok   shared image loaded once"

      neo-image-load start app t1 "$copy" | grep -q "already loaded" || fail "present image not skipped"
      [ "$(loads app:t1)" = 1 ] || fail "present image loaded again"
      echo "ok   present image skipped"

      # Cleanup: t1 unused → removed; t2 in use → kept; t3 preloaded → kept.
      printf 'app:t2\napp:t3\nother:x\n' >> "$D/images"
      echo app:t2 > "$D/containers"
      neo-image-load preload app t3 "$copy" >/dev/null
      grep -qxF app:t1 "$D/images" || fail "preload cleaned up"
      neo-image-load start app t4 "$copy" >/dev/null
      grep -qxF app:t1 "$D/images" && fail "unused old tag app:t1 kept"
      grep -qxF app:t2 "$D/images" || fail "tag in use app:t2 removed"
      grep -qxF app:t3 "$D/images" || fail "preloaded tag app:t3 removed"
      grep -qxF other:x "$D/images" || fail "another image's tag removed"
      echo "ok   cleanup keeps tags in use and the preloaded tag"

      # The preloaded tag's own start clears .next; then the next start cleans it.
      neo-image-load start app t3 "$copy" >/dev/null
      [ -e state/app.next ] && fail ".next kept after its own tag started"
      neo-image-load start app t5 "$copy" >/dev/null
      grep -qxF app:t3 "$D/images" && fail "app:t3 kept after .next was cleared"
      # A stale .next (no preload for an hour) protects nothing.
      neo-image-load preload app t5 "$copy" >/dev/null
      touch -d '2 hours ago' state/app.next
      neo-image-load start app t6 "$copy" >/dev/null
      grep -qxF app:t5 "$D/images" && fail "stale .next kept app:t5"
      echo "ok   .next cleared by its start, ignored after an hour"

      # Pre-switch: boot does nothing; switch loads, a failure does not fail it.
      export NEO_IMAGE_JOBS=2 NEO_IMAGE_TIMEOUT=1m NEO_IMAGE_LIST=$PWD/list
      printf 'p1 a %s\np2 a %s\np3 a %s\n' "$copy" "$PWD/bin/copy-fails" "$copy" > list
      bash -euo pipefail ${../modules/core/image-preload.sh} /sys boot
      [ "$(loads p1:a)" = 0 ] || fail "boot preloaded"
      log=$(bash -euo pipefail ${../modules/core/image-preload.sh} /sys switch) || fail "preload failed the switch"
      [ "$(loads p1:a)" = 1 ] && [ "$(loads p3:a)" = 1 ] || fail "switch did not preload p1 and p3"
      grep -q "could not preload p2:a" <<<"$log" || fail "no warning for p2: $log"
      [ "$(cat state/p1.next)" = a ] || fail "preload did not record p1.next"
      echo "ok   preload loads, warns, never fails, skips boot"

      # The system's preload list has the image two containers run, once, and
      # not the image no container runs.
      list=$(grep -o '/nix/store/[^"]*neo-image-preload.list' ${preloadCmd} | head -1)
      [ "$(grep -c '^imgtest ' "$list")" = 1 ] || fail "preload list should have imgtest once: $(cat "$list")"
      grep -q '^idle ' "$list" && fail "preload list has the unused image idle"
      echo "ok   preload list: used images once, unused ones not"

      echo ok > $out
    '';
  };
}
