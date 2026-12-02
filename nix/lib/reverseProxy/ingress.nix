# Per-service ingress posture (LAN / Tailscale / NetBird / public web via rathole).
#
# Rathole is a shared tunnel (HTTP 80 + SWAG PROXY-protocol HTTPS). There are
# no per-app rathole listen ports. By default the class comes from the visitor
# address: on the PROXY-protocol listener that is the address the edge
# streamproxy saw (this machine's or one at the far end of a rathole tunnel),
# which only a streamproxy writes. A private address there is the edge's
# network, so it counts as home network. Setting services.rathole.isWeb passes
# forceWebPort so every request arriving on that port counts as web instead.
# "web" off denies the vhost for public addresses. HTTP-01 on port 80 is never
# gated here.
{lib, ...}: let
  inherit (lib) concatMapStrings elem optionalString unique;

  defaultIngress = ["local" "tailscale" "netbird" "web"];

  hostKeys = svc:
    unique (
      ["~*^${svc.subdomain}(\\.|$)"]
      ++ (svc.customDomains or [])
    );

  allows = svc: variant:
    elem variant (svc.ingress or defaultIngress);

  denyLines = services: variant:
    concatMapStrings (
      svc:
        optionalString (!allows svc variant) (
          concatMapStrings (h: "    ${h} 0;\n") (hostKeys svc)
        )
    ) (lib.attrValues services);
in {
  libExtensions.ingress = {
    neo = rec {
      ingressVariants = defaultIngress;

      # HTTP-context maps + geo. Included from nginx.conf (see swag-patcher).
      # netbirdRanges: the NetBird network's address ranges (empty without
      # the client). They lie in private or Tailscale space, so they are
      # asked first.
      # forceWebPort: optional listener port (e.g. 8443 when rathole.isWeb is
      # enabled) whose requests are always classified as `web`.
      mkIngressMapsConf = {
        services,
        netbirdRanges ? [],
        forceWebPort ? null,
      }: ''
        ## Neo-managed — per-service ingress classification and allow maps.
        ## Class by visitor address (the PROXY header's on the PROXY-protocol
        ## port, so also behind streamproxy and rathole${optionalString (forceWebPort != null) "; port ${toString forceWebPort} forced to web"}): NetBird range →
        ## netbird; RFC1918/loopback/ULA → local; Tailscale CGNAT/ULA →
        ## tailscale; anything else → web.
        ## IPv6 visitors keep their address (SWAG's swag-ipv6 network), so a
        ## home device on a public IPv6 address counts as web.

        geo $ingress_is_lan {
            default 0;
            10.0.0.0/8 1;
            172.16.0.0/12 1;
            192.168.0.0/16 1;
            127.0.0.0/8 1;
            ::1 1;
            fc00::/7 1;
            fe80::/10 1;
        }

        geo $ingress_is_tailscale {
            default 0;
            100.64.0.0/10 1;
            fd7a:115c:a1e0::/48 1;
        }

        geo $ingress_is_netbird {
            default 0;
        ${concatMapStrings (r: "    ${r} 1;\n") netbirdRanges}}
        ${
          if forceWebPort == null
          then ''

            map "$ingress_is_netbird:$ingress_is_lan:$ingress_is_tailscale" $ingress_class {
                default web;
                "~^1:" netbird;
                "0:1:0" local;
                "0:0:1" tailscale;
                "0:1:1" tailscale;
                "0:0:0" web;
            }
          ''
          else ''

            map $server_port $ingress_force_web {
                default 0;
                ${toString forceWebPort} 1;
            }

            map "$ingress_force_web:$ingress_is_netbird:$ingress_is_lan:$ingress_is_tailscale" $ingress_class {
                default web;
                "~^1:" web;
                "~^0:1:" netbird;
                "0:0:1:0" local;
                "0:0:0:1" tailscale;
                "0:0:1:1" tailscale;
                "0:0:0:0" web;
            }
          ''
        }

        map $host $ingress_allow_local {
            default 1;
        ${denyLines services "local"}}

        map $host $ingress_allow_tailscale {
            default 1;
        ${denyLines services "tailscale"}}

        map $host $ingress_allow_netbird {
            default 1;
        ${denyLines services "netbird"}}

        map $host $ingress_allow_web {
            default 1;
        ${denyLines services "web"}}
      '';

      # Server-context deny. Included from listen-https.conf so every vhost
      # (mkSubdomainProxyConf and hand-written) is gated.
      ingressAccessConf = ''
        ## Neo-managed — deny requests whose ingress class is not selected.
        set $ingress_ok 1;
        if ($ingress_class = local) {
            set $ingress_ok $ingress_allow_local;
        }
        if ($ingress_class = tailscale) {
            set $ingress_ok $ingress_allow_tailscale;
        }
        if ($ingress_class = netbird) {
            set $ingress_ok $ingress_allow_netbird;
        }
        if ($ingress_class = web) {
            set $ingress_ok $ingress_allow_web;
        }
        if ($uri ~ ^/_neo404/) {
            set $ingress_ok 1;
        }
        if ($ingress_ok = 0) {
            return 404;
        }
      '';
    };
  };
}
