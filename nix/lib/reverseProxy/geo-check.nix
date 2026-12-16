{...}: {
  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    geo = (import ./geo.nix {inherit lib;}).libExtensions.geo.neo;
    ingress = (import ./ingress.nix {inherit lib;}).libExtensions.ingress.neo;

    inherit (import ../../output/_check.nix {inherit lib;}) expectTrue expectEq;

    defaultGeo = {
      countryWhitelist = [];
      countryBlacklist = ["RU"];
      continentBlacklist = [];
      ipWhitelist = [];
      ipBlacklist = ["198.51.100.0/24"];
    };
    swissOnly =
      defaultGeo
      // {
        countryWhitelist = ["ch"];
        ipWhitelist = ["203.0.113.7"];
      };
    services = {
      neo = {
        subdomain = "neo";
        geo = defaultGeo;
      };
      pastebin = {
        subdomain = "pastebin";
        customDomains = ["pastes.example.com"];
        geo = swissOnly;
      };
      vault = {
        subdomain = "vaultwarden";
        geo = swissOnly // {countryWhitelist = ["CH"];};
      };
      wiki = {
        subdomain = "wiki";
        geo = defaultGeo // {continentBlacklist = ["AS"];};
      };
    };

    args = {inherit defaultGeo services;};
    maps = geo.mkGeoMapsConf args;
    policies = geo.geoPolicies args;
    plainConf = geo.mkGeoMapsConf {
      inherit defaultGeo;
      services = {inherit (services) neo;};
    };

    conf = pkgs.writeText "geo.conf" ''
      pid /tmp/nginx-geo/nginx.pid;
      error_log stderr;
      events {}
      http {
        access_log off;
        map $http_x_country $geoip2_data_country_iso_code {
          default $http_x_country;
        }
        map $http_x_continent $geoip2_data_continent_code {
          default $http_x_continent;
        }
      ${maps}
      ${ingress.mkIngressMapsConf {
        services = {};
        netbirdRanges = ["100.70.0.0/16"];
      }}
        set_real_ip_from 127.0.0.1;
        real_ip_header X-Real-IP;
        client_body_temp_path /tmp/nginx-geo/body;
        proxy_temp_path /tmp/nginx-geo/proxy;
        fastcgi_temp_path /tmp/nginx-geo/fastcgi;
        uwsgi_temp_path /tmp/nginx-geo/uwsgi;
        scgi_temp_path /tmp/nginx-geo/scgi;
        server {
          listen 127.0.0.1:8080;
          server_name _;
      ${geo.geoAccessConf}
          location / {
            return 200 "$neo_geo_policy";
          }
        }
      }
    '';

    body = lib.concatStrings [
      (expectEq "policy-count" (lib.length policies) 3)
      (expectEq "p0-is-default" (lib.head policies).p.countryBlacklist ["RU"])
      (expectTrue "own-policy-host" (lib.hasInfix "~*^pastebin(\\.|$) p1;" maps))
      (expectTrue "own-policy-custom-domain" (lib.hasInfix "pastes.example.com p1;" maps))
      (expectTrue "equal-policies-share" (lib.hasInfix "~*^vaultwarden(\\.|$) p1;" maps))
      (expectTrue "continent-policy" (lib.hasInfix "~*^wiki(\\.|$) p2;" maps))
      (expectTrue "default-needs-no-line" (!lib.hasInfix "~*^neo(" maps))
      (expectTrue "whitelist-per-policy" (lib.hasInfix "p1:CH yes;" maps && lib.hasInfix "~^p1: no;" maps))
      (expectTrue "blacklist-inherited" (lib.hasInfix "p1:RU no;" maps && lib.hasInfix "p2:RU no;" maps))
      (expectTrue "ip-geo-per-policy" (lib.hasInfix "geo $neo_ip_access_p1" maps && lib.hasInfix "p1 $neo_ip_access_p1;" maps))
      (expectTrue "plain-only-p0" (!lib.hasInfix " p1;" plainConf && lib.hasInfix "p0:RU no;" plainConf))
      (expectTrue "dbip-has-geoip2" (lib.hasInfix "geoip2 /config/geoip2db/dbip-country-lite.mmdb" (geo.mkDbipConf args)))
      (expectEq "overlap" (geo.geoIpOverlap {
        ipWhitelist = ["10.0.0.1" "10.0.0.2"];
        ipBlacklist = ["10.0.0.2"];
      }) ["10.0.0.2"])
    ];
  in {
    checks.geo-policies = pkgs.runCommand "geo-policies" {} ''
      set -euo pipefail
      fail=0
      ${body}
      if [ "$fail" -ne 0 ]; then
        exit 1
      fi

      mkdir -p /tmp/nginx-geo
      ${pkgs.nginx}/bin/nginx -t -c ${conf} -p /tmp/nginx-geo
      ${pkgs.nginx}/bin/nginx -c ${conf} -p /tmp/nginx-geo
      for i in $(seq 1 50); do
        ${pkgs.curl}/bin/curl -s -o /dev/null http://127.0.0.1:8080/ && break
        sleep 0.1
      done
      want() {
        local host="$1" ip="$2" country="$3" continent="$4" status="$5" policy="$6" path="''${7:-/}"
        got=$(${pkgs.curl}/bin/curl -s -w '|%{http_code}' -H "Host: $host" -H "X-Real-IP: $ip" \
          -H "X-Country: $country" -H "X-Continent: $continent" "http://127.0.0.1:8080$path")
        local code="''${got##*|}" text="''${got%|*}"
        if [ "$code" != "$status" ] || { [ "$status" = 200 ] && [ -n "$policy" ] && [ "$text" != "$policy" ]; }; then
          echo "FAIL $host $ip $country/$continent $path: expected $status $policy, got $code $text" >&2
          fail=1
        fi
      }
      want neo.example.com 203.0.113.50 US NA 200 p0
      want neo.example.com 203.0.113.50 RU EU 404 ""
      want neo.example.com 198.51.100.4 CH EU 404 ""
      want neo.example.com 192.168.1.5 RU EU 200 p0
      want neo.example.com 100.95.65.17 RU EU 200 p0
      want neo.example.com 203.0.113.7 RU EU 404 ""
      want neo.example.com 203.0.113.50 RU EU 200 p0 /_neo404/x
      want example.com 203.0.113.50 US NA 200 p0
      want pastebin.example.com 203.0.113.50 CH EU 200 p1
      want pastebin.example.com 203.0.113.50 DE EU 404 ""
      want pastebin.example.com 203.0.113.50 "" "" 404 ""
      want pastebin.example.com 203.0.113.7 DE EU 200 p1
      want pastebin.example.com 198.51.100.4 CH EU 404 ""
      want pastebin.example.com 192.168.1.5 DE EU 200 p1
      want pastebin.example.com 100.95.65.17 "" "" 200 p1
      want pastebin.example.com fd7a:115c:a1e0::5 "" "" 200 p1
      want pastebin.example.com 100.70.0.9 "" "" 200 p1
      want pastebin.example.com fd00::5 "" "" 200 p1
      want pastebin.example.com 127.0.0.2 "" "" 200 p1
      want pastebin.example.com 100.63.0.1 "" "" 404 ""
      want pastes.example.com 203.0.113.50 CH EU 200 p1
      want pastes.example.com 203.0.113.50 DE EU 404 ""
      want vaultwarden.example.com 203.0.113.50 CH EU 200 p1
      want wiki.example.com 203.0.113.50 US NA 200 p2
      want wiki.example.com 203.0.113.50 JP AS 404 ""
      want wiki.example.com 203.0.113.50 RU EU 404 ""
      want neo.example.com 203.0.113.50 JP AS 200 p0
      pid=$(cat /tmp/nginx-geo/nginx.pid)
      kill "$pid"
      while kill -0 "$pid" 2>/dev/null; do sleep 0.05; done
      if [ "$fail" -ne 0 ]; then
        exit 1
      fi
      touch "$out"
    '';
  };
}
