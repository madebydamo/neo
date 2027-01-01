{...}: {
  flake.modules.nixos.hermes-supervise = {
    config,
    lib,
    pkgs,
    ...
  }: let
    cfg = config.neo.services.hermes;
    supervise = cfg.enabled && cfg.superviseUpdates;
    hermesPkg = config.services.hermes-agent.package;
    dockerManifest = "${config.neo.services.docker-updater.appdata}/last.json";
    systemManifest = "${config.neo.services.system-updater.appdata}/last.json";

    superviseEnv = lib.filterAttrs (_: v: v != null && v != "") {
      HOME = cfg.stateDir;
      HERMES_HOME = "${cfg.stateDir}/.hermes";
      # Same as the gateway (default.nix): users > 0; group chats < 0 and telegramGroups.
      TELEGRAM_ALLOWED_USERS = config.services.hermes-agent.environment.TELEGRAM_ALLOWED_USERS or null;
      TELEGRAM_GROUP_ALLOWED_CHATS = config.services.hermes-agent.environment.TELEGRAM_GROUP_ALLOWED_CHATS or null;
      TELEGRAM_HOME_CHANNEL = config.services.hermes-agent.environment.TELEGRAM_HOME_CHANNEL or null;
    };

    # Secret half: rendered at activation, read through EnvironmentFile=.
    superviseSecretEnv =
      lib.filterAttrs (_: v: v != null && v != "") {
        TELEGRAM_BOT_TOKEN = cfg.telegramBotToken;
        HERMES_GATEWAY_TOKEN = cfg.gatewayToken;
      }
      // lib.neo.mkHermesLlmEnv {
        inherit (cfg.llm) provider apiKey;
      };
    superviseEnvFile = config.neo.core.secrets.templates."hermes-supervise.env".path;

    promptFor = kind: ''
      You are supervising a Neo homeserver ${kind} update. Load skill /neo-update-supervisor and follow it exactly.

      Latest marker (symlink, retargeted at run start): ${
        if kind == "system"
        then systemManifest
        else dockerManifest
      }
      Run history (JSON + matching .log per run): ${
        if kind == "system"
        then config.neo.services.system-updater.appdata
        else config.neo.services.docker-updater.appdata
      }
      If the marker has in_progress=true, the updater did not finish cleanly — treat as failed.
      Updater unit: ${
        if kind == "system"
        then "neo-auto-update.service"
        else "neo-docker-updater.service"
      }

      ${lib.optionalString (kind == "system") ''
        Restarts: `restart_reasons` lists why the new version needs a restart of the server
        (new Linux kernel, Docker still on old settings, a component that asked for one).
        `reboot_scheduled=true` means the server restarts by itself about a minute later:
        say so in one line, it is not a problem. Reasons without a scheduled restart: tell
        the operator to restart when convenient (Settings → Power). `restart_not_applied=true`
        means a restart already happened for the same reasons and did not clear them: that
        is a warning. An empty `restart_reasons` needs no restart, whatever `reboot_pending`
        said in older runs.
      ''}
      Classify the outcome as broken, warning, or clean using systemd state and logs.
      - clean: do not send any message
      - warning (deprecations, migration hints, non-fatal issues): notify via `hermes send --to all`; do not roll anything back
      - broken: notify via `hermes send --to all`
        ${
        if kind == "docker"
        then "- for each broken image, run `sudo neo-docker-rollback --previous --image '<repo:tag>'` then confirm the unit is active; mention the rollback in the notification"
        else "- do NOT roll back the NixOS generation; only report what failed so the operator can fix it"
      }

      Never dump secrets. Keep the notification short and operational.
    '';

    restartChecked = "${config.neo.services.system-updater.appdata}/restart-checked.json";
    restartPrompt = ''
      You are supervising a Neo homeserver after a restart that a system update needed. Load skill /neo-update-supervisor and follow it exactly.

      Run: ${restartChecked} (the history JSON of the update run that needed the restart; its log is the
      file named in `log`, next to it in ${config.neo.services.system-updater.appdata}). The run itself was not
      supervised before the restart when `reboot_scheduled=true`: classify it too (exit code, warnings in its log).
      The update ran in the previous boot (`journalctl -b -1`), this boot is `journalctl -b`.

      `restart_check` was recorded a few minutes after this boot, once it had settled:
      - `booted_expected=false`: the server did not come back on the system the update installed
        (`expected_system` vs `booted_system`), e.g. it booted an older version from the boot menu. Broken.
      - `reasons_left`: restart reasons still open (`reasons_before` were the ones before the restart). A restart
        that did not clear them is a warning; `system` or `kernel` left over is broken.
      - `failed_units`: units failed in this boot. Look at `journalctl -b -u <unit>`; broken unless clearly harmless.
      - `system_state` other than running/degraded: the boot had not finished after 15 minutes. Broken.
      - `ok=true` and a clean run log: clean, no message.
      Classify the outcome as broken, warning, or clean.
      - clean: do not send any message
      - warning or broken: notify via `hermes send --to all`, one line saying the server restarted for the update
        (with the reasons) and what is wrong
      - do NOT roll back the NixOS generation; only report what failed so the operator can fix it

      Never dump secrets. Keep the notification short and operational.
    '';
    restartPromptFile = pkgs.writeText "neo-hermes-supervise-restart-prompt.txt" restartPrompt;

    systemPromptFile = pkgs.writeText "neo-hermes-supervise-system-prompt.txt" (promptFor "system");
    dockerPromptFile = pkgs.writeText "neo-hermes-supervise-docker-prompt.txt" (promptFor "docker");

    noCreditsStatus = 78;

    superviseScript = pkgs.writeShellApplication {
      name = "neo-hermes-supervise";
      runtimeInputs = [pkgs.jq pkgs.systemd pkgs.coreutils pkgs.gnugrep hermesPkg];
      runtimeEnv = {
        RESTART_MARKER = restartChecked;
        SYSTEM_MARKER = systemManifest;
        DOCKER_MARKER = dockerManifest;
        RESTART_PROMPT = restartPromptFile;
        SYSTEM_PROMPT = systemPromptFile;
        DOCKER_PROMPT = dockerPromptFile;
        NO_CREDITS_STATUS = toString noCreditsStatus;
      };
      text = builtins.readFile ./supervise.sh;
    };

    # Restart covers transient gateway/model failures after switch (and ExecStart
    # overlays that only replace the supervise binary). StartLimitBurst bounds it.
    superviseUnit = {
      description,
      updater,
      kind,
      extraPath ? [],
    }: {
      inherit description;
      # hermes-agent: switch often restarts it; order + Wants so we do not race a dead gateway.
      after = ["network-online.target" updater "hermes-agent.service"];
      wants = ["network-online.target" "hermes-agent.service"];
      path = [pkgs.jq pkgs.systemd pkgs.sudo] ++ extraPath ++ [hermesPkg];
      environment = superviseEnv;
      # [Unit] keys: systemd ignores StartLimitIntervalSec under [Service].
      unitConfig = {
        StartLimitBurst = 8;
        StartLimitIntervalSec = 600;
      };
      serviceConfig = {
        Type = "oneshot";
        User = "hermes";
        Group = "hermes";
        WorkingDirectory = "${cfg.stateDir}/workspace";
        TimeoutStartSec = "15min";
        Restart = "on-failure";
        RestartSec = "20";
        RestartPreventExitStatus = noCreditsStatus;
        ExecStart = "${lib.getExe superviseScript} ${kind}";
        EnvironmentFile = superviseEnvFile;
      };
    };

    # The same unit on success and failure: it classifies either outcome.
    hookOn = updaterEnabled: unit:
      lib.mkIf updaterEnabled {
        onSuccess = lib.mkAfter [unit];
        onFailure = lib.mkAfter [unit];
      };
    systemUpdaterOn = config.neo.services.system-updater.enabled or false;
  in {
    config = lib.mkIf supervise {
      environment.systemPackages = [superviseScript];

      neo.core.secrets.templates."hermes-supervise.env".env = superviseSecretEnv;

      systemd.services.neo-hermes-supervise-system-update = superviseUnit {
        description = "Hermes supervision of neo-auto-update";
        updater = "neo-auto-update.service";
        kind = "system";
      };

      # After the boot an update restarted into (neo-auto-update-verify).
      systemd.services.neo-hermes-supervise-after-restart = superviseUnit {
        description = "Hermes supervision after a restart an update needed";
        updater = "neo-auto-update-verify.service";
        kind = "restart";
      };

      systemd.services.neo-hermes-supervise-docker-update = superviseUnit {
        description = "Hermes supervision of neo-docker-updater";
        updater = "neo-docker-updater.service";
        kind = "docker";
        extraPath = [pkgs.docker];
      };

      systemd.services.neo-auto-update = hookOn systemUpdaterOn "neo-hermes-supervise-system-update.service";
      systemd.services.neo-auto-update-verify = hookOn systemUpdaterOn "neo-hermes-supervise-after-restart.service";
      systemd.services.neo-docker-updater = hookOn (config.neo.services.docker-updater.enabled or false) "neo-hermes-supervise-docker-update.service";
    };
  };
}
