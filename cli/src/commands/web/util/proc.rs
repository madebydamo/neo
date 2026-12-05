//! Subprocess helpers. Errors are plain strings: they go straight into status chips.
use std::process::Output;

use tokio::process::Command;

use crate::utils::command::{check_output, sudo_command};

/// Off Rocket's async workers, which would otherwise stall unrelated requests and sockets.
pub async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("background task failed: {e}"))
}

/// [`blocking`] for work that itself fails with a message: one `Result` for both.
pub async fn blocking_try<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    blocking(f).await?
}

/// `sudo -n`: neo-web has no terminal, so a missing sudo rule fails at once.
pub fn sudo() -> Command {
    sudo_command().into()
}

pub fn check(out: Output, what: &str) -> Result<Output, String> {
    check_output(out, what).map_err(|e| e.to_string())
}

/// The last non-empty line of a command's output, trimmed.
pub fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Returns stdout; a failed start or a non-zero exit is an error.
pub async fn run_ok(cmd: &mut Command, what: &str) -> Result<String, String> {
    let out = cmd.output().await.map_err(|e| format!("{what}: {e}"))?;
    let out = check(out, what)?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[tokio::test]
    async fn run_ok_returns_stdout() {
        assert_eq!(
            run_ok(&mut sh("echo hi"), "greet").await.as_deref(),
            Ok("hi\n")
        );
    }

    #[tokio::test]
    async fn run_ok_reports_stderr() {
        assert_eq!(
            run_ok(&mut sh("echo nope >&2; exit 3"), "greet")
                .await
                .unwrap_err(),
            "greet failed: nope"
        );
    }

    #[tokio::test]
    async fn run_ok_without_stderr_names_the_status() {
        assert!(run_ok(&mut sh("exit 3"), "greet")
            .await
            .unwrap_err()
            .starts_with("greet failed (exit"));
    }

    #[test]
    fn last_line_skips_blank_tail() {
        assert_eq!(last_line(b"one\n  two  \n\n  \n"), "two");
        assert_eq!(last_line(b""), "");
    }

    #[tokio::test]
    async fn run_ok_reports_a_failed_spawn() {
        let err = run_ok(&mut Command::new("/nonexistent/neo-test"), "greet")
            .await
            .unwrap_err();
        assert!(err.starts_with("greet: "), "{err}");
    }
}
