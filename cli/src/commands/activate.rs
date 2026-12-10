use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::utils::command::{
    env_or, execute_command, format_command, get_current_branch, git_cmd, has_staged_changes,
    root_command, run_nix, run_write_flake, status_code, TOPLEVEL_ATTR,
};
use crate::utils::generation::{
    record_generation_in_commit, release_safe_mode, restart_required, GenerationMode,
};
use crate::utils::ops::OpStatus;
use crate::utils::ops::{resolve_suffix, OperationKind, OperationLog};
use crate::utils::swag_stage::{self, CertStageError};

const SYSTEM_PROFILE: &str = "/nix/var/nix/profiles/system";
const REBUILD_UNIT: &str = "nixos-rebuild-switch-to-configuration";

pub(crate) struct ActivateSteps<'a> {
    pub config_path: &'a str,
    pub nix_cmd: &'a str,
    pub sudo_cmd: &'a str,
    pub suffix: &'a str,
    pub mode: GenerationMode,
    pub skip_cert_check: bool,
    pub write_flake_phase: &'a str,
}

pub fn activate(
    config_path: &str,
    dry_run: bool,
    nix_cmd: &str,
    sudo_cmd: &str,
    activation_suffix: Option<&str>,
    mode: GenerationMode,
    skip_cert_check: bool,
) -> Result<()> {
    let mode_s = mode.as_str();
    if dry_run {
        println!(
            "DRY-RUN: activate mode={mode_s} skip_cert_check={skip_cert_check} (write-flake + single toplevel build + SWAG cert staging + git activation branch + nix-env --set + switch-to-configuration {mode_s}; exit 0 or 4 treated as success)"
        );
        return Ok(());
    }

    let suffix = resolve_suffix(activation_suffix, "NEO_ACTIVATION_SUFFIX");
    let op = OperationLog::new(OperationKind::Activation, &suffix)
        .with_extra(serde_json::json!({ "activation_mode": mode_s }));
    op.write_state(OpStatus::InProgress, "starting", None, None);
    let _tee = op.capture_stdio();

    run_activate_steps(
        &ActivateSteps {
            config_path,
            nix_cmd,
            sudo_cmd,
            suffix: &suffix,
            mode,
            skip_cert_check,
            write_flake_phase: "write-flake",
        },
        &op,
    )
}

pub(crate) fn run_activate_steps(steps: &ActivateSteps<'_>, op: &OperationLog) -> Result<()> {
    let ActivateSteps {
        config_path,
        nix_cmd,
        sudo_cmd,
        suffix,
        mode,
        skip_cert_check,
        write_flake_phase,
    } = *steps;

    op.step(write_flake_phase, || run_write_flake(config_path, nix_cmd))?;
    if write_flake_phase == "write-flake" {
        op.write_state(OpStatus::InProgress, "write-flake-done", None, None);
    }

    op.step("toplevel-build", || {
        run_nix(config_path, nix_cmd, &["build", TOPLEVEL_ATTR])
    })?;
    let toplevel = resolve_built_toplevel(config_path)?;
    op.write_state(OpStatus::InProgress, "toplevel-built", None, None);

    let (mode, release_change) = release_safe_mode(mode, &toplevel);
    let mode_s = mode.as_str();
    if let Some((old, new)) = &release_change {
        println!(
            "New NixOS release ({old} → {new}): installing it as the boot default instead of a live switch. It runs after the next restart of the server."
        );
    }

    if skip_cert_check {
        println!("Skipping SWAG certificate pre-flight (--skip-cert-check / NEO_SKIP_CERT_CHECK).");
        op.write_state(OpStatus::InProgress, "cert-staged", None, None);
    } else {
        op.write_state(OpStatus::InProgress, "cert-staging", None, None);
        if let Err(e) = swag_stage::stage_for_toplevel(&toplevel) {
            if let Some(cert_err) = e.downcast_ref::<CertStageError>() {
                eprintln!("\n{cert_err}");
                op.write_state_extra(
                    OpStatus::Failed,
                    "cert-failed",
                    Some(&cert_err.summary),
                    None,
                    Some(serde_json::json!({
                        "cert_error": cert_err,
                        "can_skip_cert_check": true,
                    })),
                );
            } else {
                let msg = format!("SWAG certificate pre-flight failed: {e:#}");
                eprintln!("\n{msg}");
                op.write_state_extra(
                    OpStatus::Failed,
                    "cert-failed",
                    Some(&msg),
                    None,
                    Some(serde_json::json!({
                        "can_skip_cert_check": true,
                    })),
                );
            }
            return Err(e);
        }
        op.write_state(OpStatus::InProgress, "cert-staged", None, None);
    }

    let branch = prepare_activation_branch(config_path, op, suffix)?;
    let activation_branch = branch.name.as_str();
    let has_changes = branch.has_changes;

    op.write_state(
        OpStatus::InProgress,
        "pre-rebuild",
        None,
        Some(activation_branch),
    );
    clear_stale_rebuild_unit(config_path, sudo_cmd);

    let mut set_profile = set_profile_command(&toplevel, sudo_cmd);
    set_profile.current_dir(config_path);
    if let Err(e) = execute_command(&mut set_profile) {
        op.write_state(
            OpStatus::Failed,
            "rebuild-failed",
            Some(&format!("{e:#}")),
            Some(activation_branch),
        );
        return Err(e);
    }

    let mut switch_cmd = switch_to_configuration_command(
        &toplevel,
        mode,
        sudo_cmd,
        Path::new("/run/systemd/system").is_dir(),
    );
    switch_cmd.current_dir(config_path);
    let code = status_code(&mut switch_cmd)?;

    // Exit 4: the switch succeeded with warnings (common for user session reloads on switch).
    let warnings = code == 4;
    if code != 0 && !warnings {
        println!(
            "switch-to-configuration failed (non-zero exit {}). Keeping {} branch+checkout (check 'systemctl --failed' and logs).",
            code, activation_branch
        );
        op.write_state(
            OpStatus::Failed,
            "rebuild-failed",
            Some(&format!("exit code {}", code)),
            None,
        );
        anyhow::bail!(
            "switching to the new system failed with exit code {code}; its output is above ({})",
            format_command(&switch_cmd)
        );
    }
    if warnings {
        match mode {
            GenerationMode::Switch => {
                crate::say_warn!(
                    "switch-to-configuration exited 4 (success with warnings). The switch succeeded and the new generation is active. This is common for user session reloads (dbus-broker), non-critical service restarts, etc. Treating as success for activation tracking."
                );
            }
            GenerationMode::Boot => {
                crate::say_warn!(
                    "switch-to-configuration exited 4 (success with warnings). Boot default was set; reboot to run the new generation. Treating as success for activation tracking."
                );
            }
        }
    }
    let phase = if warnings {
        "completed-with-warnings"
    } else {
        "completed"
    };
    // reboot_pending: the new system needs a restart to take full effect (boot
    // mode, new kernel, Docker on old settings, a raised restart trigger;
    // nix/modules/core/restart.nix). Never restarts by itself.
    let restart = restart_required();
    let reboot_pending = restart.required || mode == GenerationMode::Boot;
    op.write_state_extra(
        OpStatus::Success,
        phase,
        None,
        Some(activation_branch),
        Some(serde_json::json!({
            "activation_mode": mode_s,
            "reboot_pending": reboot_pending,
            "restart_reasons": restart.reasons,
        })),
    );
    record_gen_after_activate(config_path, activation_branch, has_changes);
    match mode {
        GenerationMode::Switch => {
            println!(
                "Activated using branch {}{}",
                activation_branch,
                if warnings {
                    " (exit code 4 / warnings)"
                } else {
                    ""
                }
            );
            if restart.required {
                println!("This update needs a restart of the server to take full effect:");
                for r in &restart.reasons {
                    println!("  - {}", r.text);
                }
            }
        }
        GenerationMode::Boot => {
            println!(
                "Boot default set using branch {}{}; reboot to run the new generation",
                activation_branch,
                if warnings {
                    " (exit code 4 / warnings)"
                } else {
                    ""
                },
            );
        }
    }
    Ok(())
}

fn resolve_built_toplevel(config_path: &str) -> Result<PathBuf> {
    let result_link = Path::new(config_path).join("result");
    let toplevel = std::fs::canonicalize(&result_link)
        .with_context(|| format!("resolve built system toplevel ({})", result_link.display()))?;
    let stc = toplevel.join("bin/switch-to-configuration");
    if !stc.exists() {
        bail!(
            "built system toplevel is missing bin/switch-to-configuration ({})",
            toplevel.display()
        );
    }
    Ok(toplevel)
}

fn set_profile_command(toplevel: &Path, sudo_cmd: &str) -> Command {
    let mut cmd = root_command("nix-env", sudo_cmd, false);
    cmd.args(["-p", SYSTEM_PROFILE, "--set"]).arg(toplevel);
    cmd
}

/// Activate an already-built system closure directly (matching `nixos-rebuild-ng`'s
/// `systemd-run` unit name and env vars, without re-evaluating the flake).
fn switch_to_configuration_command(
    toplevel: &Path,
    mode: GenerationMode,
    sudo_cmd: &str,
    use_systemd_run: bool,
) -> Command {
    let stc = toplevel.join("bin/switch-to-configuration");
    if !use_systemd_run {
        let profile_stc = format!("{SYSTEM_PROFILE}/bin/switch-to-configuration");
        let mut cmd = root_command(&profile_stc, sudo_cmd, false);
        cmd.arg(mode.as_str());
        return cmd;
    }

    let mut cmd = root_command("systemd-run", sudo_cmd, false);
    if let Ok(locale) = std::env::var("LOCALE_ARCHIVE") {
        if !locale.is_empty() {
            cmd.args(["-E", &format!("LOCALE_ARCHIVE={locale}")]);
        }
    }
    let install_bootloader = env_or("NIXOS_INSTALL_BOOTLOADER", "0");
    cmd.args([
        "-E",
        &format!("NIXOS_INSTALL_BOOTLOADER={install_bootloader}"),
    ]);
    if let Ok(no_check) = std::env::var("NIXOS_NO_CHECK") {
        if !no_check.is_empty() {
            cmd.args(["-E", &format!("NIXOS_NO_CHECK={no_check}")]);
        }
    }
    cmd.args([
        "--collect",
        "--no-ask-password",
        "--pipe",
        "--quiet",
        "--service-type=exec",
        &format!("--unit={REBUILD_UNIT}"),
        "--wait",
    ]);
    cmd.arg(stc).arg(mode.as_str());
    cmd
}

struct ActivationBranch {
    name: String,
    has_changes: bool,
}

/// Commit the working tree (when it changed) directly on the new activation branch.
fn prepare_activation_branch(
    config_path: &str,
    op: &OperationLog,
    suffix: &str,
) -> Result<ActivationBranch> {
    let orig_branch = get_current_branch(config_path).unwrap_or_else(|_| "master".to_string());
    op.step("git-add", || git_cmd(config_path, &["add", "."]))?;
    let name = format!("activation_{suffix}");
    let has_changes = has_staged_changes(config_path)?;

    if let Err(e) = git_cmd(config_path, &["switch", "-C", &name]) {
        let _ = git_cmd(config_path, &["switch", &orig_branch]);
        op.write_state(
            OpStatus::Failed,
            "branch-failed",
            Some(&format!("{e:#}")),
            None,
        );
        return Err(e);
    }
    op.write_state(OpStatus::InProgress, "branches-created", None, Some(&name));

    if has_changes {
        op.step("activation-commit", || {
            git_cmd(
                config_path,
                &["commit", "-m", &format!("Activation: {name}")],
            )
        })?;
    }
    Ok(ActivationBranch { name, has_changes })
}

/// Best-effort clear of a leftover switch transient unit; stdio silenced so "Unit … not loaded" stays out of the activation log.
fn clear_stale_rebuild_unit(config_path: &str, sudo_cmd: &str) {
    let rebuild_unit = format!("{REBUILD_UNIT}.service");
    let unit_loaded = root_command("systemctl", sudo_cmd, false)
        .current_dir(config_path)
        .args(["show", "-p", "LoadState", "--value", &rebuild_unit])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "loaded");
    if unit_loaded {
        for action in ["reset-failed", "stop"] {
            let _ = root_command("systemctl", sudo_cmd, false)
                .current_dir(config_path)
                .args([action, &rebuild_unit])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Put the generation number in the activation commit message; with no activation commit (clean tree) add an empty one.
fn record_gen_after_activate(
    config_path: &str,
    activation_branch: &str,
    has_activation_commit: bool,
) {
    match record_generation_in_commit(config_path, activation_branch, has_activation_commit) {
        Ok(gen) => {
            println!(
                "Recorded generation {} on {} commit for {}",
                gen,
                if has_activation_commit {
                    "amended"
                } else {
                    "empty"
                },
                activation_branch
            );
        }
        Err(e) => {
            crate::say_warn_err!("could not record generation in commit: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::command::argv;
    use crate::utils::fsutil::TempDir;

    #[test]
    fn set_profile_sets_system_profile_to_built_toplevel() {
        let cmd = set_profile_command(Path::new("/nix/store/abc-nixos-system"), "sudo");
        let args = argv(&cmd);
        assert!(args.ends_with(&[
            "nix-env".to_string(),
            "-p".to_string(),
            SYSTEM_PROFILE.to_string(),
            "--set".to_string(),
            "/nix/store/abc-nixos-system".to_string(),
        ]));
    }

    #[test]
    fn switch_command_uses_systemd_run_with_monitoring_unit_name() {
        let cmd = switch_to_configuration_command(
            Path::new("/nix/store/abc-nixos-system"),
            GenerationMode::Switch,
            "sudo",
            true,
        );
        let args = argv(&cmd);
        assert!(args.contains(&"systemd-run".to_string()));
        assert!(args.contains(&format!("--unit={REBUILD_UNIT}")));
        assert!(args.contains(&"--wait".to_string()));
        assert!(args.contains(&"--pipe".to_string()));
        assert!(args.ends_with(&[
            "/nix/store/abc-nixos-system/bin/switch-to-configuration".to_string(),
            "switch".to_string(),
        ]));
    }

    #[test]
    fn switch_command_falls_back_without_systemd() {
        let cmd = switch_to_configuration_command(
            Path::new("/nix/store/abc-nixos-system"),
            GenerationMode::Boot,
            "sudo",
            false,
        );
        let args = argv(&cmd);
        assert!(!args.contains(&"systemd-run".to_string()));
        assert!(args.ends_with(&[
            format!("{SYSTEM_PROFILE}/bin/switch-to-configuration"),
            "boot".to_string(),
        ]));
    }

    #[test]
    fn resolve_built_toplevel_checks_switch_to_configuration() {
        let dir = TempDir::new("neo-activate-toplevel").unwrap();
        let target = dir.path().join("sys");
        std::fs::create_dir_all(target.join("bin")).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("result")).unwrap();

        let err = resolve_built_toplevel(&dir.path().to_string_lossy()).unwrap_err();
        assert!(err.to_string().contains("switch-to-configuration"), "{err}");

        std::fs::write(target.join("bin/switch-to-configuration"), "#!/bin/sh\n").unwrap();
        let got = resolve_built_toplevel(&dir.path().to_string_lossy()).unwrap();
        assert_eq!(got, std::fs::canonicalize(&target).unwrap());
    }
}
