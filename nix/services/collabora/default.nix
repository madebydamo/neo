# Collabora Online service implementation (requires nextcloud).
{...}: {
  flake.modules.nixos.collabora = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfgNextcloud = config.neo.services.nextcloud;
      cfg = config.neo.services.collabora;
      nextcloudUrl = lib.neo.publicHost config cfgNextcloud;
      collaboraUrl = lib.neo.publicHost config cfg;
      # WOPI allowlist hosts: primary Nextcloud FQDN plus every customDomain.
      nextcloudHosts =
        unique
        (filter (h: h != null && h != "")
          ([nextcloudUrl] ++ (cfgNextcloud.customDomains or [])));
      # CODE wants a literal host and a regex-escaped form per aliasgroup entry.
      escapeDots = h: builtins.replaceStrings ["."] ["\\\\."] h;
      aliasEntry = h: "https://${h}:443,https://${escapeDots h}:443";
      aliasgroup1 = concatStringsSep "," (map aliasEntry nextcloudHosts);
      # domain env: regex of allowed storage hosts (escaped dots, | -joined).
      domainRegex = concatStringsSep "|" (map escapeDots nextcloudHosts);
    in {
      config = mkIf cfg.enabled (mkMerge [
        # Nextcloud calls Collabora's WOPI endpoint inside Docker
        # (wopi_url below); only these two containers share the link.
        (lib.neo.docker.mkLink {
          name = "nextcloud-collabora";
          containers = ["nextcloud" "collabora"];
        })
        {
          assertions = [
            {
              assertion = cfgNextcloud.enabled;
              message = "neo.services.collabora: can only be enabled if neo.services.nextcloud is also enabled.";
            }
          ];

          virtualisation.oci-containers.containers.collabora = {
            image = cfg.containers.collabora;
            # CODE 26.04+ entrypoint is coolwsd --use-env-vars, which ignores
            # extra_params. Pass SSL overrides as cmd so they append to the
            # entrypoint (reverse proxy terminates TLS; container speaks plain HTTP).
            cmd = [
              "--o:ssl.enable=false"
              "--o:ssl.termination=true"
            ];
            environment = {
              domain = domainRegex;
              aliasgroup1 = aliasgroup1;
              server_name = collaboraUrl;
              # Skip self-signed cert generation when SSL is disabled at the app layer.
              DONT_GEN_SSL_CERT = "1";
            };
            # Image HEALTHCHECK runs `coolwsd --probe` (TLS) against the listen
            # port. With ssl.enable=false that is plain HTTP: probe still exits 0
            # but floods logs every ~30s with "Looks like SSL/TLS traffic on plain
            # http port". CODE image has no curl for an HTTP probe alternative.
            extraOptions = [
              "--no-healthcheck"
            ];
            capabilities = {
              MKNOD = true;
              SYS_ADMIN = true;
            };
            # Named here: the link to Nextcloud replaces the service network default.
            networks = [(lib.neo.docker.serviceNetwork "collabora")];
          };

          # Non-blocking setup (lib.neo.mkSetupService): retries every 60s until
          # occ succeeds, then stays active (exited). Re-runs when a nextcloud or
          # collabora container restarts.
          systemd.services.collabora-setup = lib.neo.mkSetupService {
            inherit pkgs;
            name = "collabora-setup";
            description = "Nextcloud post-install configuration (collabora)";
            containers = ["nextcloud-db" "nextcloud-redis" "nextcloud" "collabora"];
            attachTo = ["collabora"];
            after = ["nextcloud-setup.service"];
            wants = ["nextcloud-setup.service"];
            script = lib.getExe (pkgs.writeShellApplication {
              name = "collabora-setup";
              runtimeInputs = [pkgs.docker pkgs.gnugrep];
              runtimeEnv = {
                PUBLIC_WOPI_URL = "https://${collaboraUrl}";
                CALLBACK_URL = "https://${nextcloudUrl}";
              };
              text = builtins.readFile ./setup.sh;
            });
          };
        }
      ]);
    };
}
