{...}: {
  flake.modules.nixos.zfs-memory = {
    config,
    lib,
    ...
  }: let
    arcSysFree = 1073741824;
  in {
    config = lib.mkIf config.boot.zfs.enabled {
      boot.kernel.sysctl = {
        "vm.watermark_scale_factor" = lib.mkDefault 150;
        "vm.vfs_cache_pressure" = lib.mkDefault 200;
      };

      systemd.services.neo-zfs-arc-sys-free = {
        description = "Keep free memory beside the ZFS cache";
        wantedBy = ["multi-user.target"];
        after = ["systemd-modules-load.service" "zfs-import.target"];
        unitConfig.ConditionPathExists = "/sys/module/zfs/parameters/zfs_arc_sys_free";
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
        };
        script = "echo ${toString arcSysFree} > /sys/module/zfs/parameters/zfs_arc_sys_free";
      };
    };
  };
}
