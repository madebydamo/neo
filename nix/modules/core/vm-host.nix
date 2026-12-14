{...}: {
  flake.modules.nixos.core-vm-host = {
    config,
    lib,
    ...
  }: let
    ui = lib.neo.ui;
    cfg = config.neo.core.vmHost;
    group = ui.mkGroup {
      id = "vm-host";
      label = "Restore VMs";
      description = "Run copies of your other servers here when one of them breaks";
      icon = ui.icons.cpu;
      rank = 80;
    };
  in {
    options.neo.core.vmHost = {
      enabled = lib.neo.mkEnableOption "copies of your other servers can run here as virtual machines, started from their backups when one breaks" {
        rank = 0;
        ui = ui.mkUi {
          inherit group;
          label = "Run restore VMs";
        };
      };

      stateDir = lib.neo.mkOption {
        type = lib.types.str;
        default = "/var/lib/neo-vm";
        description = "Folder for the disks of these virtual machines. They are encrypted and can grow as large as the copied server's data.";
        rank = 10;
        ui = ui.mkUi {
          inherit group;
          label = "VM folder";
          visibleWhen = "enabled";
        };
      };
    };

    config = lib.mkIf cfg.enabled {
      users.users.homeserver = {
        extraGroups = ["kvm"];
        linger = true;
      };
      systemd.tmpfiles.rules = ["d ${cfg.stateDir} 0700 homeserver homeserver -"];
      environment.etc."neo/vm-host.json".text = builtins.toJSON {inherit (cfg) stateDir;};
      assertions = [
        {
          assertion = !(lib.hasPrefix "${config.neo.core.volumes.root}/" "${cfg.stateDir}/");
          message = "neo.core.vmHost.stateDir must be outside core.volumes.root, so the backup of this server does not copy the VM disks.";
        }
      ];
    };
  };
}
