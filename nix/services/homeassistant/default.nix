# Bridge networking on app-homeassistant, not host networking: the app stays
# isolated from other services, at the cost of local discovery (mDNS, SSDP).
# Devices added by address and USB radios passed with `devices` work.
{...}: {
  flake.modules.nixos.homeassistant = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.homeassistant;
      appdata = cfg.appdata;
      # Only SWAG shares the app's network, and every Docker network is a /24 of
      # this pool, so trusting the pool trusts SWAG whichever /24 it gets.
      configure = pkgs.writeShellApplication {
        name = "homeassistant-config";
        runtimeInputs = [pkgs.coreutils pkgs.gnugrep];
        runtimeEnv = {
          NEO_CONFIG_DIR = appdata;
          NEO_UID = toString config.neo.core.uid;
          NEO_GID = toString config.neo.core.gid;
          NEO_TRUSTED_PROXY = lib.neo.docker.addressPool;
        };
        text = builtins.readFile ./config.sh;
      };
      checkDevices = pkgs.writeShellApplication {
        name = "homeassistant-devices";
        runtimeEnv.NEO_DEVICES = concatStringsSep "\n" cfg.devices;
        text = builtins.readFile ./devices.sh;
      };
    in {
      config = mkIf cfg.enabled {
        neo.core.containerDirs.homeassistant = [appdata];

        systemd.services.docker-homeassistant.preStart = mkAfter ''
          ${getExe configure}
          ${optionalString (cfg.devices != []) (getExe checkDevices)}
        '';

        virtualisation.oci-containers.containers.homeassistant = {
          image = cfg.containers.homeassistant;
          environment =
            lib.neo.linuxserverEnv config
            // optionalAttrs (cfg.devices != []) {
              ATTACHED_DEVICES_PERMS = "${concatStringsSep " " cfg.devices} -type c";
            };
          volumes = [
            "${appdata}:/config"
          ];
          extraOptions =
            lib.neo.dockerHealthOptions {
              # /manifest.json needs no login.
              cmd = "curl -fsS -o /dev/null http://127.0.0.1:${toString cfg.port}/manifest.json";
              interval = "30s";
              timeout = "5s";
              retries = 5;
              startPeriod = "120s";
            }
            ++ map (d: "--device=${d}:${d}") cfg.devices;
        };
      };
    };
}
