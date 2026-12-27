{self, ...}: {
  flake.modules.nixos.neo = {
    config,
    pkgs,
    lib,
    ...
  }: let
    cfg = config.neo.services.neo;
    neoPkg = self.packages.${pkgs.stdenv.hostPlatform.system}.neo-server;
    swagDomain = config.neo.services.swag.domain;
    serverCfg = config.neo.neo-cli.server;
    zfsEnabled = config.boot.zfs.enabled;
    binaryEnv = {
      NIX_BINARY_PATH = "${pkgs.nix}/bin/nix";
      SUDO_BINARY_PATH = "/run/wrappers/bin/sudo";
    };
    helperPkgs = [
      pkgs.bash
      pkgs.coreutils
      pkgs.openssl
      pkgs.jq
      pkgs.apacheHttpd # htpasswd
      pkgs.whois # mkpasswd (bcrypt + sha-512)
    ];
    ensureConfigRepo = ''
      config_repo=${lib.escapeShellArg serverCfg.configPath}
      if [ ! -d "$config_repo" ]; then
        mkdir -p "$config_repo"
      fi
      chown homeserver:homeserver "$config_repo"
      chmod 0755 "$config_repo"
    '';
  in {
    config = lib.mkIf cfg.enabled (lib.mkMerge [
      (lib.neo.mkDockerToLocalhostForward cfg.port)
      {
        system.activationScripts.neo-bootstrap-config = ensureConfigRepo;

        # Blocking, one attempt: neo-web requires it. Not restarted on change: neo activate holds the system lock for the
        # whole switch, so a restart mid-switch fails init and leaves neo-web down.
        systemd.services.neo-bootstrap =
          lib.neo.mkSetupService {
            inherit pkgs;
            name = "neo-bootstrap";
            description = "Bootstrap nixos config git repo";
            blocking = true;
            retryInterval = null;
            wantedBy = ["multi-user.target"];
            before = ["neo-web.service" "multi-user.target"];
            after = ["network-online.target"];
            wants = ["network-online.target"];
            path = [
              neoPkg
              pkgs.git
              pkgs.nix
              pkgs.nixos-rebuild
              pkgs.nixos-install-tools
              pkgs.coreutils
              pkgs.bash
              pkgs.jq
            ];
            environment = binaryEnv;
            serviceConfig = {
              Restart = "no";
              User = "homeserver";
              Group = "homeserver";
              ExecStartPre = [
                "+${pkgs.writeShellScript "neo-bootstrap-ensure-config" ''
                  set -euo pipefail
                  ${ensureConfigRepo}
                ''}"
              ];
            };
            script = ''
              ${neoPkg}/bin/neo --profile server init
            '';
          }
          // {
            stopIfChanged = false;
            restartIfChanged = false;
          };

        systemd.tmpfiles.rules = [
          "d ${cfg.appdata} 0755 homeserver homeserver -"
        ];

        systemd.services.neo-web = {
          description = "Neo Homeserver Web UI (config editor)";
          wantedBy = ["multi-user.target"];
          requires = ["neo-bootstrap.service"];
          after = ["network-online.target" "neo-bootstrap.service"];
          wants = ["network-online.target"];

          serviceConfig = {
            User = "homeserver";
            Group = "homeserver";
            ExecStart = "${neoPkg}/bin/neo web";
            # Version notes and proposals, on the root fs so a Neo data restore does not rewind them.
            StateDirectory = "neo-web";
            # Hands a rescue's admin key to its job (backup-store portal).
            RuntimeDirectory = "neo-web";
            RuntimeDirectoryMode = "0700";
            Restart = "always";
            RestartSec = 5;
          };
          preStart = lib.optionalString (cfg.iframeCookieSupport && swagDomain != null) (lib.neo.mkActivationScriptForFile config {
            filePath = "${config.neo.services.swag.appdata}/nginx/conf.d/neo-iframe-cookies.conf";
            content = ''
              # Auto-generated because the neo web UI is enabled with iframeCookieSupport.
              # This makes session/auth cookies from all your subdomains work when the pages
              # are loaded inside the neo dashboard iframes (different origin, same registrable domain).
              proxy_cookie_domain ~ .${swagDomain};
              proxy_cookie_flags ~ secure samesite=none;
            '';
          });

          environment =
            binaryEnv
            // {
              JOURNALCTL_BINARY_PATH = "${pkgs.systemd}/bin/journalctl";
              DOCKER_BINARY_PATH = "${config.virtualisation.docker.package}/bin/docker";
              ROCKET_ADDRESS = "127.0.0.1";
              ROCKET_PORT = toString cfg.port;
              NEO_APPDATA = cfg.appdata;
              NEO_PUBLIC_URL = lib.defaultTo "" (lib.neo.publicUrl config cfg);
              NEO_HELPER_BASH = "${pkgs.bash}/bin/bash";
              ZFS_BINARY_PATH = lib.optionalString zfsEnabled "${config.boot.zfs.package}/bin/zfs";
              RSYNC_BINARY_PATH = lib.optionalString zfsEnabled "${pkgs.rsync}/bin/rsync";
              # The option extract overrides the locked `neo` input with this source, so Settings match the running generation.
              NEO_FLAKE_PATH = toString self;
              NEO_WEB_EVAL_REPLS =
                if cfg.backgroundEval
                then "2"
                else "1";
              NEO_HELPER_PATH = lib.makeBinPath helperPkgs;
            };

          # sops: encrypt secrets.sops.yaml (public keys only) and read its metadata.
          path = [pkgs.nix pkgs.git] ++ helperPkgs ++ [pkgs.sops config.virtualisation.docker.package];
        };

        security.sudo.extraRules = lib.neo.mkSudoExtraRules {
          users = ["homeserver"];
          commands =
            [
              # activate (web trigger → systemd-run → neo activate)
              {
                package = pkgs.nixos-rebuild;
                name = "nixos-rebuild";
              }
              # unit status / start / stop / restart (web UI + activate cleanup)
              {
                package = pkgs.systemd;
                name = "systemctl";
              }
              # web apply/update: spawn neo-activate@ / neo-update@ oneshots
              {
                package = pkgs.systemd;
                name = "systemd-run";
              }
              # clear appdata (stop → rm -rf → start)
              {
                package = pkgs.coreutils;
                name = "rm";
              }
              # store repair (`sudo -n nix-store --verify --repair`)
              {
                package = pkgs.nix;
                name = "nix-store";
              }
              # generation list/switch: `sudo -n nix-env -p … --switch-generation N`
              {
                package = pkgs.nix;
                name = "nix-env";
              }
              # web UI "Regenerate" on the root-owned machine git key (core/git.nix)
              {
                command = "/run/current-system/sw/bin/neo-git-ssh-key";
              }
              # decrypt secrets.sops.yaml / escrow the host key (core/secrets.nix)
              {
                command = "/run/current-system/sw/bin/neo-secrets-root";
              }
              # after a profile switch
              {
                command = "/nix/var/nix/profiles/system/bin/switch-to-configuration";
              }
              {
                command = "/nix/var/nix/profiles/system-*-link/bin/switch-to-configuration";
              }
            ]
            ++ lib.optionals zfsEnabled [
              # appdata / machine snapshots: snapshot, schedule restore (set/inherit)
              {
                package = config.boot.zfs.package;
                name = "zfs";
              }
              # restore service appdata from <mount>/.zfs/snapshot/<snap>/…
              {
                package = pkgs.rsync;
                name = "rsync";
              }
            ];
        };
      }
    ]);
  };
}
