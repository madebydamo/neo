//! App versions after a restore (docs/design/docker-image-retention.md).
use std::path::Path;

use super::super::util::{proc, rollback_bin};
use crate::utils::docker_ledger::{self, Ledger, Pick, Target, LEDGER_PATH};
use crate::utils::text::last_line;

/// Empty when the docker updater never ran or the ledger is unreadable.
pub fn ledger() -> Ledger {
    docker_ledger::load(Path::new(LEDGER_PATH)).unwrap_or_default()
}

/// Apps that ran another version at `at`; `units: None` means every app.
pub fn versions_at(ledger: &Ledger, at: i64, units: Option<&[String]>) -> Vec<Pick> {
    if units.is_some_and(|u| u.is_empty()) {
        return Vec::new();
    }
    docker_ledger::select(
        std::slice::from_ref(ledger),
        Target::At(at),
        &[],
        units.unwrap_or(&[]),
    )
}

/// Short list for a title or confirm text: `immich-server, redis (+2)`.
pub fn names(picks: &[Pick]) -> String {
    let mut v: Vec<String> = picks
        .iter()
        .map(|p| {
            let repo = docker_ledger::repo_of(&p.reference);
            repo.rsplit('/').next().unwrap_or(&repo).to_string()
        })
        .collect();
    v.dedup();
    if v.len() > 4 {
        let more = v.len() - 4;
        v.truncate(4);
        format!("{} (+{more})", v.join(", "))
    } else {
        v.join(", ")
    }
}

/// `restart = false`: retag only, the caller starts the units.
pub async fn rollback(at: i64, units: Option<&[String]>, restart: bool) -> Result<String, String> {
    let mut cmd = proc::sudo();
    cmd.arg(rollback_bin()).arg("--at").arg(at.to_string());
    for u in units.unwrap_or(&[]) {
        cmd.arg("--unit").arg(u);
    }
    if !restart {
        cmd.arg("--no-restart");
    }
    let out = cmd
        .output()
        .await
        .map_err(|e| format!("neo-docker-rollback: {e}"))?;
    if out.status.success() {
        Ok(last_line(&String::from_utf8_lossy(&out.stdout)).to_string())
    } else {
        let err = last_line(&String::from_utf8_lossy(&out.stderr)).to_string();
        Err(if err.is_empty() {
            format!("neo-docker-rollback failed ({})", out.status)
        } else {
            err
        })
    }
}
