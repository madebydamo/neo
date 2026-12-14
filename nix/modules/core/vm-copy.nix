{...}: {
  flake.modules.nixos.core-vm-copy = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.core.vmCopy;
    refusePush = pkgs.writeShellApplication {
      name = "git-remote-neo-vm-copy";
      text = ''
        echo "This config is a VM copy of ''${2:-${config.neo.core.hostname}}; push from the real machine" >&2
        exit 1
      '';
    };
  in {
    config = lib.mkIf cfg.enabled {
      services.qemuGuest.enable = true;
      boot.kernelParams = ["console=tty0" "console=ttyS0,115200"];
      environment.systemPackages = [refusePush];
    };
  };
}
