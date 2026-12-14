//! Devices of the server that a container can get (`ui.widget = "hostDevices"`):
//! serial adapters (Zigbee, Z-Wave, Thread sticks) by their stable `/dev/serial/by-id`
//! name, serial ports without one, and GPU render nodes.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct HostDevice {
    pub path: String,
    pub label: String,
    pub kind: &'static str,
    pub target: String,
}

const SERIAL_PREFIXES: [&str; 3] = ["ttyUSB", "ttyACM", "ttyAMA"];

pub fn list(root: &Path) -> Vec<HostDevice> {
    let dev = root.join("dev");
    let mut out = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for (name, path) in sorted_entries(&dev.join("serial/by-id")) {
        let Ok(target) = fs::canonicalize(&path) else {
            continue;
        };
        let target_name = file_name(&target);
        seen.insert(dev.join(&target_name));
        out.push(HostDevice {
            path: format!("/dev/serial/by-id/{name}"),
            label: serial_label(&name),
            kind: "serial",
            target: format!("/dev/{target_name}"),
        });
    }

    for (name, path) in sorted_entries(&dev) {
        if !SERIAL_PREFIXES.iter().any(|p| name.starts_with(p)) || seen.contains(&path) {
            continue;
        }
        out.push(HostDevice {
            path: format!("/dev/{name}"),
            label: "Serial port".into(),
            kind: "serial",
            target: format!("/dev/{name}"),
        });
    }

    for (name, _) in sorted_entries(&dev.join("dri")) {
        if !name.starts_with("renderD") {
            continue;
        }
        out.push(HostDevice {
            path: format!("/dev/dri/{name}"),
            label: "Graphics card (video encoding)".into(),
            kind: "gpu",
            target: format!("/dev/dri/{name}"),
        });
    }

    out
}

fn sorted_entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    v.sort();
    v
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn serial_label(name: &str) -> String {
    let rest = name.split_once('-').map(|(_, r)| r).unwrap_or(name);
    let rest = match rest.rfind("-if") {
        Some(i) => &rest[..i],
        None => rest,
    };
    let mut parts: Vec<&str> = rest.split('_').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 3 {
        parts.pop();
    }
    let label = parts.join(" ");
    if label.is_empty() {
        name.to_string()
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::fsutil::TempDir;
    use std::os::unix::fs::symlink;

    #[test]
    fn serial_label_keeps_vendor_and_model() {
        assert_eq!(
            serial_label("usb-ITead_Sonoff_Zigbee_3.0_USB_Dongle_Plus_c0e8eb2f-if00-port0"),
            "ITead Sonoff Zigbee 3.0 USB Dongle Plus"
        );
        assert_eq!(
            serial_label("usb-dresden_elektronik_ingenieurtechnik_GmbH_ConBee_II_DE2612345-if00"),
            "dresden elektronik ingenieurtechnik GmbH ConBee II"
        );
        assert_eq!(serial_label("usb-Silicon_Labs-if00"), "Silicon Labs");
    }

    #[test]
    fn lists_by_id_once_then_bare_ports_then_gpus() {
        let tmp = TempDir::new("neo-host-devices").unwrap();
        let root = tmp.path();
        let dev = root.join("dev");
        fs::create_dir_all(dev.join("serial/by-id")).unwrap();
        fs::create_dir_all(dev.join("dri")).unwrap();
        for n in ["ttyUSB0", "ttyACM0", "ttyS0", "null"] {
            fs::write(dev.join(n), "").unwrap();
        }
        fs::write(dev.join("dri/renderD128"), "").unwrap();
        fs::write(dev.join("dri/card0"), "").unwrap();
        symlink(
            "../../ttyUSB0",
            dev.join("serial/by-id/usb-ITead_Sonoff_Zigbee_abc-if00-port0"),
        )
        .unwrap();
        symlink("../../gone", dev.join("serial/by-id/usb-Dead_Stick_x-if00")).unwrap();

        let got: Vec<(String, String, &str)> = list(root)
            .into_iter()
            .map(|d| (d.path, d.target, d.kind))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "/dev/serial/by-id/usb-ITead_Sonoff_Zigbee_abc-if00-port0".into(),
                    "/dev/ttyUSB0".into(),
                    "serial"
                ),
                ("/dev/ttyACM0".into(), "/dev/ttyACM0".into(), "serial"),
                (
                    "/dev/dri/renderD128".into(),
                    "/dev/dri/renderD128".into(),
                    "gpu"
                ),
            ]
        );
    }

    #[test]
    fn missing_dev_lists_nothing() {
        let tmp = TempDir::new("neo-host-devices-empty").unwrap();
        assert!(list(tmp.path()).is_empty());
    }
}
