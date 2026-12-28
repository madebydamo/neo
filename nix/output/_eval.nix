# NixOS evaluations and option walks for checks; import-tree skips `_` files:
#   e = import ../output/_eval.nix {inherit inputs lib; neoFlake = config.flake;};
{
  inputs,
  lib,
  neoFlake,
}: let
  descriptionText = o: let
    d = o.description or "";
  in
    if builtins.isString d
    then d
    else d.text or "";
in rec {
  # Neo on a minimal container system; `base` adds nixosModules.base.
  evalNeo = {
    modules ? [],
    base ? false,
  }:
    inputs.nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      specialArgs.lib = neoFlake.lib;
      modules =
        [neoFlake.nixosModules.default]
        ++ lib.optional base neoFlake.nixosModules.base
        ++ [
          {
            nixpkgs.pkgs = inputs.nixpkgs.legacyPackages.x86_64-linux;
            boot.isContainer = true;
            fileSystems."/" = {
              device = "x";
              fsType = "ext4";
            };
            system.stateVersion = "24.11";
          }
        ]
        ++ modules;
    };

  # Every built-in service enabled, with the settings they cannot start
  # without (domain, relay, Pi-hole address, VPN address, a tunnel entry).
  allEnabled = {modules ? []}: let
    names = lib.attrNames (lib.filterAttrs (_: t: t == "directory") (builtins.readDir ../services));
  in {
    inherit names;
    eval = evalNeo {
      modules =
        [
          {
            neo.services =
              lib.genAttrs names (_: {enabled = true;})
              // {
                swag = {
                  enabled = true;
                  domain = "example.com";
                  email = "admin@example.com";
                  crowdsec.enabled = true;
                };
                rathole = {
                  enabled = true;
                  remoteAddr = "relay.example.net:2333";
                  name = "home";
                  servers.example = {
                    remoteAddr = "relay2.example.net";
                    name = "home";
                  };
                };
                pihole = {
                  enabled = true;
                  localIP = "192.168.1.10";
                };
                vpn = {
                  enabled = true;
                  wireguardAddresses = "10.0.0.2/32";
                };
                searxng = {
                  enabled = true;
                  vpn.enabled = true;
                };
                streamproxy = {
                  enabled = true;
                  entries.example.url = "home.example.org";
                };
              };
          }
        ]
        ++ modules;
    };
  };

  # Visible options below `opts` as { path; o; text; }, into submodules also
  # behind attrsOf / listOf / nullOr (`*` for entries). Internal and invisible
  # options are skipped whole, read-only ones too with `skipReadOnly`.
  visibleOptions = {skipReadOnly ? false}: let
    walk = path: o:
      if lib.isOption o
      then
        lib.optionals (!(o.internal or false) && (o.visible or true) != false && !(skipReadOnly && (o.readOnly or false))) (
          [
            {
              path = lib.concatStringsSep "." path;
              inherit o;
              text = descriptionText o;
            }
          ]
          ++ sub path (o.type or null)
        )
      else if builtins.isAttrs o
      then lib.concatMap (k: walk (path ++ [k]) o.${k}) (lib.filter (k: !(lib.hasPrefix "_" k)) (lib.attrNames o))
      else [];
    sub = path: t:
      if t == null
      then []
      else if t.name == "submodule"
      then walk path (t.getSubOptions [])
      else if t.name == "nullOr"
      then sub path t.nestedTypes.elemType
      else if lib.elem t.name ["attrsOf" "lazyAttrsOf" "listOf"]
      then sub (path ++ ["*"]) t.nestedTypes.elemType
      else [];
  in
    walk;
}
