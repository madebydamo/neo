{lib, ...}: let
  inherit ((import ./reverseProxy/reverseProxy.nix {inherit lib;}).libExtensions.reverseProxy.neo) getProxiedServices;
in {
  libExtensions.dns = {
    neo = rec {
      localDnsNames = {
        domain,
        onlySubdomains ? true,
        subdomains ? [],
        customDomains ? [],
        proxyPassDomains ? [],
      }: let
        hasDomain = domain != null && domain != "";
        fqdns = lib.optionals hasDomain (map (sub: "${sub}.${domain}") subdomains);
        apex = lib.optional (hasDomain && !onlySubdomains) domain;
      in
        lib.unique (fqdns ++ customDomains ++ proxyPassDomains ++ apex);

      localDnsNamesFromConfig = config: let
        swagCfg = config.neo.services.swag or {};
        appServices = getProxiedServices config;
      in
        localDnsNames {
          domain = swagCfg.domain or null;
          onlySubdomains = swagCfg.onlySubdomains or true;
          subdomains = lib.catAttrs "subdomain" (lib.attrValues appServices);
          customDomains = lib.concatLists (lib.catAttrs "customDomains" (lib.attrValues appServices));
          proxyPassDomains = lib.attrNames (swagCfg.proxyPass or {});
        };

      splitDnsActive = config:
        (config.neo.services.tailscale.enabled or false)
        && (config.neo.services.tailscale.splitDns or false);

      # The NetBird network answers this server's app names (a zone in its control plane).
      netbirdAppNamesActive = config:
        (config.neo.services.netbird.enabled or false)
        && (config.neo.services.netbird.appNames or false);

      netbirdDnsActive = config:
        (config.neo.services.netbird.enabled or false)
        && (config.neo.services.netbird.acceptDns or false);

      netbirdRanges = config:
        lib.optional (config.neo.services.netbird.enabled or false)
        config.neo.services.netbird.networkRange;

      # Pi-hole only counts with localIP set, so the names rewrite off the public A record.
      privateHostnameDnsActive = config: let
        pihole = config.neo.services.pihole or {};
        ip = pihole.localIP or null;
        piholeRewrites = (pihole.enabled or false) && ip != null && ip != "";
      in
        piholeRewrites || splitDnsActive config || netbirdAppNamesActive config;

      piholeDnsPublishPorts = {
        splitDnsActive,
        localIP,
      }:
        if splitDnsActive
        then [
          "${localIP}:53:53/tcp"
          "${localIP}:53:53/udp"
        ]
        else [
          "53:53/tcp"
          "53:53/udp"
        ];
    };
  };
}
