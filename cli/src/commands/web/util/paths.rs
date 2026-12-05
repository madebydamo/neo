use std::path::PathBuf;

use crate::utils::bins;
use crate::utils::command::env_or;

/// systemd's `$STATE_DIRECTORY` (neo-web), else `$XDG_STATE_HOME/neo` or `~/.local/state/neo`.
pub fn state_dir() -> Option<PathBuf> {
    if let Ok(s) = std::env::var("STATE_DIRECTORY") {
        if let Some(first) = s.split(':').find(|p| !p.is_empty()) {
            return Some(PathBuf::from(first));
        }
    }
    if let Ok(x) = std::env::var("XDG_STATE_HOME") {
        if !x.is_empty() {
            return Some(PathBuf::from(x).join("neo"));
        }
    }
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".local/state/neo"))
}

/// `$NEO_APPDATA` (the neo service's appdata folder, so snapshots and backups cover it),
/// else the state directory.
pub fn appdata_dir() -> Option<PathBuf> {
    match std::env::var("NEO_APPDATA") {
        Ok(a) if !a.is_empty() => Some(PathBuf::from(a)),
        _ => state_dir(),
    }
}

/// Contents of the token file named by `$var`, trimmed; `None` when unset, unreadable
/// or empty (the feature behind the token stays off).
pub fn read_token_file(var: &str) -> Option<String> {
    let path = std::env::var(var).ok()?;
    let token = std::fs::read_to_string(path).ok()?;
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

pub fn sudo_cmd() -> String {
    bins::sudo()
}

pub fn neo_bin() -> String {
    env_or("NEO_BINARY_PATH", "/run/current-system/sw/bin/neo")
}

/// Nix sets this; `cargo run` uses `cli/templates`.
pub fn template_dir() -> String {
    env_or("TEMPLATE_DIR", "templates")
}

/// Nix sets this; `cargo run` uses `cli/static`.
pub fn static_dir() -> String {
    env_or("STATIC_DIR", "static")
}

pub fn rsync_bin() -> String {
    env_or("RSYNC_BINARY_PATH", "/run/current-system/sw/bin/rsync")
}

/// From the docker-updater module, which allows it for sudo.
pub fn rollback_bin() -> String {
    env_or(
        "NEO_DOCKER_ROLLBACK",
        "/run/current-system/sw/bin/neo-docker-rollback",
    )
}

#[cfg(test)]
mod tests {
    use super::{static_dir, template_dir};
    use crate::utils::command::non_empty_or;

    #[test]
    fn non_empty_or_treats_empty_as_unset() {
        assert_eq!(non_empty_or(Some("/nix/a".to_string()), "/run/b"), "/nix/a");
        assert_eq!(non_empty_or(Some(String::new()), "/run/b"), "/run/b");
        assert_eq!(non_empty_or(None, "/run/b"), "/run/b");
    }

    #[test]
    fn asset_dirs_default_to_repo_relative_paths() {
        assert!(
            std::env::var("TEMPLATE_DIR")
                .ok()
                .filter(|p| !p.is_empty())
                .is_none(),
            "TEMPLATE_DIR is set; unset it to assert the default"
        );
        assert!(
            std::env::var("STATIC_DIR")
                .ok()
                .filter(|p| !p.is_empty())
                .is_none(),
            "STATIC_DIR is set; unset it to assert the default"
        );
        assert_eq!(template_dir(), "templates");
        assert_eq!(static_dir(), "static");
    }
}
