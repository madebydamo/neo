# tailscale-split-dns is Before=dnsmasq: a synchronous restart of dnsmasq from that oneshot deadlocks
# (dnsmasq waits on After=tailscale-split-dns). Cold boot hides it because dnsmasq is still inactive.
{
  config,
  inputs,
  lib,
  ...
}: let
  e = import ../../output/_eval.nix {
    inherit inputs lib;
    neoFlake = config.flake;
  };
  eval = e.evalNeo {
    modules = [
      {
        neo.services.tailscale.enabled = true;
        neo.services.tailscale.splitDns = true;
        neo.services.swag.domain = "example.test";
      }
    ];
  };

  unit = eval.config.systemd.services.tailscale-split-dns;
  dnsmasq = eval.config.systemd.services.dnsmasq;
  # The unit runs split-dns.sh (writeShellApplication); its dnsmasq calls are checked there.
  runsScript = lib.hasInfix "-tailscale-split-dns/bin/tailscale-split-dns" (unit.script or "");
  script = builtins.readFile ./split-dns.sh;
  systemctlLines = lib.filter (line: line != "") (map (line: let
    trimmed = lib.trim line;
  in
    if
      !(lib.hasPrefix "#" trimmed)
      && lib.hasInfix "systemctl" trimmed
      && lib.hasInfix "dnsmasq" trimmed
    then trimmed
    else "") (lib.splitString "\n" script));
  allowed = [
    "if systemctl is-active --quiet dnsmasq.service; then"
    "systemctl --no-block try-restart dnsmasq.service"
  ];
  systemctlOk = runsScript && systemctlLines == allowed;
  beforeOk = lib.elem "dnsmasq.service" (unit.before or []);
  dnsmasqAfterOk = lib.elem "tailscale-split-dns.service" (dnsmasq.after or []);
  timeout = toString (unit.serviceConfig.TimeoutStartSec or "");
  timeoutOk = timeout == "1min";

  problems =
    lib.optional (!systemctlOk) "tailscale-split-dns must queue a non-blocking try-restart of dnsmasq\nsystemctl lines:\n${lib.concatStringsSep "\n" systemctlLines}"
    ++ lib.optional (!beforeOk) "tailscale-split-dns must stay Before=dnsmasq.service so boot writes the zone first"
    ++ lib.optional (!dnsmasqAfterOk) "dnsmasq must stay After=tailscale-split-dns.service"
    ++ lib.optional (!timeoutOk) "tailscale-split-dns TimeoutStartSec must be 1min (oneshot default is infinity)\nactual: ${timeout}";
in {
  perSystem = {pkgs, ...}: {
    checks.tailscale-split-dns-restart = (import ../../output/_check.nix {inherit lib;}).problemsCheck pkgs "tailscale-split-dns-restart" "ok" problems;
  };
}
