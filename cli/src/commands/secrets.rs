//! `neo secrets …`: secret settings outside settings.toml (docs/design/secrets.md).
//! The web UI Secrets card runs the same operations (utils/secrets_store.rs).

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

use crate::commands::web::nix::registry::{EXTRACT_LIB, EXTRACT_SECRET_PATHS};
use crate::utils::command::{nix_command, output_checked};
use crate::utils::fsutil::TempDir;
use crate::utils::secrets_store::{Store, IDENTITY_FILE};
use crate::utils::secrets_yaml::{self, Backend};

/// Secret option paths of the config flake at `config_path` ("*" = any attrsOf key).
pub fn secret_paths(config_path: &str, nix_cmd: &str) -> Result<Vec<Vec<String>>> {
    #[derive(serde::Deserialize)]
    struct RawPaths {
        paths: Vec<Vec<String>>,
    }
    let dir = TempDir::new("neo-secret-paths")?;
    fs::write(dir.join(EXTRACT_LIB.0), EXTRACT_LIB.1)?;
    let extractor = dir.join(EXTRACT_SECRET_PATHS.file_name);
    fs::write(&extractor, EXTRACT_SECRET_PATHS.content)?;
    let repo = fs::canonicalize(config_path).with_context(|| format!("resolve {config_path}"))?;
    let expr = secret_paths_expr(&extractor, &repo);
    let out = output_checked(
        nix_command(nix_cmd).args(["eval", "--json", "--impure", "--expr", &expr]),
        "nix eval of secret paths",
    )?;
    let raw: RawPaths =
        serde_json::from_slice(&out.stdout).context("parse secret paths from nix eval")?;
    if raw.paths.is_empty() {
        bail!("no secret settings found in the config flake (evaluation problem?)");
    }
    Ok(raw.paths)
}

fn secret_paths_expr(extractor: &Path, repo: &Path) -> String {
    format!(
        "import {} {{ neoFlake = builtins.getFlake \"git+file://{}\"; }}",
        extractor.display(),
        repo.display()
    )
}

pub fn split(config_path: &str, dry_run: bool, nix_cmd: &str) -> Result<()> {
    let store = Store::new(config_path);
    if let Backend::Sops(p) = store.backend() {
        bail!("{} exists: secrets are already encrypted", p.display());
    }
    let patterns = secret_paths(config_path, nix_cmd)?;
    if dry_run {
        println!(
            "DRY-RUN: would move secret settings into {}",
            secrets_yaml::PLAIN_FILE
        );
        return Ok(());
    }
    let moved = store.split(&patterns)?;
    for p in &moved {
        println!("  {} → {}", p.join("."), secrets_yaml::PLAIN_FILE);
    }
    if moved.is_empty() {
        println!("No secret settings left in settings.toml");
    } else {
        println!("Moved {} secret setting(s); activate to apply", moved.len());
    }
    Ok(())
}

pub fn enable(config_path: &str, dry_run: bool, nix_cmd: &str) -> Result<()> {
    let store = Store::new(config_path);
    let patterns = secret_paths(config_path, nix_cmd)?;
    if dry_run {
        println!(
            "DRY-RUN: would encrypt secrets into {}",
            secrets_yaml::SOPS_FILE
        );
        return Ok(());
    }
    let r = store.enable(&patterns)?;
    println!(
        "Encrypted {} secret(s) for {} recipient(s) into {}",
        r.values,
        r.recipients,
        secrets_yaml::SOPS_FILE
    );
    if r.escrowed {
        println!("Host key escrowed for the admins in {IDENTITY_FILE}");
    } else {
        println!("Host key not escrowed (run on the machine to write {IDENTITY_FILE})");
    }
    println!("Activate to apply.");
    Ok(())
}

pub fn disable(config_path: &str, dry_run: bool) -> Result<()> {
    if dry_run {
        println!(
            "DRY-RUN: would decrypt {} into {}",
            secrets_yaml::SOPS_FILE,
            secrets_yaml::PLAIN_FILE
        );
        return Ok(());
    }
    let n = Store::new(config_path).disable()?;
    println!(
        "Decrypted {n} secret(s) into {}; activate to apply",
        secrets_yaml::PLAIN_FILE
    );
    Ok(())
}

pub fn rekey(config_path: &str, dry_run: bool) -> Result<()> {
    if dry_run {
        println!("DRY-RUN: would re-encrypt {}", secrets_yaml::SOPS_FILE);
        return Ok(());
    }
    let n = Store::new(config_path).rekey()?;
    println!("Re-encrypted for {n} recipient(s)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_paths_expr_passes_the_loaded_flake() {
        let expr = secret_paths_expr(
            Path::new("/tmp/x/extract_secret_paths.nix"),
            Path::new("/var/neo/config"),
        );
        assert_eq!(
            expr,
            "import /tmp/x/extract_secret_paths.nix { neoFlake = builtins.getFlake \"git+file:///var/neo/config\"; }"
        );
    }
}
