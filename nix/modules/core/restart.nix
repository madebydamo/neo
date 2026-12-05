# Changes only a server restart applies (docs/design/restart-required.md, restart-required.sh).
# Core trigger history (raise `level`, never lower it, add a line):
#   1  initial level
{...}: {
  flake.modules.nixos.core-restart = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.core.restart;
    manifest = pkgs.writeText "neo-restart.json" (builtins.toJSON {
      triggers = lib.mapAttrs (_: t: {inherit (t) level reason onEnable;}) cfg.triggers;
    });
    baseline = "/run/neo/restart-baseline.json";
    restartRequired = pkgs.writeShellScriptBin "neo-restart-required" ''
      PATH=${lib.makeBinPath [pkgs.coreutils pkgs.diffutils pkgs.gnugrep pkgs.jq pkgs.systemd]}:$PATH
      exec ${pkgs.bash}/bin/bash ${./restart-required.sh} "$@"
    '';
  in {
    options.neo.core.restart.triggers = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule {
        options = {
          level = lib.mkOption {
            type = lib.types.ints.unsigned;
            description = "Raise by one for a change that needs a restart of the server on machines running this component.";
          };
          reason = lib.mkOption {
            type = lib.types.str;
            description = "One plain sentence: what the restart applies. Shown in the web UI, the updater log and Hermes' report.";
          };
          onEnable = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Also restart when the component is switched on (it needs something only a boot sets up).";
          };
        };
      });
      default = {};
      internal = true;
      visible = false;
      description = "Restart triggers of core, services and plugin instances; see nix/modules/core/restart.nix.";
    };

    config = {
      neo.core.restart.triggers.core = {
        level = 1;
        reason = "Neo core changed in a way that needs a restart.";
      };

      assertions =
        lib.mapAttrsToList (id: t: {
          assertion = builtins.match "[a-z][a-z0-9-]*(:[a-z0-9-]+)?" id != null && t.reason != "";
          message = "neo.core.restart.triggers.${id}: the id must be lowercase (letters, digits, -) and the reason must not be empty.";
        })
        cfg.triggers;

      system.systemBuilderCommands = ''
        ln -s ${manifest} $out/neo-restart.json
      '';

      # The level each trigger had when it started in this boot.
      system.activationScripts.neo-restart-baseline = {
        deps = [];
        text = ''
          mkdir -p /run/neo
          ${lib.getExe pkgs.jq} -n \
            --slurpfile new ${manifest} \
            --argjson base "$(cat ${baseline} 2>/dev/null || echo null)" \
            -f ${./restart-baseline.jq} > ${baseline}.tmp 2>/dev/null \
            && mv ${baseline}.tmp ${baseline} \
            || { echo "neo-restart-baseline: could not record restart levels" >&2; rm -f ${baseline}.tmp; }
        '';
      };
      environment.systemPackages = [restartRequired];
    };
  };
}
