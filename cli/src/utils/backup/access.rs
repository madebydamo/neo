use anyhow::{bail, Context, Result};
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::source::{Location, Source};
use crate::utils::command::{output_with_stdin, shell_join, shell_words, stdout_checked};

pub(crate) fn default_key() -> Option<PathBuf> {
    let k = PathBuf::from(env::var("HOME").ok()?).join(".ssh/id_ed25519");
    k.exists().then_some(k)
}

/// How this machine reaches the backup: the keys to try (for the SSH login and
/// for neo-backup.age), a known_hosts file and a private folder for the ssh
/// wrapper and the decrypted data key.
pub struct Access {
    pub identities: Vec<PathBuf>,
    pub known_hosts: PathBuf,
    pub work: PathBuf,
    pub own_ssh_config: bool,
}

impl Access {
    pub fn warn_locked_keys(&self) {
        if self.own_ssh_config {
            return;
        }
        for k in self.identities.iter().filter(|k| !k.exists()) {
            eprintln!("! {}: no such key file", k.display());
        }
        if let Some(m) = crate::utils::ssh::locked_keys_message(&self.identities) {
            eprintln!("! {m}");
        }
    }

    fn denied_hint(&self, why: &str) -> String {
        if self.own_ssh_config || !why.contains("Permission denied") {
            return String::new();
        }
        crate::utils::ssh::locked_keys_message(&self.identities)
            .map(|m| format!("\n{m}"))
            .unwrap_or_default()
    }

    /// `ssh` with the keys and the settings' extraOptions. ssh takes the first
    /// value of an option, so the destination's own options come first: a
    /// store over SSH pins its host key (`StrictHostKeyChecking=yes`, its
    /// own known_hosts) over the defaults here.
    fn ssh_args(&self, source: &Source) -> Vec<String> {
        let mut args: Vec<String> = match &source.location {
            Location::Ssh { options, .. } => options.clone(),
            Location::Disk => Vec::new(),
        };
        if self.own_ssh_config {
            args.extend(["-o".into(), "BatchMode=yes".into()]);
            return args;
        }
        for a in args.iter_mut() {
            if let Some(login) = a.strip_prefix("ProxyJump=") {
                *a = format!("ProxyCommand={}", self.jump_command(login));
            }
        }
        args.extend([
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "IdentitiesOnly=yes".into(),
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
            "-o".into(),
            format!("UserKnownHostsFile={}", self.known_hosts.display()),
        ]);
        for k in &self.identities {
            args.push("-i".into());
            args.push(k.display().to_string());
        }
        args
    }

    fn jump_command(&self, login: &str) -> String {
        let mut argv: Vec<String> = Vec::new();
        for k in self.identities.iter().filter(|k| k.exists()) {
            argv.push("-i".into());
            argv.push(k.display().to_string());
        }
        argv.extend(["-W".into(), "[%h]:%p".into(), login.to_string()]);
        shell_join("ssh", argv)
    }

    pub(super) fn ssh_line(&self, source: &Source) -> String {
        shell_join("ssh", self.ssh_args(source))
    }

    /// An executable ssh with these keys and options, for `sftp -S` and
    /// restic's sftp.command (both pass ssh's own arguments).
    pub(super) fn ssh_wrapper(&self, source: &Source) -> Result<PathBuf> {
        let path = self.work.join("ssh-wrapper");
        if path.to_string_lossy().contains(char::is_whitespace) {
            bail!("{} contains a space: restic cannot use it", path.display());
        }
        fs::create_dir_all(&self.work)?;
        fs::write(
            &path,
            format!("#!/bin/sh\nexec {} \"$@\"\n", self.ssh_line(source)),
        )?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        Ok(path)
    }

    /// Run an sftp batch at the backup (ssh only). Fails when a command fails.
    pub(super) fn sftp(&self, source: &Source, batch: &str) -> Result<std::process::Output> {
        let Location::Ssh { dest, .. } = &source.location else {
            bail!("sftp needs an SSH backup");
        };
        output_with_stdin(
            Command::new("sftp")
                .arg("-q")
                .arg("-S")
                .arg(self.ssh_wrapper(source)?)
                .args(["-b", "-"])
                .arg(dest),
            batch.as_bytes(),
            "sftp",
        )
    }

    pub fn exists(&self, source: &Source, path: &str) -> Result<bool> {
        match source.location {
            Location::Disk => Ok(Path::new(path).exists()),
            Location::Ssh { ref dest, .. } => {
                let out = self.sftp(source, &format!("ls -1 \"{path}\"\n"))?;
                if out.status.success() {
                    return Ok(true);
                }
                let err: String = String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .filter(|l| !l.contains("Identity file"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if err.contains("not found") || err.contains("No such file") {
                    return Ok(false);
                }
                // sftp says only "Connection closed": ask ssh itself why.
                let why = self
                    .command(source, &["true"])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .ok()
                    .filter(|o| !o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string())
                    .filter(|w| !w.is_empty());
                let why = why.unwrap_or_else(|| err.trim().to_string());
                bail!(
                    "cannot reach the backup at {dest}: {why}{}",
                    self.denied_hint(&why)
                )
            }
        }
    }

    pub(super) fn fetch(&self, source: &Source, path: &str, out: &Path) -> Result<()> {
        match source.location {
            Location::Disk => {
                fs::copy(path, out).with_context(|| format!("read {path}"))?;
            }
            Location::Ssh { ref dest, .. } => {
                let o = self.sftp(source, &format!("get \"{path}\" \"{}\"\n", out.display()))?;
                if !o.status.success() {
                    bail!(
                        "cannot read {path} at {dest}: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    );
                }
            }
        }
        Ok(())
    }

    /// Run a command where the backup is (over SSH, or here) and capture stdout.
    pub fn output(&self, source: &Source, argv: &[&str]) -> Result<String> {
        stdout_checked(&mut self.command(source, argv), &argv.join(" "))
    }

    pub(super) fn command(&self, source: &Source, argv: &[&str]) -> Command {
        match &source.location {
            Location::Ssh { dest, .. } => {
                let mut c = Command::new("ssh");
                c.args(self.ssh_args(source))
                    .arg(dest)
                    .arg(shell_words(argv));
                c
            }
            Location::Disk => {
                let mut c = Command::new(argv[0]);
                c.args(&argv[1..]);
                c
            }
        }
    }
}
