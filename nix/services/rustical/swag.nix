# Auth stays in the access phase: `return`/`if` next to tinyauth-location.conf runs in rewrite and skips auth_request,
# so jump to named locations with try_files. PROPFIND/OPTIONS/REPORT on / return 418 on purpose (no tinyauth, no SSO 302).
{...}: {
  flake.modules.nixos.rustical-swag = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.rustical;
    tinyauthCfg = config.neo.services.tinyauth or {};
    calinoCfg = config.neo.services.calino or {};
    ssoEnabled =
      cfg.auth.enabled
      && (tinyauthCfg.enabled or false)
      && lib.neo.isSet cfg.ssoPassword;
    corsOrigin =
      if calinoCfg.enabled or false
      then lib.neo.publicUrl config calinoCfg
      else null;
    auth = lib.neo.authBlock config cfg;
    authLoc = lib.neo.authLocations config cfg;
    loginBody = lib.neo.secrets.swagSnippet config "rustical-sso-body" ''
      proxy_set_body "username=$user&password=${cfg.ssoPassword}";
    '';
    proxyCore = lib.neo.swagUpstream {
      app = "rustical";
      port = cfg.port;
      extra = ''
        proxy_set_header X-Forwarded-Port 443;
      '';
    };
    corsHeaders = lib.optionalString (corsOrigin != null) ''
      add_header Access-Control-Allow-Origin "${corsOrigin}" always;
      add_header Access-Control-Allow-Methods "GET, PUT, POST, DELETE, PROPFIND, PROPPATCH, REPORT, OPTIONS, MKCOL, MKCALENDAR, COPY, MOVE" always;
      add_header Access-Control-Allow-Headers "Authorization, Content-Type, Depth, Prefer, If-None-Match, If-Match" always;
      add_header Access-Control-Expose-Headers "ETag, DAV, Allow, Location" always;
      add_header Access-Control-Max-Age 86400 always;
    '';
    corsOptionsPreflight = lib.optionalString (corsOrigin != null) ''
      set $rustical_preflight 0;
      if ($request_method = OPTIONS) {
        set $rustical_preflight "${corsOrigin}";
      }
      if ($http_origin != $rustical_preflight) {
        set $rustical_preflight 0;
      }
      if ($rustical_preflight != 0) {
        ${corsHeaders}
        add_header Content-Length 0 always;
        return 204;
      }
    '';
    davRootSkipAuth = ''
      error_page 418 = @rustical_dav_root;
      if ($request_method ~ ^(PROPFIND|OPTIONS|REPORT)$) {
        return 418;
      }
    '';
    davRootNamed = ''
      location @rustical_dav_root {
        internal;
        return 308 /.well-known/caldav;
      }
    '';
    # Calino/tsdav looks for CARD:addressbook-home-set on the CalDAV principal: rewrite the 404 property into a pointer at CardDAV.
    corsCarddavHomeRewrite = lib.optionalString (corsOrigin != null) ''
      location ~ ^/caldav/principal/(?<calino_principal>[^/]+) {
        ${corsOptionsPreflight}
        ${lib.neo.swagUpstream {
        app = "rustical";
        port = cfg.port;
        extra = ''
          proxy_set_header X-Forwarded-Port 443;
          proxy_set_header Accept-Encoding "";
        '';
      }}
        ${corsHeaders}
        sub_filter_types text/xml application/xml;
        sub_filter_once off;
        sub_filter '<addressbook-home-set xmlns="urn:ietf:params:xml:ns:carddav"/>\n            </prop>\n            <status>HTTP/1.1 404 Not Found</status>' '<addressbook-home-set xmlns="urn:ietf:params:xml:ns:carddav"><href>/carddav/principal/$calino_principal/</href></addressbook-home-set>\n            </prop>\n            <status>HTTP/1.1 200 OK</status>';
      }

    '';
    corsDavLocation = lib.optionalString (corsOrigin != null) ''
        # Calino (browser) → RustiCal DAV. No tinyauth: already publicPaths.
      ${corsCarddavHomeRewrite}
        location ~ ^/(caldav|carddav|\.well-known/caldav|\.well-known/carddav|remote\.php/dav) {
          ${corsOptionsPreflight}
      ${proxyCore}
          ${corsHeaders}
        }

    '';
    standardConf = lib.neo.mkSwagServer {
      inherit cfg;
      body = ''
        ${corsDavLocation}
          location = / {
            ${davRootSkipAuth}
        ${proxyCore} ${auth}
          }

        ${davRootNamed}
          location / {
        ${proxyCore} ${auth}
          }

          ${authLoc}
      '';
    };
    ssoConf = lib.neo.mkSwagServer {
      inherit cfg;
      # Behind streamproxy/rathole (SWAG :8443) nginx would otherwise absolutize redirects as https://host:8443/.
      extra = ''
        absolute_redirect off;
        port_in_redirect off;
      '';
      body = ''
        ${corsDavLocation}
          location = / {
            ${davRootSkipAuth}
            ${auth}
            try_files /__rustical_sso_no_such_file @rustical_root;
          }

        ${davRootNamed}

          location = /frontend {
            ${auth}
            try_files /__rustical_sso_no_such_file @rustical_root;
          }

          location @rustical_root {
            internal;
            return 302 https://$http_host/frontend/login;
          }

          location = /frontend/login {
            ${auth}
            try_files /__rustical_sso_no_such_file @rustical_sso;
          }

          location @rustical_sso {
            internal;
            include /config/nginx/proxy.conf;
            include /config/nginx/resolver.conf;
            set $upstream_app rustical;
            set $upstream_port ${toString cfg.port};
            set $upstream_proto http;
            proxy_method POST;
            proxy_set_header Content-Type application/x-www-form-urlencoded;
            proxy_set_header X-Forwarded-Port 443;
            ${loginBody.include}
            proxy_pass $upstream_proto://$upstream_app:$upstream_port/frontend/login;
          }

          location / {
        ${proxyCore} ${auth}
          }

          ${authLoc}
      '';
    };
  in {
    config.neo.core.secrets.templates = lib.mkIf (cfg.enabled && ssoEnabled) loginBody.templates;

    config.neo.services.rustical.proxyConf =
      lib.mkDefault
      (
        if ssoEnabled
        then ssoConf
        else standardConf
      );
  };
}
