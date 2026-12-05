{...}: {
  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    option = builtins.readFile ./option.nix;
    impl = builtins.readFile ./default.nix;
    gatesHttps = lib.any (l: builtins.match ".*optionalString[[:space:]]+\\(!cfg\\.certificateOnly\\).*" l != null) (lib.splitString "\n" impl);
  in {
    checks.rathole-certificate-only = (import ../../output/_check.nix {inherit lib;}).problemsCheck pkgs "rathole-certificate-only" "ok" (
      lib.optional (!lib.hasInfix "certificateOnly" option) "rathole option.nix must declare certificateOnly"
      ++ lib.optional (!lib.hasInfix "privateHostnameDnsActive" impl) "rathole must gate certificateOnly with privateHostnameDnsActive"
      ++ lib.optional (!gatesHttps) "rathole client TOML must omit _https when certificateOnly is set"
      ++ lib.optional (!lib.hasInfix "_https" impl) "rathole must still define the _https client when certificateOnly is off"
      ++ lib.optional (!lib.hasInfix "_http" impl) "rathole must always define the _http client (Let's Encrypt)"
    );
  };
}
