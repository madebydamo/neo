{
  config,
  inputs,
  ...
}: let
  installerModule = config.devices.vm-installer;
in {
  perSystem = {
    pkgs,
    system,
    ...
  }: let
    installer = inputs.nixpkgs.lib.nixosSystem {
      inherit system;
      modules = [
        "${inputs.nixpkgs}/nixos/modules/installer/netboot/netboot-minimal.nix"
        installerModule
      ];
    };
    build = installer.config.system.build;
    kernelFile = installer.config.system.boot.loader.kernelFile;
    cmdline = pkgs.writeText "neo-vm-installer-cmdline" "init=${build.toplevel}/init ${toString installer.config.boot.kernelParams}";
  in {
    packages.neo-vm-runtime = pkgs.runCommand "neo-vm-runtime" {meta.platforms = ["x86_64-linux"];} ''
      mkdir -p $out/bin $out/share/ovmf $out/installer
      ln -s ${pkgs.qemu_kvm}/bin/qemu-system-x86_64 ${pkgs.qemu_kvm}/bin/qemu-img $out/bin/
      ln -s ${pkgs.socat}/bin/socat $out/bin/
      ln -s ${pkgs.OVMF.fd}/FV/OVMF_CODE.fd ${pkgs.OVMF.fd}/FV/OVMF_VARS.fd $out/share/ovmf/
      ln -s ${build.kernel}/${kernelFile} $out/installer/kernel
      ln -s ${build.netbootRamdisk}/initrd $out/installer/initrd
      ln -s ${cmdline} $out/installer/cmdline
    '';
  };
}
