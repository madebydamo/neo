use anyhow::{bail, Context, Result};
use std::fmt;
use std::path::Path;
use std::process::Command;
use std::str::FromStr;

use crate::utils::command::output_with_stdin;
use crate::utils::ssh::Login;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortForward {
    pub host: u16,
    pub guest: u16,
}

impl FromStr for PortForward {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (h, g) = s
            .split_once(':')
            .ok_or("HOST:GUEST, e.g. 8443:443 (ports)")?;
        let port = |p: &str| {
            p.parse::<u16>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or(format!("{p}: not a port (1-65535)"))
        };
        Ok(Self {
            host: port(h)?,
            guest: port(g)?,
        })
    }
}

impl fmt::Display for PortForward {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.guest)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VmSpec {
    pub name: String,
    pub machine: String,
    pub memory: u64,
    pub cores: u32,
    pub disk_size: u64,
    pub ssh_port: Option<u16>,
    pub forwards: Vec<PortForward>,
    pub backup_dir: Option<String>,
    pub admin_public_key: String,
    pub key_recipients: Vec<String>,
    pub original: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostFacts {
    pub mem_available: u64,
    pub cpus: u32,
    pub disk_free: u64,
    pub plain_swap: bool,
    pub ssh_port: u16,
}

pub struct DiskKey(String);

impl DiskKey {
    pub fn new() -> Result<Self> {
        use base64::Engine;
        let hex = crate::utils::fsutil::random_hex(32)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<Result<_, _>>()
            .context("random bytes")?;
        Ok(Self(
            base64::engine::general_purpose::STANDARD.encode(bytes),
        ))
    }

    pub fn save(&self, path: &Path, recipients: &[String]) -> Result<()> {
        if recipients.is_empty() {
            bail!("no ssh-ed25519 key to encrypt the VM's disk key to");
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let mut age = Command::new("age");
        age.arg("-e");
        for r in recipients {
            age.arg("-r").arg(r);
        }
        let out = output_with_stdin(&mut age, self.0.as_bytes(), "age")?;
        if !out.status.success() {
            bail!(
                "age could not encrypt the disk key: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        crate::utils::fsutil::write_private(path, &out.stdout)
    }
}

impl fmt::Debug for DiskKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiskKey(…)")
    }
}

pub trait VmHost {
    fn label(&self) -> &str;
    fn preflight(&self, spec: &VmSpec) -> Result<HostFacts>;
    fn create(&self, spec: &VmSpec, key: &DiskKey) -> Result<Box<dyn Install>>;
}

pub trait Install {
    fn login(&self) -> Login;
    fn share_tag(&self) -> Option<&str>;
    fn finish(&mut self) -> Result<()>;
    fn abort(self: Box<Self>, keep: bool);
}

pub fn client_key_path(host: &str, name: &str) -> Result<std::path::PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(d) if !d.is_empty() => std::path::PathBuf::from(d),
        _ => std::path::PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?)
            .join(".config"),
    };
    let safe: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.@".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(base
        .join("neo/vm")
        .join(safe)
        .join(format!("{name}.key.age")))
}

pub fn open(spec: &str) -> Result<Box<dyn VmHost>> {
    bail!("{spec}: this neo has no VM runner yet (neo vm); update neo")
}

pub struct ClientLock;

pub fn client_lock(_host: &str, _name: &str) -> Result<ClientLock> {
    Ok(ClientLock)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    pub ssh: Vec<String>,
    pub repo: Option<String>,
    pub store: Option<String>,
    pub vm_host: bool,
}

pub fn machine(_name: &str) -> Result<Option<Machine>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_parse() {
        let f: PortForward = "8443:443".parse().unwrap();
        assert_eq!((f.host, f.guest), (8443, 443));
        assert_eq!(f.to_string(), "8443:443");
        assert!("8443".parse::<PortForward>().is_err());
        assert!("0:443".parse::<PortForward>().is_err());
        assert!("a:443".parse::<PortForward>().is_err());
    }

    #[test]
    fn the_key_never_prints() {
        let k = DiskKey::new().unwrap();
        assert_eq!(k.0.len(), 44);
        assert_eq!(format!("{k:?}"), "DiskKey(…)");
    }

    #[test]
    fn key_path_per_host() {
        let p = client_key_path("homeserver@brugg:22", "wohlen").unwrap();
        assert!(
            p.ends_with("neo/vm/homeserver@brugg_22/wohlen.key.age"),
            "{}",
            p.display()
        );
    }
}
