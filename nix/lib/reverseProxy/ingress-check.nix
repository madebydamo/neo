# Unit checks for per-service ingress maps and SWAG wiring.
{...}: {
  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    ingress = (import ./ingress.nix {inherit lib;}).libExtensions.ingress.neo;

    inherit (import ../../output/_check.nix {inherit lib;}) expectTrue;

    localOnly = {
      pastebin = {
        subdomain = "pastebin";
        customDomains = ["pastes.example.com"];
        ingress = ["local"];
      };
    };
    allThree = {
      neo = {
        subdomain = "neo";
        customDomains = [];
        ingress = ["local" "tailscale" "netbird" "web"];
      };
    };
    webAndTailscale = {
      vault = {
        subdomain = "vaultwarden";
        ingress = ["tailscale" "web"];
      };
    };
    mixed = localOnly // allThree // webAndTailscale;

    localConf = ingress.mkIngressMapsConf {services = localOnly;};
    allConf = ingress.mkIngressMapsConf {services = allThree;};
    mixedConf = ingress.mkIngressMapsConf {services = mixed;};
    forceWebConf = ingress.mkIngressMapsConf {
      services = allThree;
      forceWebPort = 8443;
    };
    noNetbird = {
      jelly = {
        subdomain = "jelly";
        ingress = ["local" "tailscale" "web"];
      };
    };
    netbirdAndNoWeb =
      noNetbird
      // {
        website = {
          subdomain = "website";
          ingress = ["local" "tailscale" "netbird"];
        };
      };
    netbirdConf = ingress.mkIngressMapsConf {
      services = noNetbird;
      netbirdRanges = ["10.213.0.0/16"];
    };

    # Plain-port address classification across every IPv4/IPv6 range.
    classifyConf = pkgs.writeText "classify.conf" ''
      pid /tmp/nginx/nginx.pid;
      error_log stderr;
      events {}
      http {
        access_log off;
        ${ingress.mkIngressMapsConf {
        services = noNetbird;
        netbirdRanges = ["10.213.0.0/16" "100.70.0.0/16"];
      }}
        set_real_ip_from 127.0.0.1;
        real_ip_header X-Real-IP;
        client_body_temp_path /tmp/nginx/body;
        proxy_temp_path /tmp/nginx/proxy;
        fastcgi_temp_path /tmp/nginx/fastcgi;
        uwsgi_temp_path /tmp/nginx/uwsgi;
        scgi_temp_path /tmp/nginx/scgi;
        server {
          listen 127.0.0.1:8080;
          location / {
            return 200 "$ingress_class\n";
          }
        }
      }
    '';

    # Real PROXY-protocol listener + real_ip_header proxy_protocol + ingressAccessConf,
    # matching production SWAG (both default and forceWebPort = 8443 for rathole.isWeb).
    mkProxyProtocolConf = {
      name,
      forceWebPort ? null,
    }:
      pkgs.writeText "${name}.conf" ''
        pid /tmp/nginx-${name}/nginx.pid;
        error_log stderr;
        events {}
        http {
          access_log off;
          ${ingress.mkIngressMapsConf {
          services = netbirdAndNoWeb;
          netbirdRanges = ["10.213.0.0/16" "100.70.0.0/16"];
          inherit forceWebPort;
        }}
          set_real_ip_from 127.0.0.1;
          real_ip_header proxy_protocol;
          client_body_temp_path /tmp/nginx-${name}/body;
          proxy_temp_path /tmp/nginx-${name}/proxy;
          fastcgi_temp_path /tmp/nginx-${name}/fastcgi;
          uwsgi_temp_path /tmp/nginx-${name}/uwsgi;
          scgi_temp_path /tmp/nginx-${name}/scgi;
          server {
            listen 127.0.0.1:8080;
            listen 127.0.0.1:8443 proxy_protocol;
            server_name _;
            ${ingress.ingressAccessConf}
            location / {
              return 200 "$ingress_class\n";
            }
          }
        }
      '';

    ppDefaultConf = mkProxyProtocolConf {name = "pp-default";};
    ppForceWebConf = mkProxyProtocolConf {
      name = "pp-force-web";
      forceWebPort = 8443;
    };

    body = lib.concatStrings [
      (expectTrue "variants" (ingress.ingressVariants == ["local" "tailscale" "netbird" "web"]))
      (expectTrue "access-class-netbird" (lib.hasInfix "$ingress_allow_netbird" ingress.ingressAccessConf))
      (expectTrue "netbird-geo-range" (lib.hasInfix "10.213.0.0/16 1;" netbirdConf))
      (expectTrue "netbird-geo-empty-without-client" (!lib.hasInfix "10.213.0.0/16" localConf))
      (expectTrue "netbird-not-ticked-denies" (lib.hasInfix "~*^jelly(\\.|$) 0;" netbirdConf))
      (expectTrue "access-returns-404" (lib.hasInfix "return 404;" ingress.ingressAccessConf))
      (expectTrue "access-exempts-error-assets" (lib.hasInfix "/_neo404/" ingress.ingressAccessConf))
      (expectTrue "access-class-web" (lib.hasInfix "$ingress_allow_web" ingress.ingressAccessConf))
      (expectTrue "default-no-port-class" (!lib.hasInfix "$server_port" localConf))
      (expectTrue "force-web-port" (lib.hasInfix "8443 1;" forceWebConf && lib.hasInfix "$ingress_force_web" forceWebConf))
      (expectTrue "tailscale-cgnat" (lib.hasInfix "100.64.0.0/10 1;" localConf))
      (expectTrue "local-only-denies-web-sub" (lib.hasInfix "~*^pastebin(\\.|$) 0;" localConf))
      (expectTrue "local-only-denies-web-custom" (lib.hasInfix "pastes.example.com 0;" localConf))
      (expectTrue "all-three-no-host-deny" (!lib.hasInfix "~*^neo(\\.|$)" allConf))
      (expectTrue "mixed-vault-denies-local" (
        lib.hasInfix "~*^vaultwarden(\\.|$) 0;" mixedConf
        && lib.hasInfix "~*^pastebin(\\.|$) 0;" mixedConf
      ))
    ];
  in {
    checks.ingress-posture = pkgs.runCommand "ingress-posture" {} ''
      set -euo pipefail
      fail=0
      ${body}
      if [ "$fail" -ne 0 ]; then
        exit 1
      fi

      # 1. Plain-port address classification across every IPv4/IPv6 range.
      mkdir -p /tmp/nginx
      ${pkgs.nginx}/bin/nginx -c ${classifyConf} -p /tmp/nginx
      for i in $(seq 1 50); do
        ${pkgs.curl}/bin/curl -s -o /dev/null http://127.0.0.1:8080/ && break
        sleep 0.1
      done
      class() {
        got=$(${pkgs.curl}/bin/curl -s -H "X-Real-IP: $2" "http://127.0.0.1:$1/")
        if [ "$got" != "$3" ]; then
          echo "FAIL class of $2 on port $1: expected $3, got $got" >&2
          fail=1
        fi
      }
      class 8080 192.168.1.20 local
      class 8080 10.0.2.15 local
      class 8080 172.18.0.1 local
      class 8080 fd12:3456::1 local
      class 8080 100.101.102.103 tailscale
      class 8080 fd7a:115c:a1e0::5 tailscale
      class 8080 10.213.56.189 netbird
      class 8080 100.70.1.2 netbird
      class 8080 203.0.113.9 web
      class 8080 2a02:1210::1 web
      pid=$(cat /tmp/nginx/nginx.pid)
      kill "$pid"
      while kill -0 "$pid" 2>/dev/null; do sleep 0.05; done

      # 2. Real PROXY-protocol listener (default: visitor IP decides; forceWebPort: 8443 forced to web).
      run_pp_suite() {
        local name="$1" conf="$2" mode="$3"
        mkdir -p "/tmp/nginx-$name"
        ${pkgs.nginx}/bin/nginx -c "$conf" -p "/tmp/nginx-$name"
        for i in $(seq 1 50); do
          ${pkgs.curl}/bin/curl -s -o /dev/null http://127.0.0.1:8080/ && break
          sleep 0.1
        done
        ${pkgs.python3}/bin/python3 - "$mode" <<'PY' || fail=1
      import socket, sys

      mode = sys.argv[1]

      def req(port, host, proxy_line=None):
          s = socket.create_connection(("127.0.0.1", port), timeout=5)
          payload = ""
          if proxy_line:
              payload += proxy_line + "\r\n"
          payload += f"GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
          s.sendall(payload.encode())
          chunks = []
          while True:
              data = s.recv(4096)
              if not data:
                  break
              chunks.append(data)
          s.close()
          head, _, body = b"".join(chunks).decode("latin1").partition("\r\n\r\n")
          status = int(head.split("\r\n", 1)[0].split()[1])
          return status, body.strip()

      if mode == "default":
          cases = [
              # Direct plain listener: 127.0.0.1 -> local
              (8080, "website.example.com", None, 200, "local"),
              # PROXY-protocol listener: visitor address decides
              (8443, "website.example.com", "PROXY TCP4 10.213.56.189 10.213.180.53 54321 443", 200, "netbird"),
              (8443, "jelly.example.com", "PROXY TCP4 10.213.56.189 10.213.180.53 54321 443", 404, None),
              (8443, "website.example.com", "PROXY TCP4 100.101.102.103 100.64.0.1 54321 443", 200, "tailscale"),
              (8443, "website.example.com", "PROXY TCP4 192.168.1.20 192.168.1.1 54321 443", 200, "local"),
              (8443, "website.example.com", "PROXY TCP4 203.0.113.9 82.38.64.10 54321 443", 404, None),
              (8443, "jelly.example.com", "PROXY TCP4 203.0.113.9 82.38.64.10 54321 443", 200, "web"),
              (8443, "website.example.com", "PROXY TCP6 2001:db8::1 2001:db8::2 54321 443", 404, None),
              (8443, "jelly.example.com", "PROXY TCP6 2001:db8::1 2001:db8::2 54321 443", 200, "web"),
          ]
      else:
          cases = [
              # Plain listener still classifies by visitor IP
              (8080, "website.example.com", None, 200, "local"),
              # forceWebPort=8443 forces every PROXY-protocol visitor to web
              (8443, "website.example.com", "PROXY TCP4 10.213.56.189 10.213.180.53 54321 443", 404, None),
              (8443, "jelly.example.com", "PROXY TCP4 10.213.56.189 10.213.180.53 54321 443", 200, "web"),
              (8443, "website.example.com", "PROXY TCP4 192.168.1.20 192.168.1.1 54321 443", 404, None),
              (8443, "website.example.com", "PROXY TCP4 100.101.102.103 100.64.0.1 54321 443", 404, None),
              (8443, "website.example.com", "PROXY TCP4 203.0.113.9 82.38.64.10 54321 443", 404, None),
          ]

      failed = False
      for port, host, pl, want_status, want_class in cases:
          status, body = req(port, host, pl)
          if status != want_status or (want_class is not None and body != want_class):
              print(
                  f"FAIL [{mode}] port={port} host={host} proxy={pl!r}: "
                  f"expected ({want_status}, {want_class!r}), got ({status}, {body!r})",
                  file=sys.stderr,
              )
              failed = True
      if failed:
          sys.exit(1)
      PY
        pid=$(cat "/tmp/nginx-$name/nginx.pid")
        kill "$pid"
        while kill -0 "$pid" 2>/dev/null; do sleep 0.05; done
      }

      run_pp_suite pp-default ${ppDefaultConf} default
      run_pp_suite pp-force-web ${ppForceWebConf} force-web

      if [ "$fail" -ne 0 ]; then
        exit 1
      fi

      listen=${./listen.nix}
      swag=${../../services/swag/default.nix}
      option=${./reverseProxy.nix}
      httpIncludes=${pkgs.writeText "swag-http-includes" (import ./listen.nix {inherit lib;}).libExtensions.listen.neo.swagHttpIncludesConf}
      ratholeOpt=${../../services/rathole/option.nix}

      if ! grep -q 'ingress-access.conf' "$listen"; then
        echo "FAIL listenHttpsConf must include ingress-access.conf" >&2
        exit 1
      fi
      if ! grep -q 'mkIngressMapsConf' "$swag"; then
        echo "FAIL swag must materialize ingress-maps.conf via mkIngressMapsConf" >&2
        exit 1
      fi
      if ! grep -q 'ingressAccessConf' "$swag"; then
        echo "FAIL swag must materialize ingress-access.conf" >&2
        exit 1
      fi
      if ! grep -q 'rathole\.isWeb' "$swag"; then
        echo "FAIL swag must wire rathole.isWeb into mkIngressMapsConf forceWebPort" >&2
        exit 1
      fi
      if ! grep -q 'isWeb = mkOption' "$ratholeOpt"; then
        echo "FAIL rathole option.nix must declare isWeb" >&2
        exit 1
      fi
      if ! grep -q 'ingress-maps.conf' "$httpIncludes"; then
        echo "FAIL swagHttpIncludesConf must include ingress-maps.conf" >&2
        exit 1
      fi
      if ! grep -q 'ingress' "$option"; then
        echo "FAIL mkReverseProxyOptions must declare ingress" >&2
        exit 1
      fi

      touch "$out"
    '';
  };
}
