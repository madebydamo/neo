# Lock SSH to NetBird and/or Tailscale with an automatic fallback that reopens
# the SSH port publicly whenever every selected VPN client is down.
{...}: {
  flake.modules.nixos.ssh-guard = {
    config,
    lib,
    pkgs,
    ...
  }: let
    mode = config.neo.core.ssh.access;
    restricted = mode != "all";
    useNetbird = mode == "netbird" || mode == "both";
    useTailscale = mode == "tailscale" || mode == "both";

    netbirdOn = config.neo.services.netbird.enabled or false;
    tailscaleOn = config.neo.services.tailscale.enabled or false;
    hasNetbirdClient = config.services.netbird.clients ? default;
    netbirdIf =
      if hasNetbirdClient
      then config.services.netbird.clients.default.interface
      else "wt0";
    tailscaleIf = config.services.tailscale.interfaceName;
    sshPorts = config.services.openssh.ports;
    metricsFile = "${config.neo.monitoring.textfileDir}/neo-ssh-guard.prom";

    guardScript = lib.getExe (pkgs.writeShellApplication {
      name = "neo-ssh-guard";
      runtimeInputs = [
        pkgs.coreutils
        pkgs.gnugrep
        pkgs.iproute2
        pkgs.iptables
        pkgs.jq
        pkgs.systemd
      ];
      runtimeEnv = {
        NEO_SSH_ACCESS = mode;
        NEO_SSH_PORTS = lib.concatMapStringsSep " " toString sshPorts;
        NEO_NETBIRD_IF = lib.optionalString useNetbird netbirdIf;
        NEO_NETBIRD_CLI = lib.optionalString (useNetbird && netbirdOn && hasNetbirdClient) (lib.getExe config.services.netbird.clients.default.wrapper);
        NEO_TAILSCALE_IF = lib.optionalString useTailscale tailscaleIf;
        NEO_TAILSCALE_CLI = lib.optionalString (useTailscale && tailscaleOn) (lib.getExe config.services.tailscale.package);
        NEO_ENABLE_IPV6 =
          if config.networking.enableIPv6
          then "1"
          else "0";
        NEO_METRICS_FILE = metricsFile;
      };
      text = builtins.readFile ./ssh-guard.sh;
    });
  in {
    config = lib.mkMerge [
      {
        assertions = [
          {
            assertion = !useNetbird || netbirdOn;
            message = "core.ssh.access = \"${mode}\" needs NetBird (services.netbird.enabled) to be enabled.";
          }
          {
            assertion = !useTailscale || tailscaleOn;
            message = "core.ssh.access = \"${mode}\" needs Tailscale (services.tailscale.enabled) to be enabled.";
          }
          {
            assertion = !restricted || config.networking.firewall.enable;
            message = "core.ssh.access = \"${mode}\" requires the host firewall (networking.firewall.enable) to be enabled.";
          }
          {
            assertion = !restricted || !config.networking.nftables.enable;
            message = "core.ssh.access = \"${mode}\" only supports the default iptables firewall (networking.nftables.enable = false).";
          }
        ];
      }
      (lib.mkIf (!restricted) {
        system.activationScripts.neo-ssh-guard-cleanup = ''
          rm -rf /run/neo-ssh-guard ${lib.escapeShellArg metricsFile}
        '';
      })
      (lib.mkIf restricted {
        # Stop NixOS from opening SSH on every interface; allow it explicitly on
        # the selected VPN interface(s) so both the firewall and neo.exposure see it.
        services.openssh.openFirewall = false;

        networking.firewall = {
          interfaces = lib.mkMerge [
            (lib.mkIf useNetbird {
              ${netbirdIf}.allowedTCPPorts = sshPorts;
            })
            (lib.mkIf useTailscale {
              ${tailscaleIf}.allowedTCPPorts = sshPorts;
            })
          ];

          # Dedicated fallback chain managed by neo-ssh-guard. Starts open on boot
          # or when the configured mode changed, so a VPN outage at boot or switch
          # never locks the operator out; keeps locked across firewall reloads once
          # neo-ssh-guard verified the current mode.
          extraCommands = ''
            ip46tables -N neo-ssh-fallback 2>/dev/null || ip46tables -F neo-ssh-fallback
            ip46tables -D nixos-fw -j neo-ssh-fallback 2>/dev/null || true
            ip46tables -A nixos-fw -j neo-ssh-fallback
            neo_ssh_state=""
            [ -r /run/neo-ssh-guard/state ] && read -r neo_ssh_state </run/neo-ssh-guard/state || true
            if [ "$neo_ssh_state" != "locked:${mode}" ]; then
            ${lib.concatMapStrings (p: ''
                ip46tables -A neo-ssh-fallback -p tcp --dport ${toString p} -j nixos-fw-accept
              '')
              sshPorts}
            fi
          '';

          extraStopCommands = ''
            ip46tables -D nixos-fw -j neo-ssh-fallback 2>/dev/null || true
            ip46tables -F neo-ssh-fallback 2>/dev/null || true
            ip46tables -X neo-ssh-fallback 2>/dev/null || true
          '';
        };

        systemd.services.neo-ssh-guard = {
          description = "Lock SSH to the configured VPN and reopen publicly if it is down";
          after = ["firewall.service"];
          wants = ["firewall.service"];
          serviceConfig = {
            Type = "oneshot";
            ExecStart = guardScript;
          };
        };

        systemd.timers.neo-ssh-guard = {
          description = "Check VPN health for SSH firewall guard";
          wantedBy = ["timers.target"];
          restartTriggers = [guardScript];
          timerConfig = {
            OnBootSec = "15s";
            OnActiveSec = "5s";
            OnUnitActiveSec = "30s";
            AccuracySec = "5s";
          };
        };
      })
    ];
  };
}
