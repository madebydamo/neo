use anyhow::{Context, Result};
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use toml_edit::{DocumentMut, Item, Value};

use crate::commands::bootstrap::answers::additional_disks;
use crate::utils::backup::config_repo::git;
use crate::utils::command::{execute_command, stdout_checked};
use crate::utils::settings::{self, bool_at, disko_enabled, str_at};

pub(super) const VM_DISK: &str = "/dev/disk/by-id/virtio-neo-main";
pub(super) const GUEST_IP: &str = "10.0.2.15";
const PIHOLE_IP: &[&str] = &["services", "pihole", "localIP"];

#[derive(Debug, Default, PartialEq)]
pub(super) struct Profile {
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
}

pub(super) fn branch(name: &str) -> String {
    format!("vm/{name}")
}

pub(super) fn apply(doc: &mut DocumentMut, vm_host: &str, disko: Option<&str>) -> Profile {
    let mut p = Profile::default();
    doc["core"]["vmCopy"]["enabled"] = toml_edit::value(true);
    doc["core"]["vmCopy"]["vmHost"] = toml_edit::value(vm_host);
    p.changes
        .push(format!("core.vmCopy: a copy running on {vm_host}"));
    if bool_at(doc, &["services", "backup", "enabled"]) == Some(true)
        && bool_at(doc, &["core", "vmCopy", "backups"]) != Some(true)
    {
        p.changes
            .push("backups: off until core.vmCopy.backups (the original's destinations)".into());
    }

    if let Some(fs) = disko {
        doc["disko"]["enabled"] = toml_edit::value(true);
        doc["disko"]["filesystem"] = toml_edit::value(fs);
        p.changes.push(format!("disk layout: {fs} (--disko)"));
    } else if disko_enabled(doc) {
        let fs = str_at(doc, &["disko", "filesystem"]).unwrap_or("zfs");
        p.changes
            .push(format!("disk layout: {fs}, the same as the original"));
    } else {
        doc["disko"]["enabled"] = toml_edit::value(true);
        doc["disko"]["filesystem"] = toml_edit::value("ext4");
        p.changes
            .push("disk layout: ext4 (Disko is off in the config; the VM disk is empty)".into());
    }
    if str_at(doc, &["disko", "mainDisk"]) != Some(VM_DISK) {
        doc["disko"]["mainDisk"] = toml_edit::value(VM_DISK);
        p.changes.push(format!("disko.mainDisk = {VM_DISK}"));
    }
    let extra = additional_disks(doc);
    if !extra.is_empty() {
        if let Some(d) = doc["disko"].as_table_like_mut() {
            d.remove("additionalDisks");
        }
        for (_, mount) in extra {
            p.changes.push(format!(
                "{}: no own disk, its files stay on the main disk",
                mount.trim_end_matches('/')
            ));
        }
    }
    match str_at(doc, PIHOLE_IP) {
        Some(ip) if !ip.is_empty() && ip != GUEST_IP => {
            p.changes
                .push(format!("services.pihole.localIP = {GUEST_IP} (was {ip})"));
            doc["services"]["pihole"]["localIP"] = toml_edit::value(GUEST_IP);
        }
        _ => {}
    }
    for (path, ip) in lan_addresses(doc) {
        p.warnings.push(format!(
            "{path} = {ip}: a LAN address of the original. In the VM the network is QEMU's 10.0.2.0/24, so this may not work."
        ));
    }
    p
}

fn is_lan(s: &str) -> bool {
    s.parse::<Ipv4Addr>()
        .is_ok_and(|ip| ip.is_private() && !ip.is_loopback())
}

fn lan_addresses(doc: &DocumentMut) -> Vec<(String, String)> {
    fn walk(item: &Item, path: &mut Vec<String>, out: &mut Vec<(String, String)>) {
        let value = |v: &Value, path: &[String], out: &mut Vec<(String, String)>| match v {
            Value::String(s) if is_lan(s.value()) => {
                out.push((path.join("."), s.value().to_string()))
            }
            Value::Array(a) => {
                for v in a.iter() {
                    if let Some(s) = v.as_str().filter(|s| is_lan(s)) {
                        out.push((path.join("."), s.to_string()));
                    }
                }
            }
            _ => {}
        };
        match item {
            Item::Value(Value::InlineTable(t)) => {
                for (k, v) in t.iter() {
                    path.push(k.to_string());
                    value(v, path, out);
                    path.pop();
                }
            }
            Item::Value(v) => value(v, path, out),
            Item::Table(t) => {
                for (k, v) in t.iter() {
                    path.push(k.to_string());
                    walk(v, path, out);
                    path.pop();
                }
            }
            Item::ArrayOfTables(a) => {
                for t in a.iter() {
                    for (k, v) in t.iter() {
                        path.push(k.to_string());
                        walk(v, path, out);
                        path.pop();
                    }
                }
            }
            Item::None => {}
        }
    }
    let mut out = Vec::new();
    walk(doc.as_item(), &mut Vec::new(), &mut out);
    let pihole = PIHOLE_IP.join(".");
    out.retain(|(p, ip)| *p != pihole && ip != GUEST_IP);
    out
}

pub(super) fn commit(
    repo: &Path,
    name: &str,
    vm_host: &str,
    disko: Option<&str>,
) -> Result<Profile> {
    let path = repo.join(settings::FILE);
    let mut doc = settings::load(&path).context("the repository's settings.toml")?;
    let profile = apply(&mut doc, vm_host, disko);
    execute_command(git(repo).args(["checkout", "-q", "-B", &branch(name)]))?;
    fs::write(&path, doc.to_string()).with_context(|| format!("write {}", path.display()))?;
    let dirty = stdout_checked(
        git(repo).args(["status", "--porcelain", settings::FILE]),
        "git status",
    )?;
    if !dirty.trim().is_empty() {
        execute_command(git(repo).args(["add", settings::FILE]))?;
        execute_command(git(repo).args([
            "commit",
            "-q",
            "-m",
            &format!("vm: run {name} as a VM on {vm_host}"),
        ]))?;
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::backup::config_repo::commit_uncommitted;
    use crate::utils::fsutil::TempDir;
    use crate::utils::settings::{bool_at, disko_zfs};

    fn doc(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    #[test]
    fn zfs_stays_zfs_on_the_virtio_disk() {
        let mut d = doc("[core]\nhostname = \"wohlen\"\n\n[disko]\nenabled = true\nmainDisk = \"/dev/disk/by-id/nvme-old\"\n");
        let p = apply(&mut d, "brugg", None);
        assert!(disko_zfs(&d));
        assert_eq!(str_at(&d, &["disko", "mainDisk"]), Some(VM_DISK));
        assert_eq!(bool_at(&d, &["core", "vmCopy", "enabled"]), Some(true));
        assert_eq!(str_at(&d, &["core", "vmCopy", "vmHost"]), Some("brugg"));
        assert_eq!(str_at(&d, &["core", "hostname"]), Some("wohlen"));
        assert!(
            p.changes.iter().any(|c| c.contains("zfs, the same")),
            "{p:?}"
        );
    }

    #[test]
    fn backups_are_held_until_the_operator_turns_them_on() {
        let mut d = doc("[services.backup]\nenabled = true\n");
        let p = apply(&mut d, "brugg", None);
        assert!(
            p.changes.iter().any(|c| c.starts_with("backups: off")),
            "{p:?}"
        );
        let mut d = doc("[services.backup]\nenabled = false\n");
        let p = apply(&mut d, "brugg", None);
        assert!(!p.changes.iter().any(|c| c.starts_with("backups")), "{p:?}");
    }

    #[test]
    fn ext4_stays_ext4() {
        let mut d = doc("[disko]\nenabled = true\nfilesystem = \"ext4\"\n");
        apply(&mut d, "local", None);
        assert_eq!(str_at(&d, &["disko", "filesystem"]), Some("ext4"));
        assert!(disko_enabled(&d) && !disko_zfs(&d));
    }

    #[test]
    fn disko_off_becomes_ext4() {
        let mut d = doc("[core]\nhostname = \"a\"\n");
        let p = apply(&mut d, "local", None);
        assert!(disko_enabled(&d));
        assert_eq!(str_at(&d, &["disko", "filesystem"]), Some("ext4"));
        assert!(p.changes.iter().any(|c| c.contains("Disko is off")));
        let mut d = doc("[core]\nhostname = \"a\"\n");
        apply(&mut d, "local", Some("zfs"));
        assert!(disko_zfs(&d));
    }

    #[test]
    fn additional_disks_stay_on_the_main_disk() {
        let mut d = doc("[disko]\nenabled = true\n\n[disko.additionalDisks]\n\"/dev/disk/by-id/ata-media\" = \"/var/neo/DATA/Media/\"\n");
        let p = apply(&mut d, "brugg", None);
        assert!(additional_disks(&d).is_empty());
        assert!(!d.to_string().contains("additionalDisks"));
        assert!(
            p.changes
                .iter()
                .any(|c| c.starts_with("/var/neo/DATA/Media:")),
            "{p:?}"
        );
    }

    #[test]
    fn pihole_gets_the_guest_address_and_other_lan_addresses_warn() {
        let mut d = doc("[services.pihole]\nenabled = true\nlocalIP = \"192.168.1.10\"\n\n[services.homeassistant]\ntrustedProxies = [\"192.168.1.1\", \"172.30.0.0/16\"]\n\n[services.rathole]\nremoteAddr = \"edge.example.com:2333\"\nlocalAddr = \"10.0.0.5\"\n");
        let p = apply(&mut d, "brugg", None);
        assert_eq!(
            str_at(&d, &["services", "pihole", "localIP"]),
            Some(GUEST_IP)
        );
        assert!(p.changes.iter().any(|c| c.contains("was 192.168.1.10")));
        assert_eq!(p.warnings.len(), 2, "{p:?}");
        assert!(p.warnings[0].starts_with("services.homeassistant.trustedProxies = 192.168.1.1"));
        assert!(p.warnings[1].starts_with("services.rathole.localAddr = 10.0.0.5"));
    }

    #[test]
    fn pihole_without_an_address_stays() {
        let mut d = doc("[services.pihole]\nenabled = true\n");
        let p = apply(&mut d, "brugg", None);
        assert_eq!(str_at(&d, &["services", "pihole", "localIP"]), None);
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn one_commit_on_the_vm_branch() {
        let t = TempDir::new("neo-vm-profile").unwrap();
        let repo = t.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("settings.toml"),
            "[core]\nhostname = \"wohlen\"\n\n[disko]\nenabled = true\n",
        )
        .unwrap();
        commit_uncommitted(&repo).unwrap();
        commit(&repo, "wohlen", "brugg", None).unwrap();
        let head = stdout_checked(git(&repo).args(["log", "-1", "--format=%s"]), "log").unwrap();
        assert_eq!(head.trim(), "vm: run wohlen as a VM on brugg");
        let br = stdout_checked(git(&repo).args(["branch", "--show-current"]), "branch").unwrap();
        assert_eq!(br.trim(), "vm/wohlen");
        let n = stdout_checked(git(&repo).args(["rev-list", "--count", "HEAD"]), "count").unwrap();
        assert_eq!(n.trim(), "2");
        commit(&repo, "wohlen", "brugg", None).unwrap();
        let n = stdout_checked(git(&repo).args(["rev-list", "--count", "HEAD"]), "count").unwrap();
        assert_eq!(n.trim(), "2", "a second run adds no commit");
    }
}
