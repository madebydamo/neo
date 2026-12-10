//! Start activation / update / generation-switch oneshots and return their monitor.
use std::ffi::OsStr;
use std::process::Command;

use rocket::response::content::RawHtml;

use super::locks::{probe_system_change, Blocked};
use super::ops::monitor::{monitor_fragment, monitor_fragment_titled};
use super::ops::store::{gc_old_ops, running_ops};
use super::util::{alert_html, neo_bin, AlertKind};
use crate::utils::bins;
use crate::utils::command::{get_timestamp, output_checked, sudo_command};
use crate::utils::generation::GenerationMode;
use crate::utils::ops::{OpStatus, OperationKind, OperationLog};

/// Seconds the spawned `neo` waits for the system lock (covers the probe → spawn gap
/// and a just-finishing op); a real conflict is refused by the probe before spawning.
const SPAWNED_LOCK_WAIT: &str = "30";

/// An activation or generation switch is running (config must not move under it).
pub fn is_activation_in_progress() -> bool {
    running_ops([OperationKind::Activation, OperationKind::Generation])
        .iter()
        .any(Option::is_some)
}

pub(crate) fn neo_oneshot_command<S: AsRef<OsStr>>(
    unit: &str,
    options: &[String],
    neo_args: &[S],
) -> Command {
    let mut cmd = sudo_command();
    cmd.args([
        "systemd-run",
        "--collect",
        "--no-ask-password",
        "--no-block",
        "--unit",
        unit,
        "--service-type=oneshot",
    ]);
    cmd.args(options);
    cmd.arg(neo_bin());
    cmd.args(neo_args);
    cmd
}

/// `neo <args…>` as homeserver in a transient unit, so it survives `neo-web` restarts
/// (a generation switch stops neo-web.service).
fn homeserver_oneshot_command(
    unit_leaf: &str,
    neo_args: &[&str],
    env_pairs: &[(&str, &str)],
    description: &str,
) -> Command {
    let mut options: Vec<String> = [
        "--uid=homeserver".to_string(),
        "--gid=homeserver".into(),
        "-E".into(),
        format!("NIX_BINARY_PATH={}", bins::nix()),
        "-E".into(),
        format!("SUDO_BINARY_PATH={}", bins::sudo()),
        "-E".into(),
        format!("NEO_LOCK_WAIT={SPAWNED_LOCK_WAIT}"),
        "-E".into(),
        "PATH=/run/current-system/sw/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into(),
    ]
    .into();
    for (k, v) in env_pairs {
        options.push("-E".into());
        options.push(format!("{k}={v}"));
    }
    options.push("--property".into());
    options.push(format!("Description={description}"));
    neo_oneshot_command(&format!("neo-{unit_leaf}.service"), &options, neo_args)
}

/// The child never started: end the op now, with the reason, instead of letting it
/// look stuck until the trigger grace runs out.
fn fail_if_not_started(op: &OperationLog, mut cmd: Command) {
    if let Err(e) = output_checked(&mut cmd, "systemd-run") {
        op.fail("spawn", &format!("{e:#}"));
    }
}

/// An alert when one of `kinds` runs: its message, with `{id}` for the op id.
fn refuse_if_running<const N: usize>(
    tone: AlertKind,
    kinds: [(OperationKind, &str); N],
) -> Option<RawHtml<String>> {
    let ids = running_ops(kinds.map(|(kind, _)| kind));
    kinds.iter().zip(ids).find_map(|((_, msg), id)| {
        id.map(|id| RawHtml(alert_html(tone, &msg.replace("{id}", &id))))
    })
}

fn trigger_oneshot(
    kind: OperationKind,
    subcommand: &str,
    env_var: &str,
    extra_env: &[(&str, &str)],
) -> RawHtml<String> {
    let ts = get_timestamp();
    let op = OperationLog::new(kind, &ts);
    op.init_for_web_trigger(&ts);
    let suffix = op.suffix();
    let mut env_pairs = vec![(env_var, suffix)];
    env_pairs.extend_from_slice(extra_env);
    fail_if_not_started(
        &op,
        homeserver_oneshot_command(
            &format!("{subcommand}@{suffix}"),
            &[subcommand],
            &env_pairs,
            &format!("Neo one-shot {subcommand} {suffix}"),
        ),
    );
    RawHtml(monitor_fragment(op.id(), None))
}

pub fn trigger_activation() -> Result<RawHtml<String>, Blocked> {
    trigger_activation_with_options(false)
}

pub fn trigger_activation_with_options(skip_cert_check: bool) -> Result<RawHtml<String>, Blocked> {
    gc_old_ops();
    probe_system_change("activation", "Activation")?;
    if let Some(refused) = refuse_if_running(
        AlertKind::Error,
        [
            (
                OperationKind::Activation,
                "Another activation {id} in progress (or auto-update). Wait.",
            ),
            (
                OperationKind::Generation,
                "Generation switch {id} in progress. Wait.",
            ),
        ],
    ) {
        return Ok(refused);
    }
    let extra: &[(&str, &str)] = if skip_cert_check {
        &[("NEO_SKIP_CERT_CHECK", "true")]
    } else {
        &[]
    };
    Ok(trigger_oneshot(
        OperationKind::Activation,
        "activate",
        "NEO_ACTIVATION_SUFFIX",
        extra,
    ))
}

#[derive(Debug, Default, Clone)]
pub struct UpdateTriggerOptions {
    /// Specific flake inputs to update; empty means update all inputs.
    pub inputs: Vec<String>,
    /// Also build and activate the updated configuration in the same run.
    pub activate: bool,
}

fn update_oneshot_args(opts: &UpdateTriggerOptions) -> Vec<String> {
    let mut args = vec!["update".to_string()];
    for input in &opts.inputs {
        args.push("--input".to_string());
        args.push(input.clone());
    }
    if opts.activate {
        args.push("--activate".to_string());
    }
    args
}

pub fn trigger_update() -> Result<RawHtml<String>, Blocked> {
    trigger_update_with_options(&UpdateTriggerOptions::default())
}

pub fn trigger_update_with_options(
    opts: &UpdateTriggerOptions,
) -> Result<RawHtml<String>, Blocked> {
    gc_old_ops();
    let label = if opts.activate {
        "Update & Activate"
    } else {
        "Update"
    };
    probe_system_change("update", label)?;
    if let Some(refused) = refuse_if_running(
        AlertKind::Info,
        [
            (
                OperationKind::Activation,
                "Activation {id} in progress — cannot update",
            ),
            (OperationKind::Update, "Update {id} already in progress"),
            (
                OperationKind::Generation,
                "Generation switch {id} in progress — cannot update",
            ),
        ],
    ) {
        return Ok(refused);
    }
    let ts = get_timestamp();
    let op = if opts.activate {
        OperationLog::new(OperationKind::Update, &ts)
            .with_extra(serde_json::json!({ "activate": true }))
    } else {
        OperationLog::new(OperationKind::Update, &ts)
    };
    op.init_for_web_trigger(&ts);
    let suffix = op.suffix();
    let arg_strings = update_oneshot_args(opts);
    let args: Vec<&str> = arg_strings.iter().map(String::as_str).collect();
    fail_if_not_started(
        &op,
        homeserver_oneshot_command(
            &format!("update@{suffix}"),
            &args,
            &[("NEO_UPDATE_SUFFIX", suffix)],
            &format!("Neo one-shot update {suffix}"),
        ),
    );
    Ok(RawHtml(monitor_fragment_titled(op.id(), Some(label), None)))
}

/// Must not run in the neo-web process: `switch-to-configuration` stops `neo-web.service`.
pub fn trigger_generation_switch(n: u64, mode: GenerationMode) -> Result<RawHtml<String>, Blocked> {
    gc_old_ops();
    probe_system_change("generation", "Generation switch")?;
    if let Some(refused) = refuse_if_running(
        AlertKind::Error,
        [
            (
                OperationKind::Activation,
                "Activation {id} in progress — cannot switch generation",
            ),
            (
                OperationKind::Generation,
                "Generation switch {id} already in progress",
            ),
        ],
    ) {
        return Ok(refused);
    }

    let ts = get_timestamp();
    let mode_s = mode.as_str();
    let suffix = format!("{mode_s}-{n}-{ts}");
    let op = OperationLog::new(OperationKind::Generation, &suffix);
    op.init_for_web_trigger(&ts);
    op.write_state_extra(
        OpStatus::InProgress,
        "triggered",
        None,
        None,
        Some(serde_json::json!({
            "generation": n,
            "mode": mode_s,
        })),
    );

    let n_s = n.to_string();
    fail_if_not_started(
        &op,
        homeserver_oneshot_command(
            &format!("genswitch@{suffix}"),
            &["generation", mode_s, &n_s],
            &[("NEO_GENSWITCH_SUFFIX", op.suffix())],
            &format!("Neo generation {mode_s} {n}"),
        ),
    );

    let what = match mode {
        GenerationMode::Boot => format!("Setting generation {n} as the boot default."),
        GenerationMode::Switch => format!("Switching to generation {n}."),
    };
    Ok(RawHtml(monitor_fragment(
        op.id(),
        Some(&format!(
            "{what} The web UI may restart during the switch; the output reconnects automatically."
        )),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::command::argv;

    #[test]
    fn homeserver_oneshot_command_line() {
        let cmd = homeserver_oneshot_command(
            "activate@20261205-120000",
            &["activate"],
            &[("NEO_ACTIVATION_SUFFIX", "20261205-120000")],
            "Neo one-shot activate 20261205-120000",
        );
        let want: Vec<String> = [
            bins::sudo().as_str(),
            "-n",
            "systemd-run",
            "--collect",
            "--no-ask-password",
            "--no-block",
            "--unit",
            "neo-activate@20261205-120000.service",
            "--service-type=oneshot",
            "--uid=homeserver",
            "--gid=homeserver",
            "-E",
            &format!("NIX_BINARY_PATH={}", bins::nix()),
            "-E",
            &format!("SUDO_BINARY_PATH={}", bins::sudo()),
            "-E",
            "NEO_LOCK_WAIT=30",
            "-E",
            "PATH=/run/current-system/sw/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "-E",
            "NEO_ACTIVATION_SUFFIX=20261205-120000",
            "--property",
            "Description=Neo one-shot activate 20261205-120000",
            &neo_bin(),
            "activate",
        ]
        .map(String::from)
        .into();
        assert_eq!(argv(&cmd), want);
    }

    #[test]
    fn update_oneshot_args_cover_all_selective_and_activate() {
        assert_eq!(
            update_oneshot_args(&UpdateTriggerOptions::default()),
            vec!["update"]
        );
        assert_eq!(
            update_oneshot_args(&UpdateTriggerOptions {
                inputs: vec!["neo".into(), "plugin-foo".into()],
                activate: false,
            }),
            vec!["update", "--input", "neo", "--input", "plugin-foo"]
        );
        assert_eq!(
            update_oneshot_args(&UpdateTriggerOptions {
                inputs: vec![],
                activate: true,
            }),
            vec!["update", "--activate"]
        );
        assert_eq!(
            update_oneshot_args(&UpdateTriggerOptions {
                inputs: vec!["plugin-foo".into()],
                activate: true,
            }),
            vec!["update", "--input", "plugin-foo", "--activate"]
        );
    }
}
