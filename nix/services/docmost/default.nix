# Docmost service implementation (app + Postgres + Redis).
# UI behind tinyauth via SWAG; /api/health on publicPaths for probes.
# WebSockets for the real-time editor are covered by SWAG proxy.conf (do not re-set Upgrade/Connection).
# With sso + tinyauth, docmost-sso (sso.py) signs tinyauth users in: SWAG sends
# /login there; docmost-sso-setup creates the workspace / service account and
# sets every account's password to HMAC(ssoKey, email) so the bridge can log in.
# With mcp as well, docmost-mcp (mcp.py, imports sso.py) serves /mcp; its OAuth
# authorize step is behind tinyauth and tools log in to Docmost as that user.
# docmost-space-admins (timer) makes workspace admins admins of every space.
{...}: {
  flake.modules.nixos.docmost = {
    config,
    lib,
    pkgs,
    ...
  }:
    with lib; let
      cfg = config.neo.services.docmost;
      appdata = cfg.appdata;
      domain = config.neo.services.swag.domain;
      dbPassword = cfg.dbPassword;
      tinyauthCfg = config.neo.services.tinyauth;
      ssoActive = cfg.sso && cfg.auth.enabled && tinyauthCfg.enabled;
      mcpActive = ssoActive && cfg.mcp;
      # Derived from appSecret: no extra secret to manage. Must match swag.nix.
      # Hashed at activation when appSecret is encrypted (lib.neo.secrets.sha256).
      ssoKey = lib.neo.secrets.sha256 "${cfg.appSecret}:docmost-sso";
      swagKey = lib.neo.secrets.sha256 "${cfg.appSecret}:docmost-sso-swag";
      # Signs MCP OAuth clients, codes and tokens; a new appSecret revokes them all.
      mcpKey = lib.neo.secrets.sha256 "${cfg.appSecret}:docmost-mcp";
      ssoKeyFile = config.neo.core.secrets.templates."docmost-sso-key".path;
      # Never a real mailbox, so no tinyauth user can map onto it.
      serviceEmail = "docmost-sso@neo.invalid";
      ssoPort = 8080;
      mcpPort = 8081; # Must match swag.nix.
      # A file here means Neo's SQL failed; sso.py then refuses every sign-in.
      # Holds no error text: psql errors can quote the SSO key.
      sqlStatusDir = "/run/neo/docmost";
      sqlStatusMount = "/run/docmost-sql-status";
      runSql = lib.getExe (pkgs.writeShellApplication {
        name = "docmost-run-sql";
        runtimeInputs = [pkgs.docker pkgs.coreutils];
        runtimeEnv = {
          SERVICE_EMAIL = serviceEmail;
          STATUS_DIR = sqlStatusDir;
        };
        text = builtins.readFile ./run-sql.sh;
      });
    in {
      config = mkIf cfg.enabled (mkMerge [
        {
          # Uptime check: a path the app answers itself without a login (auth.publicPaths).
          neo.monitoring.apps.docmost.uptimePath = "/api/health";
        }
        (lib.neo.mkPostgresSidecar config {
          name = "docmost-db";
          image = cfg.containers."docmost-db";
          inherit appdata;
          db = "docmost";
          password = dbPassword;
          # The Postgres 18 official image expects the volume here, not at .../data.
          dataPath = "/var/lib/postgresql";
        })
        (lib.neo.mkRedisSidecar config {
          name = "docmost-redis";
          image = cfg.containers."docmost-redis";
          inherit appdata;
          cmd = ["redis-server" "--appendonly" "yes" "--maxmemory-policy" "noeviction"];
        })
        {
          assertions =
            lib.neo.requireSecrets "docmost" cfg [
              {
                name = "appSecret";
                minLength = 32;
              }
              "dbPassword"
            ]
            ++ map (group: {
              assertion = stringLength (lib.trim group) >= 2 && stringLength group <= 100 && !(hasInfix "," group);
              message = "neo.services.docmost.syncGroups: '${group}' must be 2 to 100 characters without a comma (Docmost's group name rules; the sign-in header separates groups by comma).";
            })
            cfg.syncGroups;

          neo.core.containerDirs.docmost = [
            "${appdata}/storage"
          ];

          virtualisation.oci-containers.containers = {
            docmost = {
              image = cfg.containers.docmost;
              environment =
                {
                  APP_URL = lib.neo.publicUrl config cfg;
                  REDIS_URL = "redis://docmost-redis:6379";
                }
                # With SSO, a short session sends people through the bridge (and its
                # role / group sync) every few days; tinyauth signs them back in
                # without a prompt. Docmost's default is 90 days.
                // lib.optionalAttrs ssoActive {
                  JWT_TOKEN_EXPIRES_IN = "5d";
                };
              volumes = [
                "${appdata}/storage:/app/data/storage"
              ];
            };

            docmost-sso = mkIf ssoActive {
              image = cfg.containers."docmost-sso";
              cmd = ["python3" "/app/sso.py"];
              environment = {
                PORT = toString ssoPort;
                DOCMOST_URL = "http://docmost:${toString cfg.port}";
                SERVICE_EMAIL = serviceEmail;
                MAIL_DOMAIN = domain;
                LOGOUT_URL = "${lib.neo.publicUrl config tinyauthCfg}/logout";
                ADMINS = concatStringsSep "," cfg.admins;
                ADMIN_GROUPS = concatStringsSep "," cfg.adminGroups;
                SYNC_GROUPS = concatStringsSep "," cfg.syncGroups;
                SQL_STATUS_DIR = sqlStatusMount;
              };
              volumes = [
                "${./sso.py}:/app/sso.py:ro"
                "${sqlStatusDir}:${sqlStatusMount}:ro"
              ];
            };

            docmost-mcp = mkIf mcpActive {
              image = cfg.containers."docmost-mcp";
              cmd = ["python3" "/app/mcp.py"];
              environment = {
                PORT = toString mcpPort;
                PUBLIC_URL = lib.neo.publicUrl config cfg;
                # sso.py (sign-in, Docmost login) reads these (keys: containerEnv).
                DOCMOST_URL = "http://docmost:${toString cfg.port}";
                SERVICE_EMAIL = serviceEmail;
                MAIL_DOMAIN = domain;
                ADMINS = concatStringsSep "," cfg.admins;
                ADMIN_GROUPS = concatStringsSep "," cfg.adminGroups;
                SYNC_GROUPS = concatStringsSep "," cfg.syncGroups;
                SQL_STATUS_DIR = sqlStatusMount;
              };
              volumes = [
                "${./sso.py}:/app/sso.py:ro"
                "${./mcp.py}:/app/mcp.py:ro"
                "${sqlStatusDir}:${sqlStatusMount}:ro"
              ];
            };
          };

          # Secrets reach the containers through rendered env files.
          neo.core.secrets.containerEnv =
            {
              docmost = {
                APP_SECRET = cfg.appSecret;
                DATABASE_URL = "postgresql://docmost:${dbPassword}@docmost-db:5432/docmost";
              };
            }
            // lib.optionalAttrs ssoActive {
              docmost-sso = {
                SSO_KEY = ssoKey;
                SWAG_KEY = swagKey;
              };
            }
            // lib.optionalAttrs mcpActive {
              docmost-mcp = {
                MCP_KEY = mcpKey;
                SSO_KEY = ssoKey;
                SWAG_KEY = swagKey;
              };
            };

          systemd.tmpfiles.rules = mkIf ssoActive ["d ${sqlStatusDir} 0755 root root -"];

          # The SQL setup below reads the SSO key at runtime.
          neo.core.secrets.templates = mkIf ssoActive {
            "docmost-sso-key" = {
              content = ssoKey;
              restartUnits = ["docmost-sso-setup.service"];
            };
          };

          # Fresh Docmost: create the workspace with the service account as owner.
          # Existing workspace: add the service account as admin in SQL. Then set
          # every account's password to HMAC(ssoKey, email) (pgcrypto, bcrypt like
          # Docmost); accounts made before SSO switch over here. Runs again on
          # every container restart, so a new appSecret re-keys all accounts.
          systemd.services.docmost-sso-setup = mkIf ssoActive (lib.neo.mkSetupService {
            inherit pkgs;
            name = "docmost-sso-setup";
            description = "Prepare Docmost accounts for tinyauth sign-in";
            containers = ["docmost" "docmost-db" "docmost-sso"];
            path = [pkgs.docker];
            retryInterval = 10;
            script = ''
              docker exec docmost-sso python3 /app/sso.py setup
              ${runSql} sso-setup ${./sso-setup.sql} -v "key=$(cat ${ssoKeyFile})"
              # After the SQL: on an existing workspace it makes the service account.
              # Created up front so a space can be shared before anyone signed in.
              docker exec docmost-sso python3 /app/sso.py groups
            '';
          });

          # The service account creates the workspace, so it alone would administer
          # General, and Docmost's space checks ignore the workspace role. A timer
          # rather than the sign-in bridge: sessions last 5 days, and the bridge has
          # no database access and cannot see spaces its account is not in. Grants
          # carry added_by_id = service account, so only those are revoked; a space
          # role given by hand stays.
          systemd.services.docmost-space-admins = mkIf ssoActive {
            description = "Make Docmost workspace admins admins of every space";
            path = [pkgs.docker];
            serviceConfig.Type = "oneshot";
            script = ''
              # Skip only while the database is down or Docmost never migrated it.
              # Anything else is a real failure, such as an upstream schema change.
              docker exec docmost-db pg_isready -q -U docmost -d docmost || exit 0
              migrated=$(docker exec docmost-db psql -U docmost -d docmost -tAc "SELECT to_regclass('kysely_migration') IS NOT NULL")
              [ "$migrated" = t ] || exit 0
              ${runSql} space-admins ${pkgs.replaceVars ./space-admins.sql {inherit serviceEmail;}}
            '';
          };

          systemd.timers.docmost-space-admins = mkIf ssoActive {
            wantedBy = ["timers.target"];
            timerConfig = {
              OnCalendar = "minutely";
              AccuracySec = "10s";
            };
          };
        }
      ]);
    };
}
