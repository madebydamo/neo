use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub const PORT_FIRST: u16 = 22220;
pub const PORT_LAST: u16 = 22299;
const HOST_CONFIG: &str = "/etc/neo/vm-host.json";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Installing,
    Installed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Installing => "installing",
            Phase::Installed => "installed",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortForward {
    pub host: u16,
    pub guest: u16,
}

impl FromStr for PortForward {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let (h, g) = s
            .split_once(':')
            .ok_or("HOST:GUEST, e.g. 8443:443 (ports)")?;
        let port = |p: &str| {
            p.parse::<u16>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or(format!("{p}: not a port (1-65535)"))
        };
        Ok(PortForward {
            host: port(h)?,
            guest: port(g)?,
        })
    }
}

impl std::fmt::Display for PortForward {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.host, self.guest)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VmMeta {
    pub name: String,
    pub machine: String,
    pub phase: Phase,
    pub memory_mib: u64,
    pub cores: u32,
    pub disk_size: u64,
    pub ssh_port: u16,
    #[serde(default)]
    pub forwards: Vec<PortForward>,
    pub runtime: String,
    #[serde(default)]
    pub original: Option<String>,
    #[serde(default)]
    pub host_key: Option<String>,
    pub created: i64,
}

pub fn validate_name(name: &str) -> Result<()> {
    let ok = name.len() <= 48
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        bail!("VM name {name:?}: use lowercase letters, digits and -, starting with a letter or digit (at most 48)");
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostConfig {
    state_dir: String,
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .context("HOME is not set")
}

pub fn state_root() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("NEO_VM_STATE_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    if Path::new(HOST_CONFIG).exists() {
        let c: HostConfig = crate::utils::fsutil::read_json(Path::new(HOST_CONFIG))?;
        return Ok(PathBuf::from(c.state_dir));
    }
    let base = match std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
        Some(d) if d.is_absolute() => d,
        _ => home()?.join(".local/state"),
    };
    Ok(base.join("neo/vm"))
}

pub fn user_runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(d) if d.is_absolute() => d,
        _ => {
            use std::os::unix::fs::MetadataExt;
            let uid = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
            PathBuf::from(format!("/run/user/{uid}"))
        }
    }
}

pub fn runtime_root() -> PathBuf {
    user_runtime_dir().join("neo-vm")
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub state: PathBuf,
    pub run: PathBuf,
    pub name: String,
}

impl Paths {
    pub fn new(name: &str) -> Result<Paths> {
        validate_name(name)?;
        Ok(Paths {
            state: state_root()?.join(name),
            run: runtime_root().join(name),
            name: name.to_string(),
        })
    }

    pub fn disk(&self) -> PathBuf {
        self.state.join("disk.qcow2")
    }

    pub fn efi_vars(&self) -> PathBuf {
        self.state.join("efi-vars.fd")
    }

    pub fn meta(&self) -> PathBuf {
        self.state.join("vm.json")
    }

    pub fn key_age(&self) -> PathBuf {
        self.state.join(format!("{}.key.age", self.name))
    }

    pub fn runtime_link(&self) -> PathBuf {
        self.state.join("runtime")
    }

    pub fn qmp(&self) -> PathBuf {
        self.run.join("qmp.sock")
    }

    pub fn console(&self) -> PathBuf {
        self.run.join("console.sock")
    }

    pub fn console_log(&self) -> PathBuf {
        self.run.join("console.log")
    }

    pub fn qemu_log(&self) -> PathBuf {
        self.run.join("qemu.log")
    }

    pub fn key(&self) -> PathBuf {
        self.run.join("disk.key")
    }

    pub fn load(&self) -> Result<VmMeta> {
        if !self.meta().exists() {
            bail!("there is no VM named {} on this host", self.name);
        }
        crate::utils::fsutil::read_json(&self.meta())
    }

    pub fn save(&self, meta: &VmMeta) -> Result<()> {
        let json = serde_json::to_vec_pretty(meta)?;
        crate::utils::fsutil::write_atomic(&self.meta(), &json, Some(0o600))
    }
}

pub fn private_dir(dir: &Path) -> Result<()> {
    if let Some(parent) = dir.parent().filter(|p| !p.exists()) {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                .with_context(|| format!("chmod {}", dir.display()))
        }
        Err(e) => Err(e).with_context(|| format!("create {}", dir.display())),
    }
}

pub fn all_metas() -> Result<Vec<VmMeta>> {
    let root = state_root()?;
    let rd = match fs::read_dir(&root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", root.display())),
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if validate_name(&name).is_err() || !e.path().join("vm.json").exists() {
            continue;
        }
        match crate::utils::fsutil::read_json::<VmMeta>(&e.path().join("vm.json")) {
            Ok(m) => out.push(m),
            Err(err) => crate::say_warn_err!("skipping {}: {err:#}", e.path().display()),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn port_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub fn used_ports(metas: &[VmMeta]) -> BTreeSet<u16> {
    metas
        .iter()
        .flat_map(|m| std::iter::once(m.ssh_port).chain(m.forwards.iter().map(|f| f.host)))
        .collect()
}

pub fn pick_port(used: &BTreeSet<u16>, free: impl Fn(u16) -> bool) -> Option<u16> {
    (PORT_FIRST..=PORT_LAST).find(|p| !used.contains(p) && free(*p))
}

pub fn parse_size(s: &str) -> Result<u64> {
    let t = s.trim();
    let split = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: u64 = num
        .parse()
        .with_context(|| format!("{s}: give a size such as 8G or 512M"))?;
    let shift = match unit
        .trim()
        .trim_end_matches(['i', 'B'])
        .to_ascii_uppercase()
        .as_str()
    {
        "" => 0,
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        u => bail!("{s}: unknown unit {u:?} (K, M, G or T)"),
    };
    n.checked_mul(1u64 << shift)
        .filter(|v| *v > 0)
        .with_context(|| format!("{s}: not a usable size"))
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 || v.fract() == 0.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(name: &str, port: u16) -> VmMeta {
        VmMeta {
            name: name.into(),
            machine: "wohlen".into(),
            phase: Phase::Installing,
            memory_mib: 8192,
            cores: 4,
            disk_size: 128 << 30,
            ssh_port: port,
            forwards: vec![PortForward {
                host: 8443,
                guest: 443,
            }],
            runtime: "/nix/store/x-neo-vm-runtime".into(),
            original: Some("homeserver@wohlen".into()),
            host_key: Some("ssh-ed25519 AAAA".into()),
            created: 1_765_000_000,
        }
    }

    #[test]
    fn meta_round_trips_with_camel_case_keys() {
        let m = meta("devcopy", 22220);
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"sshPort\":22220"), "{json}");
        assert!(json.contains("\"phase\":\"installing\""), "{json}");
        let back: VmMeta = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn port_choice_skips_used_and_busy_ports() {
        let used = used_ports(&[meta("a", 22220), meta("b", 22221)]);
        assert_eq!(pick_port(&used, |_| true), Some(22222));
        assert_eq!(pick_port(&used, |p| p != 22222), Some(22223));
        assert_eq!(pick_port(&used, |_| false), None);
        assert!(used.contains(&8443));
    }

    #[test]
    fn names() {
        for ok in ["wohlen", "dev-copy", "0a"] {
            validate_name(ok).unwrap();
        }
        for bad in ["", "-x", "Wohlen", "a/b", "a.b", "../x"] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("8G").unwrap(), 8 << 30);
        assert_eq!(parse_size("512M").unwrap(), 512 << 20);
        assert_eq!(parse_size("128GiB").unwrap(), 128 << 30);
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert!(parse_size("8X").is_err());
        assert!(parse_size("G").is_err());
        assert!(parse_size("0G").is_err());
        assert_eq!(human_size(8 << 30), "8 GiB");
    }

    #[test]
    fn forwards() {
        assert_eq!(
            "8443:443".parse::<PortForward>().unwrap(),
            PortForward {
                host: 8443,
                guest: 443
            }
        );
        assert!("8443".parse::<PortForward>().is_err());
        assert!("0:443".parse::<PortForward>().is_err());
        assert_eq!(
            "8443:443".parse::<PortForward>().unwrap().to_string(),
            "8443:443"
        );
    }
}
