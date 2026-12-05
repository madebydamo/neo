# neo-cert-name compares 15 minutes of each probe: the two jobs are separate scrapes, so their last samples disagree at a restart.
{lib, ...}: let
  src = builtins.readFile ./_grafana.nix;
  expr = ''min_over_time(probe_success{job="uptime-tls"}[15m]) == 1 unless on (host, target) max_over_time(probe_success{job="uptime"}[15m]) == 1'';
  ok = lib.hasInfix expr src;
in {
  perSystem = {pkgs, ...}: {
    checks.cert-name-window = pkgs.runCommand "cert-name-window" {} ''
      ${lib.optionalString (!ok) ''
        echo "neo-cert-name must compare 15m of uptime-tls (min) against 15m of uptime (max)" >&2
        exit 1
      ''}
      touch "$out"
    '';
  };
}
