//! Release channel resolution and downgrade guard (docs/design/ci.md#stable).
//!
//! Settings migrations only move forward, so switching `services.system-updater.channel`
//! to `stable` is allowed only when the `stable` branch on GitHub already contains
//! the `neo` revision locked in `<config_dir>/flake.lock`.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use toml_edit::DocumentMut;

use crate::utils::flake_lock;
use crate::utils::profile::DEFAULT_NEO_INPUT;
use crate::utils::settings::str_at;

pub const CHANNEL_MASTER: &str = "master";
pub const CHANNEL_STABLE: &str = "stable";
pub const CHANNEL_DEV: &str = "dev";

pub const STABLE_NEO_INPUT: &str = "github:madebydamo/neo/stable";
pub const DEV_NEO_INPUT: &str = "github:madebydamo/neo/dev";

pub fn is_valid_channel(channel: &str) -> bool {
    matches!(channel, CHANNEL_MASTER | CHANNEL_STABLE | CHANNEL_DEV)
}

pub fn channel_of(doc: &DocumentMut) -> &str {
    str_at(doc, &["services", "system-updater", "channel"])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(CHANNEL_MASTER)
}

pub fn neo_input_for_channel(channel: &str) -> &'static str {
    match channel {
        CHANNEL_STABLE => STABLE_NEO_INPUT,
        CHANNEL_DEV => DEV_NEO_INPUT,
        _ => DEFAULT_NEO_INPUT,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedNeo {
    pub owner: String,
    pub repo: String,
    pub rev: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOutcome {
    /// `stable` contains the locked revision (`ahead` or `identical`).
    Contains,
    /// `stable` is strictly behind the locked revision.
    Behind,
    /// `stable` and the locked revision diverged.
    Diverged,
    /// Either the `stable` branch or the locked revision does not exist on GitHub.
    NotFound,
}

pub fn parse_compare_status(status: &str) -> CompareOutcome {
    match status {
        "ahead" | "identical" => CompareOutcome::Contains,
        "behind" => CompareOutcome::Behind,
        _ => CompareOutcome::Diverged,
    }
}

/// Read the locked GitHub `neo` revision from `<config_dir>/flake.lock`.
/// Returns `Ok(None)` when there is no lock file yet or `neo` points at a local checkout.
pub fn locked_github_neo(config_dir: &Path) -> Result<Option<LockedNeo>, String> {
    let path = config_dir.join(flake_lock::FILE);
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", flake_lock::FILE))?;
    let lock: Value =
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", flake_lock::FILE))?;
    Ok(extract_locked_github_neo(&lock))
}

fn extract_locked_github_neo(lock: &Value) -> Option<LockedNeo> {
    let root = lock["root"].as_str().unwrap_or("root");
    let neo_node = lock["nodes"][root]["inputs"]["neo"].as_str()?;
    let locked = &lock["nodes"][neo_node]["locked"];
    if locked["type"].as_str()? != "github" {
        return None;
    }
    let owner = locked["owner"].as_str()?.trim();
    let repo = locked["repo"].as_str()?.trim();
    let rev = locked["rev"].as_str()?.trim();
    if owner.is_empty() || repo.is_empty() || rev.is_empty() {
        return None;
    }
    Some(LockedNeo {
        owner: owner.to_string(),
        repo: repo.to_string(),
        rev: rev.to_string(),
    })
}

fn safe_github_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn safe_rev(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn compare_with_github(locked: &LockedNeo) -> Result<CompareOutcome, String> {
    if !safe_github_ident(&locked.owner)
        || !safe_github_ident(&locked.repo)
        || !safe_rev(&locked.rev)
    {
        return Err("flake.lock has an unexpected neo GitHub reference".into());
    }
    let url = format!(
        "https://api.github.com/repos/{}/{}/compare/{}...{}",
        locked.owner, locked.repo, locked.rev, CHANNEL_STABLE
    );
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: neo-cli",
            "-w",
            "\n%{http_code}",
            &url,
        ])
        .output()
        .map_err(|e| format!("run curl: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(stderr.trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (body, code_str) = stdout
        .rsplit_once('\n')
        .ok_or_else(|| "unexpected response from GitHub".to_string())?;
    let code: u16 = code_str
        .trim()
        .parse()
        .map_err(|_| format!("unexpected HTTP status {code_str:?} from GitHub"))?;
    match code {
        200 => {
            let parsed: Value = serde_json::from_str(body)
                .map_err(|e| format!("parse GitHub compare response: {e}"))?;
            let status = parsed["status"]
                .as_str()
                .ok_or_else(|| "GitHub compare response missing status".to_string())?;
            Ok(parse_compare_status(status))
        }
        404 => Ok(CompareOutcome::NotFound),
        _ => Err(format!("GitHub API returned HTTP {code}")),
    }
}

/// Refuse a change to `stable` unless `stable` already contains the locked `neo` revision.
pub fn check_channel_change(
    config_dir: &Path,
    old_doc: &DocumentMut,
    new_doc: &DocumentMut,
) -> Result<(), String> {
    verify_switch_to_stable_with(config_dir, old_doc, new_doc, compare_with_github)
}

pub fn verify_switch_to_stable_with<F>(
    config_dir: &Path,
    old_doc: &DocumentMut,
    new_doc: &DocumentMut,
    compare: F,
) -> Result<(), String>
where
    F: FnOnce(&LockedNeo) -> Result<CompareOutcome, String>,
{
    let new_channel = channel_of(new_doc);
    if !is_valid_channel(new_channel) {
        return Err(format!(
            "Unknown release channel {new_channel:?}. Expected master, stable, or dev."
        ));
    }
    let old_channel = channel_of(old_doc);
    if new_channel != CHANNEL_STABLE || old_channel == CHANNEL_STABLE {
        return Ok(());
    }
    let Some(locked) = locked_github_neo(config_dir)? else {
        return Ok(());
    };
    let short = &locked.rev[..locked.rev.len().min(8)];
    match compare(&locked) {
        Ok(CompareOutcome::Contains) => Ok(()),
        Ok(CompareOutcome::Behind | CompareOutcome::Diverged) => Err(format!(
            "Cannot switch to the stable channel yet: stable does not include the Neo version this server is running ({short}). Wait until stable catches up (up to 7 days) and try again."
        )),
        Ok(CompareOutcome::NotFound) => Err(format!(
            "Cannot switch to the stable channel yet: the stable branch or current Neo revision ({short}) was not found on GitHub."
        )),
        Err(e) => Err(format!(
            "Could not check whether stable includes your current Neo version ({short}): {e}. Try again when online."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::fsutil::TempDir;

    fn doc(raw: &str) -> DocumentMut {
        raw.parse().unwrap()
    }

    fn write_github_lock(dir: &Path, rev: &str) {
        let lock = serde_json::json!({
            "root": "root",
            "version": 7,
            "nodes": {
                "root": { "inputs": { "neo": "neo_2" } },
                "neo_2": {
                    "locked": {
                        "type": "github",
                        "owner": "madebydamo",
                        "repo": "neo",
                        "rev": rev
                    }
                }
            }
        });
        fs::write(dir.join("flake.lock"), lock.to_string()).unwrap();
    }

    #[test]
    fn channel_maps_to_expected_flake_inputs() {
        assert_eq!(neo_input_for_channel("master"), DEFAULT_NEO_INPUT);
        assert_eq!(neo_input_for_channel("stable"), STABLE_NEO_INPUT);
        assert_eq!(neo_input_for_channel("dev"), DEV_NEO_INPUT);
    }

    #[test]
    fn switching_to_stable_allowed_when_stable_contains_rev() {
        let dir = TempDir::new("neo-channel-ok").unwrap();
        write_github_lock(dir.path(), "0123456789abcdef0123456789abcdef01234567");
        let old = doc("[services.system-updater]\nchannel = \"master\"\n");
        let new = doc("[services.system-updater]\nchannel = \"stable\"\n");
        let res = verify_switch_to_stable_with(dir.path(), &old, &new, |locked| {
            assert_eq!(locked.owner, "madebydamo");
            assert_eq!(locked.repo, "neo");
            assert_eq!(locked.rev, "0123456789abcdef0123456789abcdef01234567");
            Ok(CompareOutcome::Contains)
        });
        assert!(res.is_ok(), "{res:?}");
    }

    #[test]
    fn switching_to_stable_blocked_when_stable_is_behind_or_diverged() {
        let dir = TempDir::new("neo-channel-behind").unwrap();
        write_github_lock(dir.path(), "abcdef0123456789abcdef0123456789abcdef01");
        let old = doc("");
        let new = doc("[services.system-updater]\nchannel = \"stable\"\n");
        for outcome in [CompareOutcome::Behind, CompareOutcome::Diverged] {
            let err =
                verify_switch_to_stable_with(dir.path(), &old, &new, |_| Ok(outcome)).unwrap_err();
            assert!(err.contains("abcdef01"), "{err}");
            assert!(err.contains("7 days"), "{err}");
        }
    }

    #[test]
    fn switching_to_stable_blocked_when_branch_missing_or_offline() {
        let dir = TempDir::new("neo-channel-err").unwrap();
        write_github_lock(dir.path(), "abcdef0123456789abcdef0123456789abcdef01");
        let old = doc("");
        let new = doc("[services.system-updater]\nchannel = \"stable\"\n");
        let err =
            verify_switch_to_stable_with(dir.path(), &old, &new, |_| Ok(CompareOutcome::NotFound))
                .unwrap_err();
        assert!(err.contains("not found"), "{err}");

        let err = verify_switch_to_stable_with(dir.path(), &old, &new, |_| {
            Err("could not resolve host".into())
        })
        .unwrap_err();
        assert!(err.contains("online"), "{err}");
    }

    #[test]
    fn staying_on_stable_or_moving_forward_skips_network_check() {
        let dir = TempDir::new("neo-channel-skip").unwrap();
        write_github_lock(dir.path(), "abcdef0123456789abcdef0123456789abcdef01");

        let stable = doc("[services.system-updater]\nchannel = \"stable\"\n");
        let stable_other =
            doc("[services.system-updater]\nchannel = \"stable\"\nschedule = \"daily\"\n");
        let dev = doc("[services.system-updater]\nchannel = \"dev\"\n");

        verify_switch_to_stable_with(dir.path(), &stable, &stable_other, |_| {
            panic!("should not compare when already on stable")
        })
        .unwrap();
        verify_switch_to_stable_with(dir.path(), &stable, &dev, |_| {
            panic!("should not compare when moving forward to dev")
        })
        .unwrap();
    }

    #[test]
    fn local_checkout_lock_skips_github_check() {
        let dir = TempDir::new("neo-channel-local").unwrap();
        let lock = serde_json::json!({
            "root": "root",
            "version": 7,
            "nodes": {
                "root": { "inputs": { "neo": "neo" } },
                "neo": { "locked": { "type": "git", "url": "file:///tmp/neo", "rev": "abcdef01" } }
            }
        });
        fs::write(dir.join("flake.lock"), lock.to_string()).unwrap();
        let old = doc("");
        let new = doc("[services.system-updater]\nchannel = \"stable\"\n");
        verify_switch_to_stable_with(dir.path(), &old, &new, |_| {
            panic!("local git checkout should not call GitHub")
        })
        .unwrap();
    }

    #[test]
    fn compare_status_mapping() {
        assert_eq!(parse_compare_status("identical"), CompareOutcome::Contains);
        assert_eq!(parse_compare_status("ahead"), CompareOutcome::Contains);
        assert_eq!(parse_compare_status("behind"), CompareOutcome::Behind);
        assert_eq!(parse_compare_status("diverged"), CompareOutcome::Diverged);
    }
}
