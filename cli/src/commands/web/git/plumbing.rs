use std::path::Path;
use std::process::{Command, Output};

pub(crate) fn git_output(dir: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| format!("git {}: {}", args.join(" "), e))
}

pub(crate) fn git_stdout(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = git_output(dir, args)?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(if err.trim().is_empty() {
            format!("git {} failed", args.join(" "))
        } else {
            err.trim().to_string()
        });
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Staged or unstaged changes to tracked files.
pub(crate) fn is_worktree_dirty(dir: &Path) -> bool {
    let differs = |args: &[&str]| {
        git_output(dir, args)
            .map(|o| !o.status.success())
            .unwrap_or(false)
    };
    differs(&["diff", "--cached", "--quiet"]) || differs(&["diff", "--quiet"])
}
