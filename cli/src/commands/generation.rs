use anyhow::{bail, Context, Result};

use crate::utils::generation::{
    generation_path, list_system_generations, release_safe_mode, switch_system_generation,
    GenerationMode,
};
use crate::utils::ops::{OpStatus, OperationKind, OperationLog};

pub fn generation_list(dry_run: bool, sudo_cmd: &str) -> Result<()> {
    if dry_run {
        println!("DRY-RUN: list system generations");
        return Ok(());
    }
    let list = list_system_generations(sudo_cmd);
    if list.unavailable {
        if let Some(msg) = list.message {
            println!("{msg}");
        } else {
            println!("System profile unavailable.");
        }
        return Ok(());
    }
    for g in &list.generations {
        let marker = if g.is_current { " (current)" } else { "" };
        println!("{:>4}  {}{}  {}", g.number, g.date, marker, g.path);
    }
    Ok(())
}

/// Switch or set the boot default, with web op-state tracking (`NEO_GENSWITCH_SUFFIX`).
pub fn run_generation_op(
    n: u64,
    mode: GenerationMode,
    dry_run: bool,
    sudo_cmd: &str,
) -> Result<()> {
    let (mode, release_change) = release_safe_mode(mode, &generation_path(n));
    let mode_s = mode.as_str();
    if let Some((old, new)) = &release_change {
        println!(
            "Generation {n} runs another NixOS release ({old} → {new}): setting it as the boot default instead of a live switch. It runs after the next restart of the server."
        );
    }
    if dry_run {
        println!("DRY-RUN: generation {mode_s} {n}");
        return Ok(());
    }

    // When triggered from the web UI via systemd-run, track progress under /tmp/neo-activations.
    let op = std::env::var("NEO_GENSWITCH_SUFFIX").ok().map(|suf| {
        OperationLog::new(OperationKind::Generation, &suf)
            .with_extra(serde_json::json!({ "generation": n, "mode": mode_s }))
    });
    let track = |status: OpStatus, phase: &str, err: Option<&str>| {
        if let Some(op) = &op {
            op.write_state(status, phase, err, None);
        }
    };
    track(OpStatus::InProgress, "starting", None);
    let _tee = op.as_ref().and_then(|op| op.capture_stdio());
    track(OpStatus::InProgress, "nix-env-switch-generation", None);

    match switch_system_generation(n, mode, sudo_cmd) {
        Ok(()) => {
            track(OpStatus::Success, "completed", None);
            match mode {
                GenerationMode::Switch => println!("Switched to generation {n}"),
                GenerationMode::Boot => println!("Boot default set to generation {n}"),
            }
            Ok(())
        }
        Err(e) => {
            track(OpStatus::Failed, "switch-failed", Some(&format!("{e:#}")));
            Err(e).with_context(|| format!("generation {mode_s} {n}"))
        }
    }
}

pub fn generation_help() -> Result<()> {
    eprintln!(
        "Usage:\n  neo generation list\n  neo generation switch <N>\n  neo generation boot <N>"
    );
    bail!("missing generation subcommand");
}
