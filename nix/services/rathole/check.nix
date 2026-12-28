{
  config,
  inputs,
  ...
}: let
  neoFlake = config.flake;
in {
  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    e = import ../../output/_eval.nix {inherit inputs lib neoFlake;};
    check = import ../../output/_check.nix {inherit lib;};

    eval = rathole: let
      cfg =
        (e.evalNeo {
          modules = [
            {
              neo.services.rathole = {enabled = true;} // rathole;
            }
          ];
        }).config;
      templates = lib.filterAttrs (n: _: lib.hasPrefix "rathole" n) cfg.neo.core.secrets.templates;
    in {
      units = lib.filter (lib.hasPrefix "rathole") (lib.attrNames cfg.systemd.services);
      listed = cfg.neo.services.rathole.systemdUnits;
      targetWants = cfg.systemd.targets.neo-rathole.wants;
      templates = lib.attrNames templates;
      restarts = lib.mapAttrs (_: t: t.restartUnits) templates;
      toml = lib.mapAttrs (_: t: fromTOML t.content) templates;
      credential = lib.mapAttrs (_: u: u.serviceConfig.LoadCredential) (lib.filterAttrs (n: _: lib.hasPrefix "rathole" n) cfg.systemd.services);
      warnings = lib.filter (lib.hasInfix "services.rathole") cfg.warnings;
      failed = map (a: a.message) (lib.filter (a: !a.assertion && lib.hasInfix "rathole" a.message) cfg.assertions);
    };
    fails = text: r: lib.any (lib.hasInfix text) (eval r).failed;

    edge = n: {
      remoteAddr = "edge${toString n}.example.com";
      name = "home";
      token = "token${toString n}";
    };
    single = eval (edge 1 // {extraServices.ssh.localAddr = "127.0.0.1:2222";});
    two = eval {
      servers = {
        edge1 = edge 1;
        edge2 =
          edge 2
          // {
            port = 2333;
            extraServices.ssh.localAddr = "127.0.0.1:2222";
          };
        old = edge 3 // {enabled = false;};
      };
    };
    both = eval (edge 1 // {servers.edge2 = edge 2;});
    taken = eval (edge 1 // {servers.default = edge 2;});
    offOnly = eval (edge 1 // {servers.old = edge 2 // {enabled = false;};});
    certOnly = eval {servers.edge1 = edge 1 // {certificateOnly = true;};};
    services = r: name: r.toml.${name}.client.services;
  in {
    checks.rathole-tunnels = check.casesCheck pkgs "rathole-tunnels" {
      single-keeps-its-unit = single.units == ["rathole"] && single.listed == ["rathole"] && single.templates == ["rathole-client.toml"];
      single-config =
        single.toml."rathole-client.toml".client
        == {
          remote_addr = "edge1.example.com:2223";
          services = {
            home_http = {
              token = "token1";
              local_addr = "127.0.0.1:80";
            };
            home_https = {
              token = "token1";
              local_addr = "127.0.0.1:8443";
            };
            home_ssh = {
              token = "token1";
              local_addr = "127.0.0.1:2222";
            };
          };
        };
      single-passes = single.failed == [];
      one-unit-per-enabled-server = two.units == ["rathole-edge1" "rathole-edge2"] && two.listed == two.units;
      target-wants-every-tunnel = two.targetWants == ["rathole-edge1.service" "rathole-edge2.service"];
      own-config-per-server =
        two.toml."rathole-edge1.toml".client.remote_addr
        == "edge1.example.com:2223"
        && two.toml."rathole-edge2.toml".client.remote_addr == "edge2.example.com:2333"
        && (services two "rathole-edge1.toml").home_http.token == "token1"
        && (services two "rathole-edge2.toml").home_http.token == "token2"
        && !((services two "rathole-edge1.toml") ? home_ssh)
        && (services two "rathole-edge2.toml") ? home_ssh;
      credential-per-server = lib.hasSuffix "/rathole-edge2.toml" two.credential.rathole-edge2;
      restarts-only-its-unit = two.restarts."rathole-edge2.toml" == ["rathole-edge2.service"];
      two-pass = two.failed == [];
      single-joins-the-servers = both.units == ["rathole-default" "rathole-edge2"] && both.failed == [];
      named-default-wins = taken.units == ["rathole-default"] && (services taken "rathole-default.toml").home_http.token == "token2" && taken.warnings != [];
      disabled-servers-keep-single-unit = offOnly.units == ["rathole"];
      certificate-only-drops-https = lib.attrNames (services certOnly "rathole-edge1.toml") == ["home_http"];
      certificate-only-needs-private-names = lib.any (lib.hasInfix "certificateOnly") certOnly.failed;
      needs-a-server = fails "add a tunnel server" {};
      needs-a-token = fails "servers.edge1: set token" {servers.edge1 = edge 1 // {token = "";};};
      single-needs-a-name = fails "rathole: set name" (edge 1 // {name = null;});
      rejects-the-same-tunnel-twice = fails "keep one of them" (edge 1 // {servers.edge1 = edge 1;});
      rejects-odd-names = fails "may only use" {servers."edge.example" = edge 1;};
    };
  };
}
