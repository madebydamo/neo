use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// `root@IP:PORT` → (`root@IP`, Some(PORT)). IPv6 needs brackets: `root@[::1]:22`.
pub fn split_port(host: &str) -> (String, Option<String>) {
    if let Some((h, p)) = host.rsplit_once(':') {
        let bracketed = h.contains('[') && h.ends_with(']');
        if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (bracketed || !h.contains(':'))
        {
            return (h.replace(['[', ']'], ""), Some(p.to_string()));
        }
    }
    (host.to_string(), None)
}

/// A public key line without its comment: `ssh-ed25519 AAAA…`.
pub fn key_body(line: &str) -> String {
    line.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `SHA256:…` of a key file, public or private; the file `-` reads `stdin`.
pub fn fingerprint(file: &Path, stdin: &[u8]) -> Option<String> {
    let out = crate::utils::command::output_with_stdin(
        Command::new("ssh-keygen")
            .args(["-l", "-E", "sha256", "-f"])
            .arg(file),
        stdin,
        "ssh-keygen",
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .nth(1)
        .map(str::to_string)
}

pub fn with_user(spec: &str, user: &str) -> String {
    if spec.contains('@') {
        spec.to_string()
    } else {
        format!("{user}@{spec}")
    }
}

/// `ephemeral`: the host key changes (kexec installer, fresh install), so it is never stored.
pub fn opts(port: Option<&str>, key: Option<&Path>, ephemeral: bool) -> Vec<String> {
    let mut o: Vec<String> = vec![
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=10".into(),
        "-o".into(),
        "ServerAliveInterval=15".into(),
    ];
    if ephemeral {
        for s in [
            "StrictHostKeyChecking=no",
            "UserKnownHostsFile=/dev/null",
            "LogLevel=ERROR",
        ] {
            o.extend(["-o".into(), s.into()]);
        }
    } else {
        o.extend(["-o".into(), "StrictHostKeyChecking=accept-new".into()]);
    }
    if let Some(p) = port {
        o.extend(["-p".into(), p.into()]);
    }
    if let Some(k) = key {
        o.extend(["-i".into(), k.display().to_string()]);
    }
    o
}

pub fn succeeds(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn poll_until(timeout: Duration, every: Duration, mut ok: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if ok() {
            return true;
        }
        sleep(every);
    }
    false
}

#[derive(Clone, Debug)]
pub struct Login {
    pub user_host: String,
    pub port: Option<String>,
    pub key: Option<PathBuf>,
    pub ephemeral: bool,
}

impl Login {
    pub fn new(spec: &str, key: Option<&Path>, ephemeral: bool) -> Self {
        let (user_host, port) = split_port(spec);
        Self {
            user_host,
            port,
            key: key.map(Path::to_path_buf),
            ephemeral,
        }
    }

    /// IPv6 without brackets.
    pub fn host(&self) -> &str {
        self.user_host
            .rsplit_once('@')
            .map(|(_, h)| h)
            .unwrap_or(&self.user_host)
    }

    pub fn user(&self) -> &str {
        self.user_host
            .split_once('@')
            .map(|(u, _)| u)
            .unwrap_or("root")
    }

    pub fn spec(&self) -> String {
        match &self.port {
            Some(p) if self.host().contains(':') => {
                format!("{}@[{}]:{p}", self.user(), self.host())
            }
            Some(p) => format!("{}:{p}", self.user_host),
            None => self.user_host.clone(),
        }
    }

    pub fn with_user(&self, user: &str) -> Self {
        Self {
            user_host: format!("{user}@{}", self.host()),
            ..self.clone()
        }
    }

    pub fn opts(&self) -> Vec<String> {
        opts(self.port.as_deref(), self.key.as_deref(), self.ephemeral)
    }

    pub fn ssh(&self, script: &str) -> Command {
        let mut c = Command::new("ssh");
        c.args(self.opts()).arg(&self.user_host).arg(script);
        c
    }

    pub fn ok(&self, script: &str) -> bool {
        succeeds(&mut self.ssh(script))
    }

    /// Fails with the script's stderr.
    pub fn output(&self, script: &str) -> Result<String> {
        let out = self
            .ssh(script)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("ssh {}", self.user_host))?;
        if !out.status.success() {
            bail!(
                "{} on {} failed: {}",
                script.split_whitespace().next().unwrap_or("command"),
                self.user_host,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_with_port() {
        assert_eq!(
            split_port("root@1.2.3.4:2222"),
            ("root@1.2.3.4".into(), Some("2222".into()))
        );
        assert_eq!(split_port("root@box"), ("root@box".into(), None));
        assert_eq!(
            split_port("root@[::1]:22"),
            ("root@::1".into(), Some("22".into()))
        );
        assert_eq!(split_port("root@::1"), ("root@::1".into(), None));
    }

    #[test]
    fn login_parts() {
        let l = Login::new("homeserver@edge.example.com:2222", None, false);
        assert_eq!(l.host(), "edge.example.com");
        assert_eq!(l.port.as_deref(), Some("2222"));
        assert_eq!(l.with_user("root").user_host, "root@edge.example.com");
        assert_eq!(l.user(), "homeserver");
        assert_eq!(l.with_user("root").spec(), "root@edge.example.com:2222");
        assert_eq!(with_user("box", "homeserver"), "homeserver@box");
        assert_eq!(with_user("a@box", "homeserver"), "a@box");
    }
}
