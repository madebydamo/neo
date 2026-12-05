{...}: {
  flake.modules.nixos.mealie = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.mealie;
      appdata = cfg.appdata;
      publicUrl = lib.neo.publicUrl config cfg;
    in {
      config = mkIf cfg.enabled {
        neo.monitoring.apps.mealie.uptimePath = "/api/app/about";
        assertions = [
          {
            assertion = publicUrl != null;
            message = "neo.services.mealie: subdomain and services.swag.domain must be set when enabled.";
          }
        ];

        # entry.sh chowns /app (including this mount) to PUID:PGID on start.
        neo.core.containerDirs.mealie = [appdata];

        virtualisation.oci-containers.containers.mealie = {
          image = cfg.containers.mealie;
          environment =
            lib.neo.linuxserverEnv config
            // {
              BASE_URL = publicUrl;
              ALLOW_SIGNUP = boolToString cfg.allowSignup;
              API_PORT = toString cfg.port;
            };
          volumes = [
            "${appdata}:/app/data"
          ];
          # Upstream recommends a memory cap. CPython otherwise holds onto a large
          # idle allocation on hosts with a lot of RAM.
          extraOptions = [
            "--memory=1000m"
          ];
        };
      };
    };
}
