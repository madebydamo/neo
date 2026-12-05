# Setup units (lib.neo.mkSetupService): one attempt per run, retried every retryInterval.
# blocking = false is Type=simple (switch and boot never wait for a retry loop); blocking = true is
# Type=oneshot for units ordered After= it. RemainAfterExit shows success as done; X-Neo-Setup marks it.
{lib, ...}: let
  marker = "X-Neo-Setup";
in {
  libExtensions.setup-service = {
    neo = {
      isSetupService = unit: ((unit.unitConfig or {}).${marker} or null) == "yes";

      mkSetupService = {
        pkgs,
        name,
        description,
        script,
        containers ? [],
        attachTo ? containers,
        after ? [],
        wants ? [],
        requires ? [],
        bindsTo ? [],
        partOf ? [],
        before ? [],
        wantedBy ? [],
        path ? [],
        environment ? {},
        retryInterval ? 60,
        maxAttempts ? null,
        blocking ? false,
        serviceConfig ? {},
        unitConfig ? {},
      }: let
        dockerUnits = cs: map (c: "docker-${c}.service") cs;
        looped = retryInterval != null;
        interval = toString retryInterval;
        # The container unit counts as started before `docker run` created the
        # container: a setup that restarts it then (config changed) races the
        # first run and leaves a stray container. Wait until each one runs.
        waitRunning =
          lib.concatMapStrings (c: ''
            if [ "$(${pkgs.docker}/bin/docker inspect -f '{{.State.Running}}' ${lib.escapeShellArg c} 2>/dev/null)" != true ]; then
              echo "${name}: container ${c} is not running yet" >&2
              exit 1
            fi
          '')
          containers;
        attempt = pkgs.writeShellScript "${name}-attempt" ''
          set -e
          ${waitRunning}
          ${script}
        '';
        giveUp = lib.optionalString (maxAttempts != null) ''
          if [ "$attempt" -ge ${toString maxAttempts} ]; then
            echo "${name}: giving up after $attempt attempts" >&2
            exit 1
          fi
        '';
        runner = ''
          attempt=0
          while :; do
            attempt=$((attempt + 1))
            if ${attempt}; then
              echo "${name}: done"
              exit 0
            fi
            ${giveUp}
            echo "${name}: not ready (attempt $attempt), retry in ${interval}s" >&2
            sleep ${interval}
          done
        '';
      in {
        inherit description path environment before bindsTo partOf;
        after = dockerUnits containers ++ after;
        requires = dockerUnits containers ++ requires;
        inherit wants;
        wantedBy = dockerUnits attachTo ++ wantedBy;
        script =
          if looped
          then runner
          else waitRunning + script;
        unitConfig = {${marker} = "yes";} // unitConfig;
        serviceConfig =
          {
            Type =
              if blocking
              then "oneshot"
              else "simple";
            RemainAfterExit = true;
            Restart =
              if looped && maxAttempts != null
              then "no"
              else "on-failure";
            RestartSec =
              if looped
              then retryInterval
              else 5;
          }
          // serviceConfig;
      };
    };
  };
}
