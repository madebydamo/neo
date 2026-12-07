use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::command::execute_command;

mod commit;
mod profiles;
mod timeline;

pub use commit::{parse_generation_from_message, record_generation_in_commit};
pub use profiles::{
    current_generation_number, generation_links, list_system_generations,
    running_generation_number, system_profile_available,
};
pub use timeline::GenerationTimeline;

const SYSTEM_PROFILE: &str = "/nix/var/nix/profiles/system";
const PROFILES_DIR: &str = "/nix/var/nix/profiles";
const RUNNING_SYSTEM: &str = "/run/current-system";

fn generation_link(n: u64) -> String {
    format!("{SYSTEM_PROFILE}-{n}-link")
}

pub fn generation_path(n: u64) -> PathBuf {
    PathBuf::from(generation_link(n))
}
/// Written by `system.activationScripts.neo-system-history` (nix/modules/core/base.nix).
/// Lives on the root filesystem, so a Neo data restore does not rewind it.
pub const ACTIVATION_LOG: &str = "/var/lib/neo/system-activations";

/// How a system generation is applied (`neo activate --mode`, generation switch).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum GenerationMode {
    /// Live `nixos-rebuild switch` (default; interactive UI/CLI).
    #[default]
    Switch,
    /// `nixos-rebuild boot`: set boot default only; running system unchanged until reboot.
    Boot,
}

impl GenerationMode {
    /// `switch-to-configuration` action (also the CLI subcommand).
    pub fn as_str(self) -> &'static str {
        match self {
            GenerationMode::Switch => "switch",
            GenerationMode::Boot => "boot",
        }
    }
}

pub fn nixos_release(system: &Path) -> Option<String> {
    let version = std::fs::read_to_string(system.join("nixos-version")).ok()?;
    release_of(version.trim())
}

fn release_of(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let year = parts
        .next()
        .filter(|y| y.chars().all(|c| c.is_ascii_digit()))?;
    let month: String = parts
        .next()?
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if year.is_empty() || month.is_empty() {
        return None;
    }
    Some(format!("{year}.{month}"))
}

pub fn release_safe_mode(
    mode: GenerationMode,
    target: &Path,
) -> (GenerationMode, Option<(String, String)>) {
    release_safe_mode_from(mode, Path::new(RUNNING_SYSTEM), target)
}

fn release_safe_mode_from(
    mode: GenerationMode,
    running: &Path,
    target: &Path,
) -> (GenerationMode, Option<(String, String)>) {
    if mode != GenerationMode::Switch {
        return (mode, None);
    }
    match (nixos_release(running), nixos_release(target)) {
        (Some(old), Some(new)) if old != new => (GenerationMode::Boot, Some((old, new))),
        _ => (mode, None),
    }
}

/// **Must not run inside the neo-web process** for live `switch`: the activation
/// stops `neo-web.service`. Web UI triggers this via `systemd-run` oneshot.
pub fn switch_system_generation(n: u64, mode: GenerationMode, sudo_cmd: &str) -> Result<()> {
    let link = PathBuf::from(generation_link(n));
    if !link.exists() && !link.is_symlink() {
        bail!("generation {} not found ({})", n, link.display());
    }

    // Check before touching the profile: a failure must not leave it moved
    // to a generation whose bootloader entry / activation never ran.
    let stc = link.join("bin/switch-to-configuration");
    if !stc.exists() {
        bail!("switch-to-configuration missing for generation {n} (store path gone?)");
    }

    execute_command(Command::new(sudo_cmd).args([
        "-n",
        "nix-env",
        "-p",
        SYSTEM_PROFILE,
        "--switch-generation",
        &n.to_string(),
    ]))?;
    execute_command(
        Command::new(sudo_cmd)
            .arg("-n")
            .arg(&stc)
            .arg(mode.as_str()),
    )
}

/// `neo-restart-required --json` (nix/modules/core/restart.nix) of the system profile.
#[derive(Debug, Default, serde::Deserialize)]
pub struct RestartStatus {
    pub required: bool,
    #[serde(default)]
    pub reasons: Vec<RestartReason>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct RestartReason {
    pub id: String,
    pub text: String,
}

/// Whether the system profile needs a restart, and why. The script comes from
/// the profile itself, so a boot-mode activation uses the new rules too;
/// systems without it (built before it existed) report nothing.
pub fn restart_required() -> RestartStatus {
    let script = format!("{SYSTEM_PROFILE}/sw/bin/neo-restart-required");
    let Ok(out) = Command::new(script).arg("--json").output() else {
        return RestartStatus::default();
    };
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::fsutil::TempDir;

    fn system(dir: &Path, name: &str, version: &str) -> PathBuf {
        let d = dir.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("nixos-version"), version).unwrap();
        d
    }

    #[test]
    fn release_from_version() {
        assert_eq!(
            release_of("26.05.20261101.9bb5222").as_deref(),
            Some("26.05")
        );
        assert_eq!(
            release_of("26.11pre912345.abcdef0").as_deref(),
            Some("26.11")
        );
        assert_eq!(release_of("garbage"), None);
        assert_eq!(release_of(""), None);
    }

    #[test]
    fn switch_across_releases_becomes_boot() {
        let t = TempDir::new("neo-release-test").unwrap();
        let old = system(t.path(), "old", "26.05.20261101.9bb5222\n");
        let point = system(t.path(), "point", "26.05.20261203.1111111\n");
        let new = system(t.path(), "new", "26.11.20261203.dd3cfca\n");
        let unknown = t.path().join("unknown");

        let (mode, change) = release_safe_mode_from(GenerationMode::Switch, &old, &new);
        assert_eq!(mode, GenerationMode::Boot);
        assert_eq!(change, Some(("26.05".into(), "26.11".into())));

        let (mode, change) = release_safe_mode_from(GenerationMode::Switch, &new, &old);
        assert_eq!(mode, GenerationMode::Boot);
        assert_eq!(change, Some(("26.11".into(), "26.05".into())));

        assert_eq!(
            release_safe_mode_from(GenerationMode::Switch, &old, &point),
            (GenerationMode::Switch, None)
        );
        assert_eq!(
            release_safe_mode_from(GenerationMode::Switch, &old, &unknown),
            (GenerationMode::Switch, None)
        );
        assert_eq!(
            release_safe_mode_from(GenerationMode::Boot, &old, &new),
            (GenerationMode::Boot, None)
        );
    }
}
