{...}: {
  devices.vm-installer = {lib, ...}: {
    boot.kernelModules = ["qemu_fw_cfg" "9p" "9pnet_virtio"];
    boot.kernelParams = ["console=ttyS0,115200"];
    services.openssh = {
      enable = true;
      settings = {
        PermitRootLogin = lib.mkForce "prohibit-password";
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
      };
    };
    systemd.services.neo-vm-authorized-keys = {
      description = "Admin SSH key from the VM host";
      wantedBy = ["multi-user.target"];
      before = ["sshd.service"];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        install -d -m 0700 /root/.ssh
        cat /sys/firmware/qemu_fw_cfg/by_name/opt/neo/authorized_keys/raw > /root/.ssh/authorized_keys
        chmod 0600 /root/.ssh/authorized_keys
      '';
    };
    system.installer.channel.enable = false;
    system.stateVersion = lib.trivial.release;
  };
}
