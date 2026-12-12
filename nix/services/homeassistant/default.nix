# Bridge networking on app-homeassistant, not host networking: the app stays
# isolated from other services, at the cost of local discovery (mDNS, SSDP) and
# USB radios. Devices added by address work.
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
    in {
      config = mkIf cfg.enabled {
        neo.core.containerDirs.homeassistant = [appdata];

        systemd.services.docker-homeassistant.preStart = mkAfter (getExe configure);

        virtualisation.oci-containers.containers.homeassistant = {
          image = cfg.containers.homeassistant;
          environment = lib.neo.linuxserverEnv config;
          volumes = [
            "${appdata}:/config"
          ];
          extraOptions = lib.neo.dockerHealthOptions {
            # /manifest.json needs no login.
            cmd = "curl -fsS -o /dev/null http://127.0.0.1:${toString cfg.port}/manifest.json";
            interval = "30s";
            timeout = "5s";
            retries = 5;
            startPeriod = "120s";
          };
        };
      };
    };
}
