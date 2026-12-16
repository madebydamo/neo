# Default access for every app (docs/design/access-and-defaults.md): where apps
# can be opened from, whether they ask for the login page, and whether they
# sign in with the shared login (OIDC through tinyauth). Each app follows these
# until its own setting is changed.
#
# Options declared with lib.neo.mkInheritedOption { fromModule = true; } inside a
# service (ingress and auth.enabled from mkReverseProxyOptions, sso from
# mkSsoOption) cannot read `config` where they are declared, so this module
# gives each of them its source's value with mkDefault. settings.toml values
# (normal priority) still win.
{...}: {
  flake.modules.nixos.access = {
    config,
    lib,
    options,
    ...
  }: let
    inherit (lib) mkOption types;
    ui = lib.neo.ui;
    cfg = config.neo.access;
    tinyauth = config.neo.services.tinyauth or {};

    # Paths (below a service) of options that take their value from a module,
    # into plain submodules (auth.enabled), not into attrsOf / listOf entries.
    inheritedPaths = prefix: opts:
      lib.concatMap (
        k: let
          o = opts.${k};
        in
          if lib.isOption o
          then
            if (o.inherits.fromModule or false)
            then [
              {
                path = prefix ++ [k];
                from = o.inherits.path;
              }
            ]
            else if (o.type.name or "") == "submodule"
            then inheritedPaths (prefix ++ [k]) (o.type.getSubOptions [])
            else []
          else []
      ) (lib.filter (k: !(lib.hasPrefix "_" k)) (lib.attrNames opts));

    serviceDefaults = name: let
      subs = lib.neo.serviceSubOptions options name;
    in
      lib.foldl' lib.recursiveUpdate {} (map (
        i:
          lib.setAttrByPath i.path (
            lib.mkDefault (lib.getAttrFromPath (lib.splitString "." i.from) config.neo)
          )
      ) (inheritedPaths [] subs));
  in {
    options.neo.access = {
      defaultIngress =
        mkOption {
          type = types.listOf (types.enum lib.neo.ingressVariants);
          default = lib.neo.ingressVariants;
          # Each app's Reachable from (mkReverseProxyOptions) follows this.
          description = "Where apps can be opened from, unless an app sets its own. Home network means devices at home, Tailscale and NetBird your own devices anywhere, Internet everyone.";
        }
        // {
          rank = 10;
          ui = ui.mkUi {
            label = "Apps are reachable from";
            summary = true;
            choices = lib.neo.ingressVariants;
            choiceLabels = lib.neo.ingressChoiceLabels;
          };
        };

      defaultLogin =
        mkOption {
          type = types.bool;
          default = true;
          # Each app's auth.enabled follows this, unless the app fixes it.
          description = "Apps ask everyone to log in on the shared login page before they open, unless an app sets its own. Apps that must always ask, or that have their own logins for phone apps, keep their setting.";
        }
        // {
          rank = 20;
          ui = ui.mkUi {
            label = "Apps ask for login";
            summary = true;
          };
        };

      defaultSso =
        mkOption {
          type = types.bool;
          default = false;
          # Each app's sso option (lib.neo.mkSsoOption) follows this: OIDC
          # through tinyauth's OIDC server (tinyauth.oidcClients).
          description = "Apps that can use it sign you in with your login page account, so you manage users in one place instead of in every app. Needs the login page (tinyauth) and a domain.";
        }
        // {
          rank = 30;
          ui = ui.mkUi {
            label = "Sign in to apps with your login page account";
            summary = true;
          };
        };

      defaultGeo =
        mkOption {
          type = types.submodule {options = lib.neo.mkGeoFieldOptions {};};
          default = {};
          description = "Allow or block visitors by country, continent or IP address, unless an app sets its own. Empty lists let everyone in; IP rules win over country rules.";
        }
        // {
          rank = 40;
          ui = ui.mkUi {
            group = ui.mkGroup {
              id = "geo";
              label = "Geo & IP filter";
              description = "Allow or block visitors by country, continent or IP range";
              icon = ui.icons.map;
              rank = 110;
            };
          };
        };
    };

    config = {
      neo.services = lib.genAttrs (lib.attrNames options.neo.services) serviceDefaults;

      assertions = [
        {
          assertion = !cfg.defaultSso || (tinyauth.enabled or false);
          message = "neo.access.defaultSso: signing in to apps with the login page account needs the login page (services.tinyauth.enabled).";
        }
        {
          assertion = lib.neo.geoIpOverlap cfg.defaultGeo == [];
          message = "neo.access.defaultGeo: ranges listed in both ipWhitelist and ipBlacklist: ${lib.concatStringsSep ", " (lib.neo.geoIpOverlap cfg.defaultGeo)}";
        }
      ];
    };
  };
}
