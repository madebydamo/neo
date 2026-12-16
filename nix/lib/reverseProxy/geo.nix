# DB-IP / geo allow-deny helpers for SWAG (linuxserver/mods:swag-dbip).
{lib, ...}: let
  neoUi = (import ../ui.nix {inherit lib;}).libExtensions.ui.neo.ui;
  inherit (lib) concatMapStrings concatStrings mkOption types;

  geoFields = ["countryWhitelist" "countryBlacklist" "continentBlacklist" "ipWhitelist" "ipBlacklist"];

  ipRange = types.strMatching "([0-9]{1,3}(\\.[0-9]{1,3}){3}|[0-9a-fA-F:]*:[0-9a-fA-F:.]*)(/[0-9]{1,3})?";

  hostKeys = svc:
    lib.unique (
      ["~*^${svc.subdomain}(\\.|$)"]
      ++ (svc.customDomains or [])
    );

  codes = l: lib.sort lib.lessThan (lib.unique (map lib.toUpper l));
  ranges = l: lib.sort lib.lessThan (lib.unique l);

  normalize = g: {
    countryWhitelist = codes (g.countryWhitelist or []);
    countryBlacklist = codes (g.countryBlacklist or []);
    continentBlacklist = codes (g.continentBlacklist or []);
    ipWhitelist = ranges (g.ipWhitelist or []);
    ipBlacklist = ranges (g.ipBlacklist or []);
  };

  hasIpRules = p: p.ipWhitelist != [] || p.ipBlacklist != [];

  policiesOf = {
    defaultGeo,
    services,
  }: let
    p0 = normalize defaultGeo;
    names = lib.attrNames services;
    own = lib.filter (p: p != p0) (lib.unique (map (n: normalize (services.${n}.geo or defaultGeo)) names));
    all = [p0] ++ own;
    ids = lib.genList (i: "p${toString i}") (lib.length all);
    indexed = lib.zipListsWith (id: p: {inherit id p;}) ids all;
    idOf = p: (lib.findFirst (e: e.p == p) (lib.head indexed) indexed).id;
    hostLines = concatMapStrings (
      n: let
        p = normalize (services.${n}.geo or defaultGeo);
      in
        lib.optionalString (p != p0) (concatMapStrings (h: "    ${h} ${idOf p};\n") (hostKeys services.${n}))
    ) (lib.filter (n: services.${n} ? subdomain) names);
  in {inherit indexed hostLines;};

  fieldText = {
    countryWhitelist = {
      label = "Allowed countries";
      default = "Two-letter country codes allowed to reach your apps, e.g. CH, DE. Empty allows all countries; otherwise only these (plus your home network).";
      app = "Two-letter country codes allowed to open this app, e.g. CH, DE. Empty allows all countries; otherwise only these (plus your home network).";
      example = ["CH" "DE" "AT"];
    };
    countryBlacklist = {
      label = "Blocked countries";
      default = "Two-letter country codes that are blocked, e.g. RU, CN. Empty blocks none. A visitor must pass both this and Allowed countries.";
      app = "Two-letter country codes that cannot open this app, e.g. RU, CN. Empty blocks none. A visitor must pass both this and Allowed countries.";
      example = ["RU" "CN" "KP"];
    };
    continentBlacklist = {
      label = "Blocked continents";
      default = "Continents that are blocked: AF, AS, EU, NA, OC, SA or AN. Empty blocks none.";
      app = "Continents that cannot open this app: AF, AS, EU, NA, OC, SA or AN. Empty blocks none.";
      example = ["AS" "AF"];
    };
    ipWhitelist = {
      label = "Always allow IPs";
      default = "IP addresses or ranges (e.g. 203.0.113.0/24) that always get through, even from a blocked country. Useful for your phone's mobile network.";
      app = "IP addresses or ranges (e.g. 203.0.113.0/24) that always open this app, even from a blocked country. Useful for your phone's mobile network.";
      example = ["104.28.253.0/24" "203.0.113.7"];
    };
    ipBlacklist = {
      label = "Always block IPs";
      default = "IP addresses or ranges that are always blocked, even from an allowed country or your home network.";
      app = "IP addresses or ranges that can never open this app, even from an allowed country or your home network.";
      example = ["198.51.100.0/24"];
    };
  };
  geoip2Conf = ''
    geoip2 /config/geoip2db/dbip-country-lite.mmdb {
        auto_reload 1w;
        $geoip2_data_continent_code   continent code;
        $geoip2_data_country_iso_code country iso_code;
    }
  '';

  mkGeoMapsConf = args: let
    inherit (policiesOf args) indexed hostLines;
    whitelistBody =
      concatMapStrings (
        e:
          lib.optionalString (e.p.countryWhitelist != []) (
            "    ~^${e.id}: no;\n"
            + concatMapStrings (c: "    ${e.id}:${c} yes;\n") e.p.countryWhitelist
          )
      )
      indexed;
    denyBody = field:
      concatMapStrings (
        e: concatMapStrings (c: "    ${e.id}:${c} no;\n") e.p.${field}
      )
      indexed;
    withIp = lib.filter (e: hasIpRules e.p) indexed;
    ipGeos =
      concatMapStrings (e: ''

        geo $neo_ip_access_${e.id} {
            default "";
        ${concatMapStrings (r: "    ${r} allow;\n") e.p.ipWhitelist}${concatMapStrings (r: "    ${r} deny;\n") e.p.ipBlacklist}}
      '')
      withIp;
  in
    ''
      map $host $neo_geo_policy {
          default p0;
      ${hostLines}}

      map "$neo_geo_policy:$geoip2_data_country_iso_code" $geo-whitelist {
          default yes;
      ${whitelistBody}}

      map "$neo_geo_policy:$geoip2_data_country_iso_code" $geo-blacklist {
          default yes;
      ${denyBody "countryBlacklist"}}

      map "$neo_geo_policy:$geoip2_data_continent_code" $continent-blacklist {
          default yes;
      ${denyBody "continentBlacklist"}}

      geo $lan-ip {
          default no;
          10.0.0.0/8 yes;
          172.16.0.0/12 yes;
          192.168.0.0/16 yes;
          127.0.0.1 yes;
      }
    ''
    + ipGeos
    + ''

      map $neo_geo_policy $neo_ip_access {
          default "";
      ${concatMapStrings (e: "    ${e.id} $neo_ip_access_${e.id};\n") withIp}}
    '';
in {
  libExtensions.geo = {
    neo = {
      inherit geoFields;

      geoAccessInclude = "  include /config/nginx/geo-access.conf;\n";

      mkGeoFieldOptions = {inherits ? null}:
        lib.listToAttrs (lib.imap0 (
            i: f: let
              t = fieldText.${f};
            in
              lib.nameValuePair f (
                mkOption {
                  type = types.listOf (
                    if lib.hasPrefix "ip" f
                    then ipRange
                    else types.str
                  );
                  default = [];
                  description =
                    if inherits == null
                    then t.default
                    else t.app;
                  inherit (t) example;
                }
                // {
                  rank = i * 10;
                  ui = neoUi.mkUi {inherit (t) label;};
                }
                // lib.optionalAttrs (inherits != null) {
                  inherits = {
                    path = "${inherits.from}.${f}";
                    inherit (inherits) label;
                    fromModule = true;
                  };
                }
              )
          )
          geoFields);

      geoIpOverlap = g: lib.intersectLists (g.ipWhitelist or []) (g.ipBlacklist or []);

      inherit geoip2Conf mkGeoMapsConf;

      geoPolicies = args: map (e: {inherit (e) id p;}) (policiesOf args).indexed;

      mkDbipConf = args: concatStrings [geoip2Conf "\n" (mkGeoMapsConf args)];

      geoAccessConf = ''
        if ($lan-ip = yes) {
            set $geo-whitelist yes;
            set $geo-blacklist yes;
            set $continent-blacklist yes;
        }
        # IP rules beat country/continent: allow bypasses them, deny beats
        # the country whitelist and LAN.
        if ($neo_ip_access = allow) {
            set $geo-whitelist yes;
            set $geo-blacklist yes;
            set $continent-blacklist yes;
        }
        if ($neo_ip_access = deny) {
            set $geo-whitelist no;
        }
        if ($uri ~ ^/_neo404/) {
            set $geo-whitelist yes;
            set $geo-blacklist yes;
            set $continent-blacklist yes;
        }
        if ($geo-whitelist = no) { return 404; }
        if ($geo-blacklist = no) { return 404; }
        if ($continent-blacklist = no) { return 404; }
      '';
    };
  };
}
