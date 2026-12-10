use anyhow::{bail, Result};
use std::fmt;
use std::str::FromStr;
use toml_edit::{DocumentMut, Item, Table};

use crate::commands::bootstrap::answers::additional_disks;
use crate::commands::bootstrap::probe::Disk;
use crate::commands::bootstrap::prompt::Prompt;
use crate::utils::settings::str_at;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskOverride {
    pub mount: String,
    pub disk: Option<String>,
}

impl FromStr for DiskOverride {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (mount, disk) = s
            .split_once('=')
            .ok_or("MOUNT=DISK, e.g. /var/neo/DATA/Media=/dev/disk/by-id/…, or MOUNT=none")?;
        if !mount.starts_with('/') || mount.len() < 2 {
            return Err(format!("{mount}: the mount point must be an absolute path"));
        }
        let disk = match disk {
            "none" => None,
            d if d.starts_with("/dev/") => Some(d.to_string()),
            d => return Err(format!("{d}: give a /dev/… path or none")),
        };
        Ok(Self {
            mount: mount.trim_end_matches('/').to_string(),
            disk,
        })
    }
}

impl fmt::Display for DiskOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}={}",
            self.mount,
            self.disk.as_deref().unwrap_or("none")
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub main: String,
    pub additional: Vec<(String, Option<String>)>,
}

impl Layout {
    pub fn from_doc(doc: &DocumentMut) -> Self {
        Self {
            main: str_at(doc, &["disko", "mainDisk"])
                .unwrap_or("/dev/vda")
                .to_string(),
            additional: additional_disks(doc)
                .into_iter()
                .map(|(dev, mount)| (mount.trim_end_matches('/').to_string(), Some(dev)))
                .collect(),
        }
    }

    fn with(mut self, disk: Option<&str>, overrides: &[DiskOverride]) -> Self {
        if let Some(d) = disk {
            self.main = d.to_string();
        }
        for o in overrides {
            match self.additional.iter_mut().find(|(m, _)| *m == o.mount) {
                Some(entry) => entry.1 = o.disk.clone(),
                None => self.additional.push((o.mount.clone(), o.disk.clone())),
            }
        }
        self
    }

    pub fn overrides(&self) -> Vec<DiskOverride> {
        self.additional
            .iter()
            .map(|(mount, disk)| DiskOverride {
                mount: mount.clone(),
                disk: disk.clone(),
            })
            .collect()
    }

    pub fn write(&self, doc: &mut DocumentMut) -> Vec<String> {
        let mut changes = Vec::new();
        if str_at(doc, &["disko", "mainDisk"]) != Some(self.main.as_str()) {
            doc["disko"]["mainDisk"] = toml_edit::value(self.main.as_str());
            changes.push(format!("disko.mainDisk = {}", self.main));
        }
        let wanted: Vec<(String, String)> = self
            .additional
            .iter()
            .filter_map(|(m, d)| d.as_ref().map(|d| (d.clone(), m.clone())))
            .collect();
        let current: Vec<(String, String)> = additional_disks(doc)
            .into_iter()
            .map(|(d, m)| (d, m.trim_end_matches('/').to_string()))
            .collect();
        if wanted != current {
            let mut t = Table::new();
            for (dev, mount) in &wanted {
                t.insert(dev, toml_edit::value(mount.as_str()));
            }
            match doc["disko"].as_table_like_mut() {
                Some(disko) if wanted.is_empty() => {
                    disko.remove("additionalDisks");
                }
                _ => doc["disko"]["additionalDisks"] = Item::Table(t),
            }
            changes.push("disko.additionalDisks".into());
        }
        changes
    }

    pub fn print(&self, disks: &[Disk]) {
        let describe = |dev: &str| {
            disks
                .iter()
                .find(|d| d.matches(dev))
                .map(Disk::describe)
                .unwrap_or_else(|| dev.to_string())
        };
        println!("  main disk  {}", describe(&self.main));
        for (mount, disk) in &self.additional {
            match disk {
                Some(d) => println!("  {mount}  {}", describe(d)),
                None => println!("  {mount}  not used: its files stay on the main disk"),
            }
        }
    }
}

pub fn resolve(
    doc: &DocumentMut,
    disk: Option<&str>,
    overrides: &[DiskOverride],
    disks: &[Disk],
    prompt: Option<&Prompt>,
    host: &str,
) -> Result<Layout> {
    let config = Layout::from_doc(doc);
    let mut layout = config.clone().with(disk, overrides);
    if disks.is_empty() {
        return Ok(layout);
    }
    let find = |dev: &str| disks.iter().position(|d| d.matches(dev));
    let list: String = disks
        .iter()
        .map(|d| format!("\n  {}", d.describe()))
        .collect();
    let mut problems = Vec::new();
    let mut used = Vec::new();

    match (find(&layout.main), disk, prompt) {
        (Some(i), _, _) => used.push(i),
        (None, Some(d), _) => problems.push(format!("--disk {d} is not a disk of {host}")),
        (None, None, Some(p)) => {
            let options: Vec<String> = disks.iter().map(Disk::describe).collect();
            let i = p.choose(
                &format!("Main disk (was {}, not on {host}; erased)", layout.main),
                &options,
                0,
            )?;
            layout.main = disks[i].path.clone();
            used.push(i);
        }
        (None, None, None) => problems.push(format!(
            "disko.mainDisk {} is not on {host}: pass --disk",
            layout.main
        )),
    }

    for (mount, dev) in layout.additional.iter_mut() {
        let Some(d) = dev.clone() else { continue };
        let given = overrides.iter().any(|o| o.mount == *mount);
        match find(&d) {
            Some(i) if !used.contains(&i) => {
                used.push(i);
                continue;
            }
            Some(_) if given => {
                problems.push(format!("{d} is given twice ({mount} and another disk)"));
                continue;
            }
            None if given => {
                problems.push(format!(
                    "--additional-disk {mount}={d}: not a disk of {host}"
                ));
                continue;
            }
            _ => {}
        }
        let Some(p) = prompt else {
            problems.push(format!(
                "disko.additionalDisks {d} ({mount}) is not free on {host}: pass --additional-disk {mount}=<disk> or {mount}=none"
            ));
            continue;
        };
        let free: Vec<usize> = (0..disks.len()).filter(|i| !used.contains(i)).collect();
        let mut options: Vec<String> = free.iter().map(|&i| disks[i].describe()).collect();
        options.push("Not used: its files stay on the main disk".into());
        let pick = p.choose(
            &format!("Disk for {mount} (was {d}, not free on {host}; erased when used)"),
            &options,
            0,
        )?;
        *dev = free.get(pick).map(|&i| {
            used.push(i);
            disks[i].path.clone()
        });
    }

    if !problems.is_empty() {
        bail!("{}\nDisks of {host}:{list}", problems.join("\n"));
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, id: &str) -> Disk {
        Disk {
            name: name.into(),
            size: 1_000_000_000_000,
            model: String::new(),
            path: id.into(),
            links: vec![format!("/dev/{name}"), id.into()],
        }
    }

    fn doc() -> DocumentMut {
        "[disko]\nenabled = true\nmainDisk = \"/dev/disk/by-id/old-main\"\n\n[disko.additionalDisks]\n\"/dev/disk/by-id/old-media\" = \"/var/neo/DATA/Media\"\n"
            .parse()
            .unwrap()
    }

    fn new_machine() -> Vec<Disk> {
        vec![
            disk("nvme0n1", "/dev/disk/by-id/nvme-new"),
            disk("sda", "/dev/disk/by-id/ata-new"),
        ]
    }

    #[test]
    fn override_parses_and_prints() {
        let o: DiskOverride = "/var/neo/DATA/Media/=/dev/sdb".parse().unwrap();
        assert_eq!(o.to_string(), "/var/neo/DATA/Media=/dev/sdb");
        let o: DiskOverride = "/x=none".parse().unwrap();
        assert_eq!(o.disk, None);
        assert!("x=/dev/sdb".parse::<DiskOverride>().is_err());
        assert!("/x=sdb".parse::<DiskOverride>().is_err());
        assert!("/x".parse::<DiskOverride>().is_err());
    }

    #[test]
    fn flags_map_every_disk() {
        let o = vec!["/var/neo/DATA/Media=/dev/sda".parse().unwrap()];
        let l = resolve(
            &doc(),
            Some("/dev/nvme0n1"),
            &o,
            &new_machine(),
            None,
            "box",
        )
        .unwrap();
        assert_eq!(l.main, "/dev/nvme0n1");
        assert_eq!(
            l.additional,
            [("/var/neo/DATA/Media".into(), Some("/dev/sda".into()))]
        );
    }

    #[test]
    fn missing_disks_without_a_prompt_fail_with_the_list() {
        let e = resolve(&doc(), None, &[], &new_machine(), None, "box")
            .unwrap_err()
            .to_string();
        assert!(e.contains("pass --disk"), "{e}");
        assert!(e.contains("--additional-disk /var/neo/DATA/Media="), "{e}");
        assert!(e.contains("/dev/disk/by-id/ata-new"), "{e}");
    }

    #[test]
    fn a_disk_is_not_used_twice() {
        let o = vec!["/var/neo/DATA/Media=/dev/nvme0n1".parse().unwrap()];
        let e = resolve(
            &doc(),
            Some("/dev/disk/by-id/nvme-new"),
            &o,
            &new_machine(),
            None,
            "box",
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("given twice"), "{e}");
    }

    #[test]
    fn present_disks_are_kept_and_nothing_is_checked_without_a_probe() {
        let same = vec![
            disk("sda", "/dev/disk/by-id/old-main"),
            disk("sdb", "/dev/disk/by-id/old-media"),
        ];
        let l = resolve(&doc(), None, &[], &same, None, "box").unwrap();
        assert_eq!(l, Layout::from_doc(&doc()));
        let l = resolve(&doc(), None, &[], &[], None, "box").unwrap();
        assert_eq!(l, Layout::from_doc(&doc()));
    }

    #[test]
    fn write_replaces_the_additional_disks() {
        let mut d = doc();
        let l = Layout {
            main: "/dev/disk/by-id/nvme-new".into(),
            additional: vec![("/var/neo/DATA/Media".into(), Some("/dev/sda".into()))],
        };
        assert_eq!(l.write(&mut d).len(), 2);
        assert_eq!(
            additional_disks(&d),
            [("/dev/sda".to_string(), "/var/neo/DATA/Media".to_string())]
        );
        assert!(l.write(&mut d).is_empty());
        let dropped = Layout {
            additional: vec![("/var/neo/DATA/Media".into(), None)],
            ..l
        };
        assert_eq!(dropped.write(&mut d), ["disko.additionalDisks"]);
        assert!(additional_disks(&d).is_empty());
        assert!(!d.to_string().contains("additionalDisks"));
    }
}
