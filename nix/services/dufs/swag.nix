# When password is set, DAV methods, Authorization-bearing requests and known
# WebDAV client user agents skip tinyauth (native WebDAV clients use HTTP
# Basic, not cookies, and send a GET without credentials until a 401). Browser
# GETs stay behind tinyauth; SWAG injects dufs Basic credentials after tinyauth so the
# browser UI does not show a second login.
#
# Auth must stay in the access phase: `return`/`if` in the same location as
# tinyauth-location.conf runs in rewrite and skips auth_request. Exception:
# DAV methods / Authorization / WebDAV user agents return 418 in rewrite on purpose so they never
# hit tinyauth or the SSO 302.
#
# proxy.conf already sets Upgrade/Connection and proxy timeouts — do not re-set them.
{...}: {
  flake.modules.nixos.dufs-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.dufs;
    webdavAuth = lib.neo.isSet cfg.password;
    auth = lib.neo.authBlock config cfg;
    authLoc = lib.neo.authLocations config cfg;
    proxyCore = lib.neo.swagUpstream {
      app = "dufs";
      port = cfg.port;
      extra = ''
        proxy_set_header X-Forwarded-Port 443;
        proxy_request_buffering off;
      '';
    };
    # The UI Basic header carries the password: a rendered snippet (secrets).
    authSnippet = lib.neo.secrets.swagSnippet config "dufs-auth" ''
      proxy_set_header Authorization "Basic ${lib.neo.secrets.base64 "${cfg.username}:${cfg.password}"}";
    '';
    injectAuth = lib.optionalString webdavAuth authSnippet.include;
    davSkipAuth = lib.optionalString webdavAuth ''
      error_page 418 = @dufs_dav;
      if ($request_method ~ ^(OPTIONS|PROPFIND|PROPPATCH|MKCOL|COPY|MOVE|LOCK|UNLOCK)$) {
        return 418;
      }
      if ($http_authorization != "") {
        return 418;
      }
      if ($http_user_agent ~* "(KIO/|davfs2|rclone|WebDAVFS|Microsoft-WebDAV|gvfs|Cyberduck|WinSCP)") {
        return 418;
      }
    '';
    davNamed = lib.optionalString webdavAuth ''
      location @dufs_dav {
        internal;
      ${proxyCore}
      }
    '';
  in {
    config.neo.core.secrets.templates = lib.mkIf (cfg.enabled && webdavAuth) authSnippet.templates;

    config.neo.services.dufs.proxyConf = lib.mkDefault (lib.neo.mkSwagServer {
      inherit cfg;
      body = ''
        location = /__dufs__/health {
          ${proxyCore}
        }

        location / {
          ${davSkipAuth}
          ${proxyCore}
          ${injectAuth}
          ${auth}
        }

        ${davNamed}

        ${authLoc}
      '';
    });
  };
}
