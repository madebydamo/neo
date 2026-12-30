# Shared policy for every OCI container unit. Containers snapshot host DNS at start, so
# neo-host-dns makes boot wait up to 90 s for a nameserver and the Tailscale/NetBird resolvconf
# key when that client owns DNS (not on the NetBird server host, whose client connects late).
# If the key does not register in time, containers start with current host DNS and record a
# fallback marker; neo-host-dns-refresh watches for the key to appear later and restarts only
# those active containers so they pick up private DNS.
# Docker swaps loopback nameservers of host-network containers for 8.8.8.8: they get --dns.
{lib, ...}: let
  # Plain nixpkgs lib in the check below, so not lib.neo.
  inherit ((import ../../lib/dns.nix {inherit lib;}).libExtensions.dns.neo) netbirdDnsActive;
  # Polled by neo-host-dns.service and container ExecStartPre. Tests set the NEO_* variables.
  waitBody = builtins.readFile ./host-dns-wait.sh;
  refreshBody = builtins.readFile ./host-dns-refresh.sh;

  mkWaitApp = pkgs:
    pkgs.writeShellApplication {
      name = "neo-host-dns-wait";
      runtimeInputs = [pkgs.coreutils pkgs.gnugrep pkgs.util-linux];
      text = waitBody;
    };

  mkRefreshApp = pkgs: systemdPkg:
    pkgs.writeShellApplication {
      name = "neo-host-dns-refresh";
      runtimeInputs = [pkgs.coreutils pkgs.gnugrep pkgs.util-linux systemdPkg];
      text = refreshBody;
    };

  nixosModule = {
    config,
    lib,
    pkgs,
    ...
  }: let
    ts = config.neo.services.tailscale;
    # accept-dns is what installs the host nameservers (MagicDNS).
    waitForTailscale = ts.enabled && ts.acceptDns;
    netbirdDns = netbirdDnsActive config;
    rawNetbirdResolver = config.services.netbird.clients.default.dns-resolver.address or null;
    netbirdResolver =
      if rawNetbirdResolver != null && rawNetbirdResolver != ""
      then rawNetbirdResolver
      else "127.0.0.153";
    # Only one of them may own host DNS (asserted in the netbird service).
    waitForNetbird =
      netbirdDns
      && !(config.neo.services.netbird-server.enabled or false);
    waitFor =
      ["network-online.target"]
      ++ lib.optional waitForTailscale "tailscale-up.service"
      ++ lib.optional waitForNetbird "netbird.service";
    key =
      if waitForTailscale
      then "/run/resolvconf/keys/tailscale"
      else if waitForNetbird
      then "/run/resolvconf/keys/wt0"
      else "";
    expectedNs =
      if waitForTailscale
      then "100.100.100.100"
      else if waitForNetbird
      then netbirdResolver
      else "";
    waitApp = mkWaitApp pkgs;
    refreshApp = mkRefreshApp pkgs config.systemd.package;
    # Container ExecStartPre: neo-host-dns.service already waited up to 90 s on boot,
    # so containers check only for any working nameserver and record a fallback marker
    # when the private DNS key is still missing (no second 90 s delay).
    containerWaitScript = pkgs.writeShellScript "neo-host-dns-wait-container" ''
      export NEO_RESOLVCONF_KEY=${lib.escapeShellArg key}
      export NEO_EXPECTED_NAMESERVER=${lib.escapeShellArg expectedNs}
      export NEO_KEY_DEADLINE_SEC=0
      exec ${lib.getExe waitApp} "$@"
    '';
    hasPrivateDnsKey = key != "";
  in {
    # Pass NetBird's loopback resolver to --network=host containers so Docker
    # does not strip 127.0.0.153 and substitute 8.8.8.8 / 8.8.4.4.
    options.virtualisation.oci-containers.containers = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule (sub: {
        config.extraOptions = lib.mkIf (netbirdDns && lib.elem "host" sub.config.networks) [
          "--dns=${netbirdResolver}"
        ];
      }));
    };

    # Edge-triggered watch: if Tailscale or NetBird registers its DNS key after
    # containers already started in fallback mode, restart only those containers.
    config.systemd.paths = lib.mkIf hasPrivateDnsKey {
      neo-host-dns-refresh = {
        description = "Watch for late private DNS registration to refresh fallback containers";
        wantedBy = ["multi-user.target"];
        before = ["neo-host-dns.service"];
        pathConfig = {
          PathChanged = [key "/etc/resolv.conf"];
          Unit = "neo-host-dns-refresh.service";
        };
      };
    };

    config.systemd.services = lib.mkMerge [
      {
        neo-host-dns = {
          description = "Wait until host DNS is installed for containers";
          wantedBy = ["multi-user.target"];
          after = waitFor;
          wants = waitFor;
          environment = {
            NEO_RESOLVCONF_KEY = key;
            NEO_EXPECTED_NAMESERVER = expectedNs;
          };
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
            TimeoutStartSec = "infinity";
            ExecStart = lib.getExe waitApp;
          };
        };
      }
      (lib.mkIf hasPrivateDnsKey {
        neo-host-dns-refresh = {
          description = "Restart containers started before private DNS registered";
          environment = {
            NEO_RESOLVCONF_KEY = key;
            NEO_EXPECTED_NAMESERVER = expectedNs;
          };
          unitConfig = {
            # Resolvconf / DHCP can fire several edge events during boot; never disable the path watcher.
            StartLimitIntervalSec = 0;
          };
          serviceConfig = {
            Type = "oneshot";
            TimeoutStartSec = "300";
            ExecStart = lib.getExe refreshApp;
          };
        };
      })
      # serviceName follows the OCI backend (docker-jellyfin, podman-…).
      # ExecStartPre runs on every start, including a later restart.
      (lib.mapAttrs' (
          _: container:
            lib.nameValuePair container.serviceName {
              after = ["neo-host-dns.service"];
              wants = ["neo-host-dns.service"];
              serviceConfig = {
                ExecStartPre = ["${containerWaitScript} ${container.serviceName}.service"];
                # docker stop sends SIGTERM; exit 143 is a clean stop, other crashes still restart.
                SuccessExitStatus = "143";
              };
            }
        )
        config.virtualisation.oci-containers.containers)
    ];
  };
in {
  flake.modules.nixos.container-host-dns = nixosModule;

  perSystem = {
    pkgs,
    lib,
    ...
  }: let
    waitScript = lib.getExe (mkWaitApp pkgs);
    refreshScript = lib.getExe (mkRefreshApp pkgs pkgs.systemd);
    emptyResolv = pkgs.writeText "resolv-empty" ''
      # Generated by resolvconf
      options edns0
    '';
    magicResolv = pkgs.writeText "resolv-magic" ''
      search duck-squeaker.ts.net
      nameserver 100.100.100.100
      options edns0
    '';
    dhcpResolv = pkgs.writeText "resolv-dhcp" ''
      nameserver 192.168.178.1
      options edns0
    '';
    netbirdResolv = pkgs.writeText "resolv-netbird" ''
      search netbird.selfhosted
      nameserver 127.0.0.153
      options edns0
    '';
    tailscaleResolv = pkgs.writeText "resolv-tailscale" ''
      nameserver 100.100.100.100
      nameserver fd7a:115c:a1e0::53
      options edns0
    '';

    # Minimal NixOS eval helper: container units must wait for host DNS and
    # host-network containers must keep NetBird's loopback resolver.
    evalWith = extraConfig:
      import (pkgs.path + "/nixos/lib/eval-config.nix") {
        system = "x86_64-linux";
        modules = [
          nixosModule
          {
            options.neo.services = {
              tailscale = lib.mkOption {
                type = lib.types.submodule {
                  options = {
                    enabled = lib.mkEnableOption "tailscale";
                    acceptDns = lib.mkOption {
                      type = lib.types.bool;
                      default = true;
                    };
                  };
                };
                default = {};
              };
              netbird = lib.mkOption {
                type = lib.types.submodule {
                  options = {
                    enabled = lib.mkEnableOption "netbird";
                    acceptDns = lib.mkOption {
                      type = lib.types.bool;
                      default = true;
                    };
                  };
                };
                default = {};
              };
              netbird-server = lib.mkOption {
                type = lib.types.submodule {
                  options.enabled = lib.mkEnableOption "netbird-server";
                };
                default = {};
              };
            };

            config = {
              boot.isContainer = true;
              fileSystems."/" = {
                device = "x";
                fsType = "ext4";
              };
              system.stateVersion = "24.11";
              documentation.enable = false;
              virtualisation.docker.enable = true;
              virtualisation.oci-containers.backend = "docker";
              virtualisation.oci-containers.containers = {
                jellyfin = {
                  image = "jellyfin:test";
                  networks = ["host"];
                };
                filebrowser = {
                  image = "filebrowser:test";
                  networks = ["app-filebrowser"];
                };
              };
            };
          }
          extraConfig
        ];
      };

    evalTs = evalWith {
      neo.services.tailscale.enabled = true;
      neo.services.tailscale.acceptDns = true;
    };
    evalNb = evalWith {
      neo.services.netbird.enabled = true;
      neo.services.netbird.acceptDns = true;
    };
    evalNbServer = evalWith {
      neo.services.netbird.enabled = true;
      neo.services.netbird.acceptDns = true;
      neo.services.netbird-server.enabled = true;
    };
    evalNbNoDns = evalWith {
      neo.services.netbird.enabled = true;
      neo.services.netbird.acceptDns = false;
    };

    jellyfin = evalTs.config.systemd.services.docker-jellyfin;
    filebrowserWants = evalTs.config.systemd.services.docker-filebrowser.wants or [];
    tsEnv = evalTs.config.systemd.services.neo-host-dns.environment or {};
    jellyfinPre = lib.concatStringsSep " " (map toString (jellyfin.serviceConfig.ExecStartPre or []));
    orderingOk =
      lib.elem "neo-host-dns.service" (jellyfin.after or [])
      && lib.elem "neo-host-dns.service" filebrowserWants
      && (tsEnv.NEO_RESOLVCONF_KEY or "") == "/run/resolvconf/keys/tailscale"
      && (tsEnv.NEO_EXPECTED_NAMESERVER or "") == "100.100.100.100"
      && lib.hasInfix "neo-host-dns-wait" jellyfinPre
      && lib.hasInfix "docker-jellyfin.service" jellyfinPre;
    # SIGTERM from docker stop must not leave the unit failed.
    stopOk = (jellyfin.serviceConfig.SuccessExitStatus or "") == "143";

    hasHostDns = e: name:
      lib.elem "--dns=127.0.0.153" (e.config.virtualisation.oci-containers.containers.${name}.extraOptions or []);
    nbEnv = evalNb.config.systemd.services.neo-host-dns.environment or {};
    nbServerEnv = evalNbServer.config.systemd.services.neo-host-dns.environment or {};
    nbNoDnsEnv = evalNbNoDns.config.systemd.services.neo-host-dns.environment or {};
    nbHostDnsOk =
      # Tailscale uses 100.100.100.100 (non-loopback): no --dns override.
      !(hasHostDns evalTs "jellyfin")
      && !(hasHostDns evalTs "filebrowser")
      # NetBird client: wait on wt0, and host-network containers get --dns=127.0.0.153.
      && (nbEnv.NEO_RESOLVCONF_KEY or "") == "/run/resolvconf/keys/wt0"
      && (nbEnv.NEO_EXPECTED_NAMESERVER or "") == "127.0.0.153"
      && hasHostDns evalNb "jellyfin"
      && !(hasHostDns evalNb "filebrowser")
      && lib.hasInfix "--dns=127.0.0.153" (evalNb.config.systemd.services.docker-jellyfin.script or "")
      # NetBird client + server: skip wt0 wait (deadlock), still pass --dns=127.0.0.153.
      && (nbServerEnv.NEO_RESOLVCONF_KEY or "x") == ""
      && hasHostDns evalNbServer "jellyfin"
      && !(hasHostDns evalNbServer "filebrowser")
      # NetBird with acceptDns off: no wt0 wait, no --dns override.
      && (nbNoDnsEnv.NEO_RESOLVCONF_KEY or "x") == ""
      && !(hasHostDns evalNbNoDns "jellyfin");

    tsPath = evalTs.config.systemd.paths.neo-host-dns-refresh or null;
    nbPath = evalNb.config.systemd.paths.neo-host-dns-refresh or null;
    refreshUnitsOk =
      tsPath
      != null
      && lib.elem "/run/resolvconf/keys/tailscale" (tsPath.pathConfig.PathChanged or [])
      && lib.elem "/etc/resolv.conf" (tsPath.pathConfig.PathChanged or [])
      && !(tsPath.pathConfig ? PathExists)
      && (evalTs.config.systemd.services ? neo-host-dns-refresh)
      && (evalTs.config.systemd.services.neo-host-dns-refresh.unitConfig.StartLimitIntervalSec or null) == 0
      && nbPath != null
      && lib.elem "/run/resolvconf/keys/wt0" (nbPath.pathConfig.PathChanged or [])
      && (evalNb.config.systemd.services ? neo-host-dns-refresh)
      # netbird-server host and acceptDns=false must NOT install the refresh watcher.
      && !(evalNbServer.config.systemd.paths ? neo-host-dns-refresh)
      && !(evalNbServer.config.systemd.services ? neo-host-dns-refresh)
      && !(evalNbNoDns.config.systemd.paths ? neo-host-dns-refresh)
      && !(evalNbNoDns.config.systemd.services ? neo-host-dns-refresh);
  in {
    checks.container-host-dns = pkgs.runCommand "container-host-dns" {} ''
      set -euo pipefail
      ${lib.optionalString (!orderingOk) ''
        echo "FAIL container units must wait for neo-host-dns, and tailscale accept-dns must be required" >&2
        echo "jellyfin after: ${lib.concatStringsSep " " (jellyfin.after or [])}" >&2
        exit 1
      ''}
      ${lib.optionalString (!stopOk) ''
        echo "FAIL docker stop (SIGTERM, exit 143) must be a successful container stop" >&2
        echo "SuccessExitStatus: ${toString (jellyfin.serviceConfig.SuccessExitStatus or "")}" >&2
        exit 1
      ''}
      ${lib.optionalString (!nbHostDnsOk) ''
        echo "FAIL host-network containers must pass --dns=127.0.0.153 when NetBird acceptDns is on (also with netbird-server)" >&2
        exit 1
      ''}
      ${lib.optionalString (!refreshUnitsOk) ''
        echo "FAIL neo-host-dns-refresh path/service units misconfigured" >&2
        exit 1
      ''}
      fail=0
      tmp=$(mktemp -d)
      fb="$tmp/fallback"
      lock="$tmp/fallback.lock"
      try() {
        name=$1
        expect=$2
        shift 2
        echo "=== $name ==="
        set +e
        env \
          NEO_RESOLVCONF_KEY="$tmp/key" \
          NEO_FALLBACK_DIR="$fb" \
          NEO_FALLBACK_LOCK="$lock" \
          NEO_RESOLV_SETTLE_SEC=0 \
          NEO_MAX_WAIT_SEC=0 \
          "$@" \
          ${waitScript}
        rc=$?
        set -e
        rm -f "$tmp/key"
        if [ "$expect" = ok ] && [ "$rc" -ne 0 ]; then
          echo "FAIL $name: expected success, got $rc" >&2
          fail=1
        elif [ "$expect" = fail ] && [ "$rc" -eq 0 ]; then
          echo "FAIL $name: expected failure" >&2
          fail=1
        fi
      }

      # The file Docker copied into long-running Jellyfin: options, no nameserver.
      # No key: only a nameserver is needed. NEO_RESOLVCONF_KEY= clears the
      # path that try() sets.
      try empty fail NEO_RESOLVCONF_KEY= NEO_RESOLV_CONF=${emptyResolv}
      try magic ok NEO_RESOLVCONF_KEY= NEO_RESOLV_CONF=${magicResolv}
      try tailscale-not-registered fail \
        NEO_KEY_DEADLINE_SEC=0 NEO_RESOLV_CONF=${emptyResolv}
      # A nameserver that arrived before tailscale is not MagicDNS yet.
      # After the deadline, containers still get that current host file.
      try tailscale-deadline ok \
        NEO_KEY_DEADLINE_SEC=0 NEO_RESOLV_CONF=${dhcpResolv}
      touch "$tmp/key"
      try tailscale-registered ok \
        NEO_EXPECTED_NAMESERVER=100.100.100.100 NEO_RESOLV_CONF=${tailscaleResolv}
      touch "$tmp/key"
      try netbird-registered ok \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 NEO_RESOLV_CONF=${netbirdResolv}

      echo "=== fallback marker written when container starts without key ==="
      rm -rf "$fb"
      env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_KEY_DEADLINE_SEC=0 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${dhcpResolv} \
        ${waitScript} docker-swag.service
      if [ ! -f "$fb/docker-swag.service" ]; then
        echo "FAIL expected fallback marker for docker-swag.service" >&2
        fail=1
      fi

      echo "=== key exists with non-standard NS settles without writing a fallback marker ==="
      touch "$tmp/key"
      env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_KEY_DEADLINE_SEC=0 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${dhcpResolv} \
        ${waitScript} docker-tinyauth.service
      if [ -e "$fb/docker-tinyauth.service" ]; then
        echo "FAIL settled key must not leave a fallback marker" >&2
        fail=1
      fi

      echo "=== stale marker cleared when container starts with key + expected NS ==="
      : > "$fb/docker-tinyauth.service"
      env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_KEY_DEADLINE_SEC=0 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${netbirdResolv} \
        ${waitScript} docker-tinyauth.service
      if [ -e "$fb/docker-tinyauth.service" ]; then
        echo "FAIL stale marker should have been removed once key + expected NS ready" >&2
        fail=1
      fi
      rm -f "$tmp/key"

      # Mock systemctl to test host-dns-refresh.sh thoroughly.
      log="$tmp/systemctl.log"
      mock_sc="$tmp/mock-systemctl"
      cat > "$mock_sc" <<'MOCK'
      #!${pkgs.bash}/bin/bash
      set -euo pipefail
      cmd="$1"
      shift
      if [ "$cmd" = "is-active" ]; then
        case "$1" in
          docker-swag.service) echo "active"; exit 0 ;;
          docker-app.service) echo "activating"; exit 3 ;;
          docker-fail.service) echo "active"; exit 0 ;;
          docker-stopped.service) echo "inactive"; exit 3 ;;
          *) echo "inactive"; exit 3 ;;
        esac
      elif [ "$cmd" = "restart" ]; then
        printf '%s\n' "$*" >> "$MOCK_LOG"
        if [[ "$*" == *"docker-fail.service"* ]]; then
          exit 1
        fi
        exit 0
      fi
      exit 1
      MOCK
      chmod +x "$mock_sc"

      echo "=== refresh: key missing leaves markers untouched and restarts nothing ==="
      rm -rf "$fb" "$log"
      mkdir -p "$fb"
      : > "$fb/docker-swag.service"
      : > "$fb/docker-app.service"
      : > "$fb/docker-fail.service"
      : > "$fb/docker-stopped.service"
      : > "$fb/not-a-unit.txt"
      MOCK_LOG="$log" env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${netbirdResolv} \
        NEO_SYSTEMCTL_BIN="$mock_sc" \
        ${refreshScript}
      if [ ! -f "$fb/docker-swag.service" ] || [ -e "$log" ]; then
        echo "FAIL refresh ran while key was missing" >&2
        fail=1
      fi

      echo "=== refresh: key present restarts active + activating only, ignores inactive, tolerates one failure ==="
      touch "$tmp/key"
      MOCK_LOG="$log" env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${netbirdResolv} \
        NEO_SYSTEMCTL_BIN="$mock_sc" \
        ${refreshScript}
      if [ -n "$(ls -A "$fb")" ]; then
        echo "FAIL fallback dir not cleared: $(ls -A "$fb")" >&2
        fail=1
      fi
      for want in "--no-block docker-swag.service" "--no-block docker-app.service" "--no-block docker-fail.service"; do
        if ! grep -Fxq -- "$want" "$log"; then
          echo "FAIL expected restart call: $want (log: $(cat "$log"))" >&2
          fail=1
        fi
      done
      if grep -q "docker-stopped.service" "$log" || grep -q "not-a-unit" "$log"; then
        echo "FAIL unexpected restart call in log: $(cat "$log")" >&2
        fail=1
      fi

      echo "=== refresh: second run with empty fallback dir restarts nothing ==="
      rm -f "$log"
      MOCK_LOG="$log" env \
        NEO_RESOLVCONF_KEY="$tmp/key" \
        NEO_EXPECTED_NAMESERVER=127.0.0.153 \
        NEO_RESOLV_SETTLE_SEC=0 \
        NEO_FALLBACK_DIR="$fb" \
        NEO_FALLBACK_LOCK="$lock" \
        NEO_RESOLV_CONF=${netbirdResolv} \
        NEO_SYSTEMCTL_BIN="$mock_sc" \
        ${refreshScript}
      if [ -e "$log" ]; then
        echo "FAIL second refresh should be a no-op, got: $(cat "$log")" >&2
        fail=1
      fi

      rm -rf "$tmp"
      if [ "$fail" -ne 0 ]; then
        exit 1
      fi
      touch "$out"
    '';
  };
}
