# VM-specific hardware and virtualisation configuration.
# Stored under devices (not flake.modules.nixos) so it is NOT auto-included.
# Only configurations that explicitly import this module (e.g. QEMU via
# configurations.nixos.homeserver or nixosModules.vm) get these settings.
{
  config,
  self,
  ...
}: {
  devices.vm = {
    config,
    lib,
    pkgs,
    ...
  }: let
    # Same virtual size as the ext4 dev disk. The ZFS pool is created at this
    # size the first time the disko base image is formatted; a later change
    # does not resize an existing nixos-disko overlay.
    diskSizeMB = 1024000;
    # Directory of a local plugin flake (git+file:, path:, or an absolute path).
    # Must match the tag scheme in the justfile, which passes the virtfs devices.
    localDir = url: let
      base =
        if lib.hasPrefix "git+file://" url
        then lib.removePrefix "git+file://" url
        else if lib.hasPrefix "git+file:" url
        then lib.removePrefix "git+file:" url
        else if lib.hasPrefix "path:" url
        then lib.removePrefix "path:" url
        else if lib.hasPrefix "/" url
        then url
        else "";
      # Neither the flake output (#…) nor the query (?ref=…) is part of the directory.
      dir = lib.head (builtins.split "[?#]" base);
    in
      if dir == ""
      then null
      else dir;
    pluginDirs = lib.unique (lib.sort builtins.lessThan (
      lib.filter (d: d != null) (map (p: localDir p.url) (lib.attrValues (config.neo.core.plugins or {})))
    ));
    # A checkout inside another share is already visible there.
    shareRoots =
      lib.filter (
        dir:
          lib.all (
            other: other == dir || !lib.hasPrefix "${other}/" dir
          )
          pluginDirs
      )
      pluginDirs;
    shareTag = dir: "h" + builtins.substring 0 8 (builtins.hashString "sha256" dir);
    # Guest nix builds land on the tmpfs half of the 9p store overlay and
    # vanish on reboot, while /nix/var/nix/db stays on the persistent disk.
    # Nix then tries to open those registered paths and refuses to rebuild them.
    repairMissingStorePaths = pkgs.writeShellScript "repair-missing-store-paths" ''
      set -eu
      ${pkgs.systemd}/bin/systemctl stop nix-daemon.socket nix-daemon.service || true
      ${pkgs.python3}/bin/python3 ${./repair-missing-store-paths.py}
      ${pkgs.systemd}/bin/systemctl start nix-daemon.socket nix-daemon.service
    '';
  in {
    # Development SSH key for `just ssh` / tools/development_ed25519.
    # Merged with any keys from settings.toml (listOf concatenates definitions).
    # Not a default on neo.core.ssh.authorizedKeys so real deployments stay clean.
    neo.core.ssh.authorizedKeys = [
      (lib.fileContents (self + "/tools/development_ed25519.pub"))
    ];

    # `just ssh` is root@ with that key. Real installs do not import this module
    # and keep PermitRootLogin = no. prohibit-password is public-key only.
    services.openssh.settings.PermitRootLogin = lib.mkForce "prohibit-password";

    fileSystems."/".device = lib.mkDefault "/dev/vda1";
    fileSystems."/".fsType = lib.mkDefault "ext4";
    # Host checkouts for git+file plugins. wantedBy (not required) so a VM
    # started without the virtfs still reaches multi-user. cache=none so nix
    # sees new commits. The justfile passes the matching virtfs devices.
    systemd.mounts =
      map (dir: {
        what = shareTag dir;
        where = dir;
        type = "9p";
        options = "trans=virtio,version=9p2000.L,msize=104857600,cache=none";
        wantedBy = ["local-fs.target"];
        before = ["neo-bootstrap.service"];
        mountConfig.DirectoryMode = "0755";
      })
      shareRoots;

    # Before neo-bootstrap evaluates git+file plugins and before it rebuilds
    # write-flake into the tmpfs store.
    systemd.services.nix-store-repair-missing = {
      description = "Drop Nix DB entries whose store files did not survive reboot";
      wantedBy = ["multi-user.target"];
      before = ["neo-bootstrap.service" "multi-user.target"];
      after = ["local-fs.target"];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = repairMissingStorePaths;
      };
    };
    systemd.services.neo-bootstrap = {
      wants = ["nix-store-repair-missing.service"];
      after = ["nix-store-repair-missing.service"];
    };
    virtualisation.diskSize = diskSizeMB;

    # Disko's vmWithDisko runner (lib/interactive-vm.nix) is a test helper:
    # it formats a qcow2 overlay under mktemp and deletes it when QEMU exits,
    # so /, docker, and /var/neo are empty on every boot. The guest system
    # still comes from the host Nix store (direct kernel boot + 9p), same as
    # run-nixos-vm, so keeping that overlay is what makes `just launch` persist.
    # The ext4 image stays nixos.qcow2. This chain is nixos-disko/.
    # disko.testMode is set only inside the variant; the guard stops the
    # variant from extending itself.
    virtualisation.vmVariantWithDisko = lib.mkIf (config.neo.disko.enabled && !config.disko.testMode) ({
      config,
      lib,
      pkgs,
      ...
    }: {
      disko.devices.disk.main.imageSize = "${toString diskSizeMB}M";
      # The image builder formats the pool inside its own QEMU. 1G OOMs on a 1TB vdev.
      disko.memSize = 2048;
      system.build.vmWithDisko = lib.mkForce (
        pkgs.writeShellApplication {
          name = "disko-vm";
          runtimeInputs = [pkgs.coreutils pkgs.qemu];
          runtimeEnv = {
            NEO_DISKO_IMAGES = config.system.build.diskoImages;
            NEO_VM_BIN = config.system.build.vm + "/bin";
          };
          text = builtins.readFile ./disko-vm.sh;
        }
      );
    });
  };
  flake.nixosModules.vm = config.devices.vm;
}
