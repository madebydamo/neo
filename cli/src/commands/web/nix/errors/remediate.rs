use super::NixErrorKind;

pub struct RemediationPlan {
    /// `sudo -n nix-store --verify --repair`
    pub store_repair: bool,
    pub flake_update: bool,
    pub help: &'static str,
}

pub fn plan_for(kind: NixErrorKind) -> RemediationPlan {
    let (store_repair, flake_update, help) = match kind {
        NixErrorKind::MissingStorePath => (
            true,
            true,
            "Missing store paths are often fixed by repairing the store. If the path never existed on this machine (lock from a laptop path:/…), update flake inputs instead.",
        ),
        NixErrorKind::HashMismatch => (
            true,
            false,
            "A fixed-output derivation hash does not match. Store repair may re-fetch the path.",
        ),
        NixErrorKind::FlakeLockStale => (
            false,
            true,
            "flake.lock points at something unavailable here. Refresh inputs or re-lock on this host.",
        ),
        NixErrorKind::NetworkFetchFailed => (
            false,
            true,
            "neo-web already retries a network fetch once. If it still fails, check network / DNS / proxy, or update flake inputs to pin reachable revisions.",
        ),
        NixErrorKind::Timeout | NixErrorKind::ProcessDied => (
            false,
            false,
            "The evaluator was restarted. Reload the page; if it keeps failing, check neo-web logs.",
        ),
        NixErrorKind::InfiniteRecursion
        | NixErrorKind::UndefinedVariable
        | NixErrorKind::EvalAssertion => (
            false,
            false,
            "This is a configuration evaluation bug — fix the Nix modules / settings, then reload.",
        ),
        NixErrorKind::PermissionDenied => (
            false,
            false,
            "Check Nix store permissions and that neo-web can run nix as expected.",
        ),
        NixErrorKind::Unknown => (
            false,
            false,
            "See neo-web journal logs for the full Nix trace.",
        ),
    };
    RemediationPlan {
        store_repair,
        flake_update,
        help,
    }
}
