use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

use super::qemu::{escape, Runtime};
use crate::utils::command::{check_output, stdout_checked};

pub fn create(rt: &Runtime, disk: &Path, key_file: &Path, size: u64) -> Result<()> {
    if disk.exists() {
        bail!("{} exists already", disk.display());
    }
    let out = Command::new(rt.qemu_img())
        .args(["create", "-q", "-f", "qcow2", "--object"])
        .arg(format!(
            "secret,id=k0,file={},format=raw",
            escape(&key_file.to_string_lossy())
        ))
        .args(["-o", "encrypt.format=luks,encrypt.key-secret=k0"])
        .arg(disk)
        .arg(size.to_string())
        .output()
        .context("run qemu-img")?;
    check_output(out, "qemu-img create").map(|_| ())
}

pub fn info(rt: &Runtime, disk: &Path) -> Result<serde_json::Value> {
    let out = stdout_checked(
        Command::new(rt.qemu_img())
            .args(["info", "--output=json", "-U"])
            .arg(disk),
        "qemu-img info",
    )?;
    serde_json::from_str(&out).context("parse qemu-img info")
}

pub fn is_encrypted(info: &serde_json::Value) -> bool {
    info["encrypted"].as_bool() == Some(true)
        && info["format-specific"]["data"]["encrypt"]["format"].as_str() == Some("luks")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_info() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"encrypted":true,"format":"qcow2","format-specific":{"type":"qcow2","data":{"encrypt":{"format":"luks"}}}}"#,
        )
        .unwrap();
        assert!(is_encrypted(&v));
        let plain: serde_json::Value =
            serde_json::from_str(r#"{"format":"qcow2","format-specific":{"data":{}}}"#).unwrap();
        assert!(!is_encrypted(&plain));
    }
}
