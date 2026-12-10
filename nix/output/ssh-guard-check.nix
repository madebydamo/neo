# Checks core.ssh.access (nix/modules/core/ssh-guard.nix + ssh-guard.sh):
# 1. NixOS evaluation: firewall rules, openFirewall, assertions, exposure report.
# 2. Watchdog script: fail-open on boot, locking when VPN is up, debounce on
#    transient failures, reopening when VPN is down, recovery, and `both` mode.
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

  evalMode = extra: (e.evalNeo {modules = [extra];}).config;
  failedAssertions = cfg:
    map (a: a.message) (lib.filter (a: !a.assertion) cfg.assertions);

  cfgAll = evalMode {};
  cfgNetbird = evalMode {
    neo.core.ssh.access = "netbird";
    neo.services.netbird.enabled = true;
  };
  cfgTailscale = evalMode {
    neo.core.ssh.access = "tailscale";
    neo.services.tailscale.enabled = true;
  };
  cfgBoth = evalMode {
    neo.core.ssh.access = "both";
    neo.services.netbird.enabled = true;
    neo.services.tailscale.enabled = true;
    neo.services.tailscale.acceptDns = false;
  };
  cfgNetbirdMissing = evalMode {
    neo.core.ssh.access = "netbird";
  };
  cfgTailscaleMissing = evalMode {
    neo.core.ssh.access = "tailscale";
  };
  cfgBothMissingOne = evalMode {
    neo.core.ssh.access = "both";
    neo.services.netbird.enabled = true;
  };

  sshPortsOf = cfg: lib.filter (p: p.id == "ssh") cfg.neo.exposure.report.ports;

  evalProblems =
    lib.optional (!cfgAll.services.openssh.openFirewall)
    "default mode should keep services.openssh.openFirewall = true"
    ++ lib.optional (cfgAll.systemd.timers ? neo-ssh-guard)
    "default mode should not define neo-ssh-guard timer"
    ++ lib.optional (failedAssertions cfgNetbird != [])
    "netbird mode assertions failed: ${lib.concatStringsSep "; " (failedAssertions cfgNetbird)}"
    ++ lib.optional cfgNetbird.services.openssh.openFirewall
    "netbird mode should set services.openssh.openFirewall = false"
    ++ lib.optional (!(lib.elem 22 (cfgNetbird.networking.firewall.interfaces.wt0.allowedTCPPorts or [])))
    "netbird mode should allow port 22 on wt0"
    ++ lib.optional (lib.elem 22 cfgNetbird.networking.firewall.allowedTCPPorts)
    "netbird mode should not open port 22 globally"
    ++ lib.optional (cfgNetbird.neo.exposure.report.undescribed != [])
    "netbird mode has undescribed ports: ${lib.concatStringsSep ", " cfgNetbird.neo.exposure.report.undescribed}"
    ++ lib.optional (map (p: p.interface) (sshPortsOf cfgNetbird) != ["wt0"])
    "netbird mode exposure should report SSH on wt0 only"
    ++ lib.optional (cfgNetbird.neo.exposure.report.ssh.access != "netbird")
    "netbird mode exposure.report.ssh.access should be netbird"
    ++ lib.optional (!(cfgNetbird.systemd.services ? neo-ssh-guard && cfgNetbird.systemd.timers ? neo-ssh-guard))
    "netbird mode should define neo-ssh-guard service and timer"
    ++ lib.optional (failedAssertions cfgTailscale != [])
    "tailscale mode assertions failed: ${lib.concatStringsSep "; " (failedAssertions cfgTailscale)}"
    ++ lib.optional cfgTailscale.services.openssh.openFirewall
    "tailscale mode should set services.openssh.openFirewall = false"
    ++ lib.optional (!(lib.elem 22 (cfgTailscale.networking.firewall.interfaces.tailscale0.allowedTCPPorts or [])))
    "tailscale mode should allow port 22 on tailscale0"
    ++ lib.optional (map (p: p.interface) (sshPortsOf cfgTailscale) != ["tailscale0"])
    "tailscale mode exposure should report SSH on tailscale0 only"
    ++ lib.optional (failedAssertions cfgBoth != [])
    "both mode assertions failed: ${lib.concatStringsSep "; " (failedAssertions cfgBoth)}"
    ++ lib.optional (lib.sort builtins.lessThan (map (p: p.interface) (sshPortsOf cfgBoth)) != ["tailscale0" "wt0"])
    "both mode exposure should report SSH on tailscale0 and wt0"
    ++ lib.optional (cfgBoth.neo.exposure.report.undescribed != [])
    "both mode has undescribed ports: ${lib.concatStringsSep ", " cfgBoth.neo.exposure.report.undescribed}"
    ++ lib.optional (failedAssertions cfgNetbirdMissing == [])
    "netbird mode without netbird enabled must fail an assertion"
    ++ lib.optional (failedAssertions cfgTailscaleMissing == [])
    "tailscale mode without tailscale enabled must fail an assertion"
    ++ lib.optional (failedAssertions cfgBothMissingOne == [])
    "both mode with tailscale disabled must fail an assertion";
in {
  perSystem = {pkgs, ...}: {
    checks.ssh-guard =
      if evalProblems != []
      then check.problemsCheck pkgs "ssh-guard" "ssh-guard eval ok" evalProblems
      else
        pkgs.runCommand "ssh-guard" {
          nativeBuildInputs = [pkgs.jq pkgs.gnugrep pkgs.coreutils];
        } ''
          set -euo pipefail
          script=${../modules/core/ssh-guard.sh}

          work=$(mktemp -d)
          fakebin="$work/bin"
          fwdir="$work/fw"
          statedir="$work/state"
          metricsdir="$work/metrics"
          mkdir -p "$fakebin" "$fwdir" "$statedir" "$metricsdir"

          # Mock systemctl reading active units from $MOCK_ACTIVE (space-separated).
          cat >"$fakebin/systemctl" <<'EOF'
          #!${pkgs.bash}/bin/bash
          if [ "$1" = "is-active" ]; then
            unit="$3"
            for u in ''${MOCK_ACTIVE:-}; do
              [ "$u" = "$unit" ] && exit 0
            done
            exit 3
          fi
          exit 1
          EOF

          # Mock ip reading interface addresses from $MOCK_IFACES (e.g. "wt0=10.213.0.2/16 tailscale0=100.64.0.5/32").
          cat >"$fakebin/ip" <<'EOF'
          #!${pkgs.bash}/bin/bash
          dev=""
          while [ "$#" -gt 0 ]; do
            if [ "$1" = "dev" ]; then
              dev="$2"
              shift 2
            else
              shift
            fi
          done
          for entry in ''${MOCK_IFACES:-}; do
            k="''${entry%%=*}"
            v="''${entry#*=}"
            if [ "$k" = "$dev" ]; then
              echo "2: $dev    inet $v scope global $dev"
              exit 0
            fi
          done
          exit 1
          EOF

          # Stateful mock iptables / ip6tables tracking chains and rules under $fwdir/<bin>.
          mk_iptables() {
            local name=$1
            cat >"$fakebin/$name" <<EOF
          #!${pkgs.bash}/bin/bash
          set -euo pipefail
          root="$fwdir/$name"
          mkdir -p "\$root"
          [ "\$1" = "-w" ] && shift
          cmd="\$1"; shift
          case "\$cmd" in
            -n)
              # -n -L <chain>
              shift
              chain="\$1"
              [ -f "\$root/\$chain" ]
              ;;
            -N)
              chain="\$1"
              [ ! -f "\$root/\$chain" ]
              : >"\$root/\$chain"
              ;;
            -F)
              chain="\$1"
              [ -f "\$root/\$chain" ]
              : >"\$root/\$chain"
              ;;
            -C)
              chain="\$1"; shift
              rule="\$*"
              [ -f "\$root/\$chain" ] && grep -qxF -- "\$rule" "\$root/\$chain"
              ;;
            -A)
              chain="\$1"; shift
              rule="\$*"
              [ -f "\$root/\$chain" ]
              printf '%s\n' "\$rule" >>"\$root/\$chain"
              ;;
            -I)
              chain="\$1"; shift
              # drop optional position integer
              case "\$1" in [0-9]*) shift ;; esac
              rule="\$*"
              [ -f "\$root/\$chain" ]
              tmp=\$(mktemp)
              printf '%s\n' "\$rule" >"\$tmp"
              cat "\$root/\$chain" >>"\$tmp"
              mv "\$tmp" "\$root/\$chain"
              ;;
            *)
              echo "mock $name: unsupported \$cmd \$*" >&2
              exit 2
              ;;
          esac
          EOF
            chmod +x "$fakebin/$name"
          }
          mk_iptables iptables
          mk_iptables ip6tables

          cat >"$fakebin/netbird" <<'EOF'
          #!${pkgs.bash}/bin/bash
          if [ "''${MOCK_NETBIRD_FAIL:-0}" = "1" ]; then exit 1; fi
          printf '%s\n' "''${MOCK_NETBIRD_JSON:-}"
          EOF

          cat >"$fakebin/tailscale" <<'EOF'
          #!${pkgs.bash}/bin/bash
          if [ "''${MOCK_TAILSCALE_FAIL:-0}" = "1" ]; then exit 1; fi
          printf '%s\n' "''${MOCK_TAILSCALE_JSON:-}"
          EOF

          chmod +x "$fakebin/systemctl" "$fakebin/ip" "$fakebin/netbird" "$fakebin/tailscale"
          export PATH="$fakebin:$PATH"

          reset_env() {
            rm -rf "$fwdir" "$statedir" "$metricsdir"
            mkdir -p "$fwdir/iptables" "$fwdir/ip6tables" "$statedir" "$metricsdir"
            # Simulate firewall.service having created nixos-fw and neo-ssh-fallback (fail-open).
            for b in iptables ip6tables; do
              printf '%s\n' "-j neo-ssh-fallback" >"$fwdir/$b/nixos-fw"
              printf '%s\n' "-p tcp --dport 22 -j nixos-fw-accept" >"$fwdir/$b/neo-ssh-fallback"
            done
          }

          run_guard() {
            NEO_SSH_ACCESS="$1" \
            NEO_SSH_PORTS="22" \
            NEO_NETBIRD_IF="wt0" \
            NEO_NETBIRD_CLI="$fakebin/netbird" \
            NEO_TAILSCALE_IF="tailscale0" \
            NEO_TAILSCALE_CLI="$fakebin/tailscale" \
            NEO_ENABLE_IPV6="1" \
            NEO_STATE_DIR="$statedir" \
            NEO_FAIL_THRESHOLD="2" \
            NEO_METRICS_FILE="$metricsdir/neo-ssh-guard.prom" \
              bash "$script"
          }

          assert_state() {
            local name=$1 want_state=$2 want_rules=$3 want_metric=$4
            local got_state got_v4 got_v6
            got_state=$(cat "$statedir/state")
            got_v4=$(wc -l <"$fwdir/iptables/neo-ssh-fallback")
            got_v6=$(wc -l <"$fwdir/ip6tables/neo-ssh-fallback")
            if [ "$got_state" != "$want_state" ] || [ "$got_v4" != "$want_rules" ] || [ "$got_v6" != "$want_rules" ]; then
              echo "FAIL $name: state=$got_state (want $want_state), v4_rules=$got_v4 v6_rules=$got_v6 (want $want_rules)" >&2
              exit 1
            fi
            if ! grep -qxF "neo_ssh_guard_fallback_open{mode=\"''${want_state#*:}\"} $want_metric" "$metricsdir/neo-ssh-guard.prom"; then
              echo "FAIL $name: unexpected metrics:" >&2
              cat "$metricsdir/neo-ssh-guard.prom" >&2
              exit 1
            fi
            echo "ok   $name"
          }

          NB_UP='{"netbirdIp":"10.213.0.2/16","management":{"connected":true},"signal":{"connected":true}}'
          NB_MGMT_DOWN='{"netbirdIp":"10.213.0.2/16","management":{"connected":false},"signal":{"connected":true}}'
          NB_SIG_DOWN='{"netbirdIp":"10.213.0.2/16","management":{"connected":true},"signal":{"connected":false}}'
          TS_UP='{"BackendState":"Running","Self":{"Online":true},"TailscaleIPs":["100.64.0.5"]}'
          TS_OFFLINE='{"BackendState":"Running","Self":{"Online":false},"TailscaleIPs":["100.64.0.5"]}'

          # 1. Boot fail-open when NetBird is down on first check.
          reset_env
          MOCK_ACTIVE="" MOCK_IFACES="" MOCK_NETBIRD_JSON="" run_guard netbird
          assert_state "boot fail-open when netbird down" "open:netbird" 1 1

          # 2. NetBird comes up -> locks SSH on both IPv4 and IPv6.
          MOCK_ACTIVE="netbird.service" MOCK_IFACES="wt0=10.213.0.2/16" MOCK_NETBIRD_JSON="$NB_UP" run_guard netbird
          assert_state "locks when netbird healthy" "locked:netbird" 0 0

          # 3. Single transient failure (management disconnected) -> stays locked (debounce).
          MOCK_ACTIVE="netbird.service" MOCK_IFACES="wt0=10.213.0.2/16" MOCK_NETBIRD_JSON="$NB_MGMT_DOWN" run_guard netbird
          assert_state "debounces first failure" "locked:netbird" 0 0

          # 4. Second consecutive failure (self-hosted server down, wt0 still has IP) -> opens fallback.
          MOCK_ACTIVE="netbird.service" MOCK_IFACES="wt0=10.213.0.2/16" MOCK_NETBIRD_JSON="$NB_MGMT_DOWN" run_guard netbird
          assert_state "opens fallback after 2nd failure" "open:netbird" 1 1

          # 5. Re-running while still down stays idempotent (1 rule, no duplicates).
          MOCK_ACTIVE="netbird.service" MOCK_IFACES="wt0=10.213.0.2/16" MOCK_NETBIRD_JSON="$NB_SIG_DOWN" run_guard netbird
          assert_state "open fallback stays idempotent" "open:netbird" 1 1

          # 6. NetBird recovers -> re-locks immediately.
          MOCK_ACTIVE="netbird.service" MOCK_IFACES="wt0=10.213.0.2/16" MOCK_NETBIRD_JSON="$NB_UP" run_guard netbird
          assert_state "re-locks on recovery" "locked:netbird" 0 0

          # 7. Mode switch (netbird -> tailscale) while Tailscale is offline -> opens immediately.
          MOCK_ACTIVE="tailscaled.service" MOCK_IFACES="tailscale0=100.64.0.5/32" MOCK_TAILSCALE_JSON="$TS_OFFLINE" run_guard tailscale
          assert_state "mode switch opens immediately if new vpn down" "open:tailscale" 1 1

          # 8. Tailscale comes online -> locks.
          MOCK_ACTIVE="tailscaled.service" MOCK_IFACES="tailscale0=100.64.0.5/32" MOCK_TAILSCALE_JSON="$TS_UP" run_guard tailscale
          assert_state "locks when tailscale healthy" "locked:tailscale" 0 0

          # 9. Both mode: NetBird down, Tailscale up -> stays locked.
          reset_env
          MOCK_ACTIVE="tailscaled.service" MOCK_IFACES="tailscale0=100.64.0.5/32" MOCK_NETBIRD_JSON="$NB_MGMT_DOWN" MOCK_TAILSCALE_JSON="$TS_UP" run_guard both
          assert_state "both mode locks if tailscale up" "locked:both" 0 0

          # 10. Both mode: both down (1st debounced, 2nd opens).
          MOCK_ACTIVE="netbird.service tailscaled.service" MOCK_IFACES="wt0=10.213.0.2/16 tailscale0=100.64.0.5/32" MOCK_NETBIRD_JSON="$NB_MGMT_DOWN" MOCK_TAILSCALE_JSON="$TS_OFFLINE" run_guard both
          assert_state "both mode debounces 1st failure" "locked:both" 0 0
          MOCK_ACTIVE="netbird.service tailscaled.service" MOCK_IFACES="wt0=10.213.0.2/16 tailscale0=100.64.0.5/32" MOCK_NETBIRD_JSON="$NB_MGMT_DOWN" MOCK_TAILSCALE_JSON="$TS_OFFLINE" run_guard both
          assert_state "both mode opens when both down" "open:both" 1 1

          touch "$out"
        '';
  };
}
