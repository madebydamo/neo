# Syncthing service implementation.
{...}: {
  flake.modules.nixos.syncthing = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.syncthing;
    in {
      config = mkIf cfg.enabled {
        neo.exposure.ports = let
          sync = protocol: {
            port = 22000;
            inherit protocol;
            label = "File sync between your devices";
            service = "syncthing";
            login = "Only devices you paired in Syncthing";
          };
        in {
          syncthing-tcp = sync "tcp";
          syncthing-udp = sync "udp";
          syncthing-discovery = {
            port = 21027;
            protocol = "udp";
            label = "Finding Syncthing devices at home";
            service = "syncthing";
            login = "None: only announces this device";
            open = true;
          };
        };
        neo.core.containerDirs.syncthing = [
          cfg.appdata
        ];

        virtualisation.oci-containers.containers.syncthing = {
          environment = lib.neo.linuxserverEnv config;
          image = cfg.containers.syncthing;
          volumes = [
            "${cfg.appdata}:/config"
            "${config.neo.core.volumes.data}:/DATA"
          ];
          # GUI (8384) is NOT published on the host — only reachable on the
          # Docker `internal` network via SWAG + tinyauth. Sync/discovery ports stay public.
          ports = [
            "22000:22000"
            "22000:22000/udp"
            "21027:21027/udp"
          ];
        };

        # insecureAdminAccess lets SWAG (which strips Authorization) proxy the GUI
        # while tinyauth is the only user-facing gate on the public subdomain.
        # Setup unit (lib.neo.mkSetupService): retries every 10s until syncthing
        # has written config.xml.
        systemd.services."syncthing-config" = lib.neo.mkSetupService {
          inherit pkgs;
          name = "syncthing-config";
          description = "Allow SWAG to proxy the syncthing GUI (insecureAdminAccess)";
          containers = ["syncthing"];
          retryInterval = 10;
          script = getExe (pkgs.writeShellApplication {
            name = "syncthing-config";
            runtimeInputs = [pkgs.coreutils pkgs.gnugrep pkgs.gnused];
            runtimeEnv = {
              NEO_CONFIG_XML = "${cfg.appdata}/config.xml";
              NEO_OWNER = "${toString config.neo.core.uid}:${toString config.neo.core.gid}";
            };
            text = builtins.readFile ./config.sh;
          });
        };
      };
    };
}
