mod changes;
mod plumbing;
mod versioning;

pub use changes::{collect_changes, lock_updates, settings_semantic, DiffRange};
pub(crate) use plumbing::{git_stdout, is_worktree_dirty};
pub use versioning::{
    activation_branch_for_rev, activation_tips, enabled_services_at_rev, resolve_rev,
};
