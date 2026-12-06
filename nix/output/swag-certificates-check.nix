# SWAG's start-up resets nginx files to stock, but must never delete the
# certificates: /config/etc/letsencrypt (certbot account, renewals) and
# /config/keys. A lost certificate means a new one at the next start, and
# Let's Encrypt rate limits can then leave every app without HTTPS.
# Every `rm` in docker-swag's preStart may only touch nginx/ or www/.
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
  cfg = (e.allEnabled {}).eval.config;
  appdata = cfg.neo.services.swag.appdata;
  allowed = map (d: "${appdata}/${d}/") ["nginx" "www"];
  rmLines = lib.filter (l: builtins.match "(.*[;&|[:space:]])?rm[[:space:]].*" l != null) (lib.splitString "\n" cfg.systemd.services.docker-swag.preStart);
  tokens = l: lib.filter (t: lib.isString t && t != "") (builtins.split "[[:space:]]+" l);
  badTarget = t: lib.hasPrefix appdata t && !lib.any (a: lib.hasPrefix a t) allowed;
  problems =
    map (l: "docker-swag preStart deletes outside nginx/ and www/: ${lib.trim l}")
    (lib.filter (l: lib.any badTarget (tokens l) || lib.hasInfix "letsencrypt" l || lib.hasInfix "/keys" l) rmLines);
in {
  perSystem = {pkgs, ...}: {
    checks.swag-keeps-certificates = check.problemsCheck pkgs "swag-keeps-certificates" "${toString (lib.length rmLines)} rm lines, none touch the certificates" problems;
  };
}
