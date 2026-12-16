{
  config,
  inputs,
  lib,
  ...
}: let
  e = import ./_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  check = import ./_check.nix {inherit lib;};

  cfg =
    (e.evalNeo {
      modules = [
        {
          neo.access.defaultGeo = {
            countryBlacklist = ["RU"];
            ipBlacklist = ["198.51.100.0/24"];
          };
          neo.services = {
            swag = {
              enabled = true;
              domain = "example.com";
              email = "admin@example.com";
            };
            tinyauth.enabled = true;
            filebrowser.enabled = true;
            pastebin = {
              enabled = true;
              customDomains = ["paste.example.org"];
              geo.countryWhitelist = ["CH"];
            };
          };
        }
      ];
    }).config;

  overlapCfg =
    (e.evalNeo {
      modules = [
        {
          neo.access.defaultGeo = {
            ipWhitelist = ["198.51.100.0/24"];
            ipBlacklist = ["198.51.100.0/24"];
          };
          neo.services = {
            swag = {
              enabled = true;
              domain = "example.com";
              email = "admin@example.com";
            };
            tinyauth.enabled = true;
            filebrowser.enabled = true;
            pastebin = {
              enabled = true;
              geo = {
                ipWhitelist = ["192.0.2.1"];
                ipBlacklist = ["192.0.2.1"];
              };
            };
          };
        }
      ];
    }).config;
  overlaps = lib.sort lib.lessThan (map (a: lib.head (lib.splitString ":" a.message)) (
    lib.filter (a: !a.assertion && lib.hasInfix "ipWhitelist and ipBlacklist" a.message) overlapCfg.assertions
  ));

  pastebin = cfg.neo.services.pastebin.geo;
  filebrowser = cfg.neo.services.filebrowser.geo;
  dbip = cfg.neo.core.swag.configFiles."nginx/dbip.conf";
in {
  perSystem = {pkgs, ...}: {
    checks.geo-access = check.problemsCheck pkgs "geo-access" "per-app geo follows access.defaultGeo field by field" (
      lib.optional (pastebin.countryWhitelist != ["CH"]) "pastebin keeps its own countryWhitelist"
      ++ lib.optional (pastebin.countryBlacklist != ["RU"]) "pastebin countryBlacklist follows access.defaultGeo"
      ++ lib.optional (pastebin.ipBlacklist != ["198.51.100.0/24"]) "pastebin ipBlacklist follows access.defaultGeo"
      ++ lib.optional (filebrowser.countryBlacklist != ["RU"] || filebrowser.countryWhitelist != []) "filebrowser follows access.defaultGeo"
      ++ lib.optional (!lib.hasInfix "~*^pastebin(\\.|$) p1;" dbip) "dbip.conf maps the pastebin subdomain to its own policy"
      ++ lib.optional (!lib.hasInfix "paste.example.org p1;" dbip) "dbip.conf maps the pastebin custom domain to its own policy"
      ++ lib.optional (lib.hasInfix "filebrowser" dbip) "dbip.conf has no line for an app that follows the default"
      ++ lib.optional (overlaps != ["neo.access.defaultGeo" "neo.services.pastebin.geo"]) "an IP overlap is reported once for the default and once per app with its own IP lists, got ${builtins.toJSON overlaps}"
      ++ lib.optional (!lib.hasInfix "p1:CH yes;" dbip || !lib.hasInfix "p1:RU no;" dbip || !lib.hasInfix "p0:RU no;" dbip) "dbip.conf country maps per policy"
    );
  };
}
