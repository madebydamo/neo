{...}: {
  flake.modules.nixos.ntp = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.ntp;
    in {
      config = mkIf cfg.enabled {
        services.chrony = {
          enable = true;
          servers = cfg.servers;
          serverOption = "iburst";
          initstepslew = {
            enabled = true;
            threshold = 1000;
          };
          # rtcsync: the kernel reports the clock as synchronised (node_timex_sync_status, the ISO "Clocks in sync" panel).
          enableRTCTrimming = false;
          extraConfig = ''
            allow
            rtcsync
          '';
        };

        networking.firewall.allowedUDPPorts = [123];
        neo.exposure.ports.ntp = {
          port = 123;
          protocol = "udp";
          label = "Time for devices on your network";
          service = "ntp";
          login = "None: answers every device that asks";
          open = true;
        };
      };
    };
}
