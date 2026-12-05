# Every port open to the outside (NixOS firewall, per-interface rules, Docker
# ports not bound to loopback) is described by the module that opens it in
# neo.exposure.ports, so the Access page lists all of them with what protects
# them (nix/modules/core/exposure.nix). Checked with every service enabled.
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
  all = e.allEnabled {};
  report = all.eval.config.neo.exposure.report;
  problems = map (p: "${p} is open but no module describes it in neo.exposure.ports") report.undescribed;
in {
  perSystem = {pkgs, ...}: {
    checks.exposure-complete = check.problemsCheck pkgs "exposure-complete" "${toString (lib.length report.ports)} open ports, all described" problems;
  };
}
