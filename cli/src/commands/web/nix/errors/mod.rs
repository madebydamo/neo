mod patterns;
mod remediate;

pub use patterns::classify;
use remediate::plan_for;

use crate::commands::web::types::EvalErrorUi;

/// The last `n` characters of `s`.
pub(crate) fn tail(s: &str, n: usize) -> &str {
    match n.checked_sub(1) {
        None => "",
        Some(k) => &s[s.char_indices().rev().nth(k).map_or(0, |(i, _)| i)..],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NixErrorKind {
    MissingStorePath,
    FlakeLockStale,
    EvalAssertion,
    InfiniteRecursion,
    UndefinedVariable,
    HashMismatch,
    NetworkFetchFailed,
    PermissionDenied,
    Timeout,
    ProcessDied,
    Unknown,
}

impl NixErrorKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::MissingStorePath => "missing-store-path",
            Self::FlakeLockStale => "flake-lock-stale",
            Self::EvalAssertion => "eval-assertion",
            Self::InfiniteRecursion => "infinite-recursion",
            Self::UndefinedVariable => "undefined-variable",
            Self::HashMismatch => "hash-mismatch",
            Self::NetworkFetchFailed => "network-fetch-failed",
            Self::PermissionDenied => "permission-denied",
            Self::Timeout => "timeout",
            Self::ProcessDied => "process-died",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NixError {
    pub kind: NixErrorKind,
    pub summary: String,
    pub detail: String,
    pub paths: Vec<String>,
}

impl NixError {
    pub fn user_message(&self) -> String {
        let mut msg = format!("[{}] {}", self.kind.id(), self.summary);
        if let Some(p) = self.paths.first() {
            if !self.summary.contains(p) {
                msg.push_str(&format!(" ({p})"));
            }
        }
        msg
    }

    /// The summary plus the end of the detail, where the leaf error of a trace sits.
    pub fn display_message(&self) -> String {
        let detail = self.detail.trim();
        if detail.is_empty() || detail == self.summary {
            return self.user_message();
        }
        if detail.len() > 800 {
            format!("{}\n…{}", self.user_message(), tail(detail, 800))
        } else {
            format!("{}\n{detail}", self.user_message())
        }
    }
}

pub fn eval_error_ui(context: &str, err: &anyhow::Error) -> EvalErrorUi {
    let nix_err = classify(&format!("{err:#}"));
    let plan = plan_for(nix_err.kind);
    EvalErrorUi {
        error: Some(format!(
            "{context}: {}. {}",
            nix_err.display_message(),
            plan.help
        )),
        error_kind: Some(nix_err.kind.id().to_string()),
        can_store_repair: plan.store_repair,
        can_flake_update: plan.flake_update,
    }
}
