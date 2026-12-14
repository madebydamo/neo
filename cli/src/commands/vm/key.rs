use anyhow::{bail, Context, Result};
use base64::Engine;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toml_edit::DocumentMut;

use crate::utils::command::output_with_stdin;
use crate::utils::fsutil::{write_atomic_mkdir, write_private, TempDir};
use crate::utils::secrets_store::{admin_keys, normalize_ed25519};

const KEY_BYTES: usize = 32;

pub struct DiskKey(String);

impl std::fmt::Debug for DiskKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DiskKey(…)")
    }
}

impl DiskKey {
    pub fn new() -> Result<DiskKey> {
        let mut buf = [0u8; KEY_BYTES];
        fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut buf))
            .context("read /dev/urandom")?;
        Ok(DiskKey(
            base64::engine::general_purpose::STANDARD.encode(buf),
        ))
    }

    pub fn parse(text: &str) -> Result<DiskKey> {
        let t = text.trim();
        let raw = base64::engine::general_purpose::STANDARD
            .decode(t)
            .ok()
            .filter(|b| b.len() == KEY_BYTES)
            .context("the disk key is not 32 bytes in base64")?;
        drop(raw);
        Ok(DiskKey(t.to_string()))
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    pub fn encrypt(&self, recipients: &[String]) -> Result<Vec<u8>> {
        let keys: Vec<String> = recipients
            .iter()
            .filter_map(|r| normalize_ed25519(r))
            .collect();
        if keys.is_empty() {
            bail!("no ssh-ed25519 key to encrypt the VM disk key to");
        }
        let mut age = Command::new("age");
        age.arg("-a");
        for k in &keys {
            age.arg("-r").arg(k);
        }
        let out = output_with_stdin(&mut age, self.0.as_bytes(), "age")?;
        if !out.status.success() {
            bail!(
                "age could not encrypt the VM disk key: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(out.stdout)
    }

    pub fn save(&self, path: &Path, recipients: &[String]) -> Result<()> {
        let cipher = self.encrypt(recipients)?;
        write_atomic_mkdir(path, &cipher, 0o600)
    }

    pub fn load(path: &Path, identities: &[PathBuf]) -> Result<DiskKey> {
        let cipher = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Self::decrypt(&cipher, identities)
    }

    pub fn decrypt(cipher: &[u8], identities: &[PathBuf]) -> Result<DiskKey> {
        let tmp = TempDir::new("neo-vm-key")?;
        let file = tmp.join("key.age");
        write_private(&file, cipher)?;
        let mut errors = Vec::new();
        for id in identities.iter().filter(|k| k.exists()) {
            let out = Command::new("age")
                .arg("-d")
                .arg("-i")
                .arg(id)
                .arg(&file)
                .stdin(Stdio::inherit())
                .output()
                .context("run age (is it installed?)")?;
            if out.status.success() {
                return DiskKey::parse(&String::from_utf8_lossy(&out.stdout));
            }
            errors.push(format!(
                "{}: {}",
                id.display(),
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
            ));
        }
        if errors.is_empty() {
            bail!("no key to open the VM disk key with: pass --key with an admin ssh-ed25519 private key");
        }
        bail!(
            "none of the keys opens the VM disk key (it opens with an ssh-ed25519 key from core.ssh.authorizedKeys): {}",
            errors.join("; ")
        )
    }
}

pub fn recipients(admin_public_key: &str, doc: &DocumentMut) -> Vec<String> {
    let mut keys: Vec<String> = normalize_ed25519(admin_public_key)
        .into_iter()
        .chain(admin_keys(doc))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

pub fn admin_public_key(private: &Path) -> Result<String> {
    let pub_file = PathBuf::from(format!("{}.pub", private.display()));
    let line = match fs::read_to_string(&pub_file) {
        Ok(t) => t,
        Err(_) => crate::utils::command::stdout_checked(
            Command::new("ssh-keygen").arg("-y").arg("-f").arg(private),
            "ssh-keygen -y",
        )?,
    };
    normalize_ed25519(line.trim()).with_context(|| {
        format!(
            "{} is not an ssh-ed25519 key: the VM disk key and the backup open only with ssh-ed25519 keys",
            private.display()
        )
    })
}

fn config_dir() -> Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(d) if d.is_absolute() => Ok(d),
        _ => Ok(std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|h| h.is_absolute())
            .context("HOME is not set")?
            .join(".config")),
    }
}

pub fn keys_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("neo/vm"))
}

pub fn encode_label(host: &str) -> String {
    let mut s = String::new();
    for b in host.bytes() {
        if b.is_ascii_alphanumeric() || b"._@-".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

pub fn decode_label(dir: &str) -> Option<String> {
    let bytes = dir.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn client_key_path(host: &str, name: &str) -> Result<PathBuf> {
    Ok(keys_dir()?
        .join(encode_label(host))
        .join(format!("{name}.key.age")))
}

pub fn remove_client_key(host: &str, name: &str) -> Result<()> {
    let path = client_key_path(host, name)?;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("remove {}", path.display())),
    }
    if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

pub fn known_hosts() -> Vec<String> {
    let Ok(dir) = keys_dir() else {
        return Vec::new();
    };
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| decode_label(&e.file_name().to_string_lossy()))
        .collect();
    out.sort();
    out
}

pub fn hosts_with(name: &str) -> Vec<String> {
    known_hosts()
        .into_iter()
        .filter(|h| client_key_path(h, name).is_ok_and(|p| p.exists()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_keys_are_32_random_bytes() {
        let a = DiskKey::new().unwrap();
        let b = DiskKey::new().unwrap();
        assert_ne!(a.expose(), b.expose());
        DiskKey::parse(a.expose()).unwrap();
        assert!(DiskKey::parse("c2hvcnQ=").is_err());
        assert_eq!(a.expose().len(), 44);
        assert_eq!(format!("{a:?}"), "DiskKey(…)");
    }

    #[test]
    fn host_labels_round_trip() {
        for h in ["local", "brugg", "homeserver@brugg:2222", "a/b c"] {
            let enc = encode_label(h);
            assert!(!enc.contains('/') && !enc.contains(':'), "{enc}");
            assert_eq!(decode_label(&enc).as_deref(), Some(h));
        }
    }

    #[test]
    fn recipients_are_ed25519_without_comments() {
        let doc: DocumentMut =
            "[core.ssh]\nauthorizedKeys = [\"ssh-ed25519 BBBB you@x\", \"ssh-rsa CCCC r\"]\n"
                .parse()
                .unwrap();
        assert_eq!(
            recipients("ssh-ed25519 AAAA me@laptop", &doc),
            vec![
                "ssh-ed25519 AAAA".to_string(),
                "ssh-ed25519 BBBB".to_string()
            ]
        );
    }
}
