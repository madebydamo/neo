# Docmost reverse proxy for SWAG.
# UI protected by tinyauth; /api/health bypasses via publicPaths.
# proxy.conf already sets Upgrade/Connection for WebSockets — do not re-set them.
#
# With sso + tinyauth, /login goes to the docmost-sso bridge (after tinyauth),
# which answers with Docmost's authToken cookie and a redirect. Docmost's own
# password, setup and invite flows are closed: accounts and passwords belong
# to the bridge. Auth stays in the access phase: like rustical, try_files
# (content phase) jumps to the named location after tinyauth succeeded.
#
# With mcp, /mcp, the OAuth metadata, register and token endpoints go to
# docmost-mcp without tinyauth (MCP clients cannot follow a login page; /mcp
# checks its own bearer tokens). Only /mcp/oauth/authorize, which the user
# opens in a browser, is behind tinyauth, like /login.
{...}: {
  flake.modules.nixos.docmost-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.docmost;
    inherit (cfg) ssoActive mcpActive;
    # Must match default.nix.
    swagKey = lib.neo.secrets.sha256 "${cfg.appSecret}:docmost-sso-swag";
    # The key header is derived from appSecret: a rendered snippet (secrets).
    keyHeader = lib.neo.secrets.swagSnippet config "docmost-sso-key" ''
      proxy_set_header X-Neo-SSO-Key "${swagKey}";
    '';
    auth = lib.neo.authBlock config cfg;
    authLoc = lib.neo.authLocations config cfg;
    proxyCore = lib.neo.swagUpstream {
      app = "docmost";
      port = cfg.port;
    };
    mcpCore = extra:
      lib.neo.swagUpstream {
        app = "docmost-mcp";
        port = cfg.mcpPort;
        inherit extra;
      };
    # The signed-in user for the bridges, behind tinyauth.
    remoteUser = ''
      ${keyHeader.include}
      proxy_set_header Remote-User $user;
      proxy_set_header Remote-Email $email;
      proxy_set_header Remote-Name $name;
      proxy_set_header Remote-Groups $groups;
    '';
    mcpConf = ''
      location = /mcp {
        ${mcpCore ""}
        # Answers are single JSON bodies, but do not hold back streamed ones.
        proxy_buffering off;
      }

      location ~ ^/(\.well-known/oauth-(protected-resource(/mcp)?|authorization-server)|mcp/oauth/(register|token))$ {
        ${mcpCore ""}
      }

      location = /mcp/oauth/authorize {
        ${auth}
        try_files /__docmost_mcp_no_such_file @docmost_mcp_authorize;
      }

      location @docmost_mcp_authorize {
        internal;
        # proxy.conf rewrites http:// redirects to https://, which breaks
        # loopback OAuth callbacks (http://localhost:<port>/callback). The first
        # matching mapping wins, so keep those as they are; "off" cannot be
        # combined with proxy.conf's mapping (nginx emerg: duplicate).
        proxy_redirect ~^(http://(localhost|127\.0\.0\.1|\[::1\])([:/?].*)?)$ $1;
        ${mcpCore remoteUser}
      }
    '';
    ssoConf = lib.neo.mkSwagServer {
      inherit cfg;
      # Wiki attachments / page assets can be large.
      maxBodySize = "100M";
      # Streamproxy/rathole terminates on SWAG :8443 (PROXY protocol).
      extra = ''
        absolute_redirect off;
        port_in_redirect off;
      '';
      body = ''
          location = /login {
            ${auth}
            try_files /__docmost_sso_no_such_file @docmost_sso;
          }

          location @docmost_sso {
            internal;
            ${lib.neo.swagUpstream {
          app = "docmost-sso";
          port = cfg.ssoPort;
          extra = remoteUser;
        }}
          }

          # Password sign-in, setup and invite acceptance: only the bridge
          # (straight to docmost:3000 on the internal network) may use these.
          location ~ ^/api/(auth/(login|setup|change-password|forgot-password|password-reset)|workspace/invites/accept)$ {
            return 403;
          }

          # Their pages: back to tinyauth sign-in.
          location ~ ^/(setup|signup|forgot-password|password-reset|invites)(/|$) {
            return 302 /login;
          }

          ${lib.optionalString mcpActive mcpConf}
          location / {
        ${proxyCore} ${auth}
          }

          ${authLoc}
      '';
    };
  in {
    config.neo.core.secrets.templates = lib.mkIf (cfg.enabled && ssoActive) keyHeader.templates;

    config.neo.services.docmost.proxyConf = lib.mkDefault (
      if ssoActive
      then ssoConf
      else
        lib.neo.mkSubdomainProxyConf {
          inherit config cfg;
          upstream = "docmost";
          port = cfg.port;
          # Wiki attachments / page assets can be large.
          maxBodySize = "100M";
        }
    );
  };
}
