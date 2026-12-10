use anyhow::{bail, Result};
use toml_edit::DocumentMut;

use crate::commands::activate::{run_activate_steps, ActivateSteps};
use crate::utils::command::{run_nix, run_write_flake};
use crate::utils::generation::GenerationMode;
use crate::utils::ops::{resolve_suffix, OpStatus, OperationKind, OperationLog};
use crate::utils::profile::resolve_template;
use crate::utils::template;

/// Flake input identifier (`neo`, `nixpkgs`, `plugin-foo`, …): no leading `-` or `.`
/// so it can never be parsed as an option by `nix flake update` or `neo update`.
pub fn flake_input_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    let rest = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    (1..=128).contains(&name.len())
        && chars
            .next()
            .is_some_and(|c| c != '-' && c != '.' && rest(c))
        && chars.all(rest)
}

#[derive(Debug, Default)]
pub struct UpdateOptions<'a> {
    pub update_suffix: Option<&'a str>,
    pub inputs: &'a [String],
    pub activate: bool,
}

fn normalize_inputs(inputs: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::with_capacity(inputs.len());
    for raw in inputs {
        let name = raw.trim();
        if !flake_input_name_ok(name) {
            bail!("invalid flake input name: {raw:?}");
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    Ok(out)
}

/// Only refresh template files when updating everything or when `neo` itself is selected.
fn should_refresh_template(inputs: &[String]) -> bool {
    inputs.is_empty() || inputs.iter().any(|i| i == "neo")
}

fn flake_update_args(inputs: &[String]) -> Vec<&str> {
    let mut args = Vec::with_capacity(2 + inputs.len());
    args.push("flake");
    args.push("update");
    for input in inputs {
        args.push(input.as_str());
    }
    args
}

pub fn update(
    config_path: &str,
    config: &DocumentMut,
    profile: &str,
    dry_run: bool,
    nix_cmd: &str,
    sudo_cmd: &str,
    opts: &UpdateOptions<'_>,
) -> Result<()> {
    let inputs = normalize_inputs(opts.inputs)?;
    let refresh_template = should_refresh_template(&inputs);

    if dry_run {
        if inputs.is_empty() {
            println!(
                "DRY-RUN: nix flake update in {} (profile={})",
                config_path, profile
            );
        } else {
            println!(
                "DRY-RUN: nix flake update {} in {} (profile={})",
                inputs.join(" "),
                config_path,
                profile
            );
        }
        if refresh_template {
            println!("DRY-RUN: would roll back the files the last template provided and apply the current template");
        } else {
            println!("DRY-RUN: would skip template refresh (neo not selected)");
        }
        println!("DRY-RUN: would nix run .#neo -- migrate (from updated input)");
        if opts.activate {
            println!("DRY-RUN: would activate the updated configuration");
        }
        return Ok(());
    }

    let suffix = resolve_suffix(opts.update_suffix, "NEO_UPDATE_SUFFIX");
    let op = if opts.activate {
        OperationLog::new(OperationKind::Update, &suffix)
            .with_extra(serde_json::json!({ "activate": true }))
    } else {
        OperationLog::new(OperationKind::Update, &suffix)
    };
    op.write_state(OpStatus::InProgress, "starting", None, None);
    let _tee = op.capture_stdio();

    if refresh_template {
        let template = resolve_template(config, profile);
        let report = op.step("flake init", || {
            template::install(config_path, &template, nix_cmd)
        })?;
        report.print();
        template::stage(config_path, &report)?;
    } else {
        println!("Skipping template refresh (neo not selected).");
    }

    op.step("write-flake", || run_write_flake(config_path, nix_cmd))?;
    let update_args = flake_update_args(&inputs);
    op.step("flake update", || {
        run_nix(config_path, nix_cmd, &update_args)
    })?;
    op.step("migrate", || {
        run_nix(config_path, nix_cmd, &["run", ".#neo", "--", "migrate"])
    })?;

    if opts.activate {
        println!(
            "Flake updated and migrated in {}; starting activation…",
            config_path
        );
        run_activate_steps(
            &ActivateSteps {
                config_path,
                nix_cmd,
                sudo_cmd,
                suffix: &suffix,
                mode: GenerationMode::Switch,
                skip_cert_check: false,
                write_flake_phase: "post-update-write-flake",
            },
            &op,
        )?;
    } else {
        op.write_state(OpStatus::Success, "complete", None, None);
        println!("Flake updated and migrated in {}", config_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flake_input_validation() {
        for ok in [
            "neo",
            "nixpkgs",
            "flake-parts",
            "plugin-portrait_dev",
            "plugin0",
            "a.b",
            "_x",
        ] {
            assert!(flake_input_name_ok(ok), "expected valid: {ok}");
        }
        for bad in [
            "",
            "-v",
            "--override-input",
            ".hidden",
            "../etc",
            "a b",
            "neo;rm",
            "neo/sub",
        ] {
            assert!(!flake_input_name_ok(bad), "expected invalid: {bad}");
        }
    }

    #[test]
    fn normalize_dedups_and_rejects_bad() {
        let got = normalize_inputs(&[
            "neo".into(),
            "nixpkgs".into(),
            "neo".into(),
            "plugin-foo".into(),
        ])
        .unwrap();
        assert_eq!(got, vec!["neo", "nixpkgs", "plugin-foo"]);
        assert!(normalize_inputs(&["--flag".into()]).is_err());
    }

    #[test]
    fn template_refresh_runs_for_all_or_when_neo_selected() {
        assert!(should_refresh_template(&[]));
        assert!(should_refresh_template(&["neo".into()]));
        assert!(should_refresh_template(&["plugin-a".into(), "neo".into()]));
        assert!(!should_refresh_template(&["nixpkgs".into()]));
        assert!(!should_refresh_template(&["plugin-a".into()]));
    }

    #[test]
    fn update_args_pass_selected_inputs_only() {
        assert_eq!(flake_update_args(&[]), vec!["flake", "update"]);
        assert_eq!(
            flake_update_args(&["neo".into(), "plugin-a".into()]),
            vec!["flake", "update", "neo", "plugin-a"]
        );
    }
}
