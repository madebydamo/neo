# neo-app-down must ignore uptime-tls and fold local + central probes into one series per (app, host, target).
{lib, ...}: let
  src = builtins.readFile ./_grafana.nix;
  expr = ''max by (app, host, target) (label_replace(1 - probe_success{job="uptime"}, "host", "$1", "app_host", "(.+)"))'';
  ok = lib.hasInfix expr src;
in {
  perSystem = {pkgs, ...}: {
    checks.app-down-dedup = pkgs.runCommand "app-down-dedup" {} ''
      ${lib.optionalString (!ok) ''
        echo "neo-app-down must filter job=uptime and max by (app, host, target)" >&2
        exit 1
      ''}
      touch "$out"
    '';
  };
}
