use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

pub mod host;
pub mod image;
pub mod key;
pub mod qemu;
pub mod remote;
pub mod state;

pub use host::{HostFacts, VmStatus};
pub use key::{client_key_path, DiskKey};
pub use remote::{Runner, RunnerInstall};
pub use state::{parse_size, Phase, PortForward, VmMeta};

use crate::utils::backup::default_key;
use crate::utils::fsutil::{write_private, TempDir};
use crate::utils::locks::{LockGuard, LockManager, LockSpec, OpInfo};
use crate::utils::ssh::{key_body, Login};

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

pub fn open(spec: &str) -> Result<Box<dyn VmHost>> {
    Ok(Box::new(Runner::open(spec)?))
}

pub fn client_lock(host: &str, name: &str) -> Result<LockGuard> {
    LockManager::system()
        .try_acquire(
            &LockSpec::vm(&format!("{host}/{name}")),
            &OpInfo::new("vm-restore", format!("Restore into VM {name} on {host}")),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct VmSpec {
    pub name: String,
    pub machine: String,
    pub memory: u64,
    pub cores: u32,
    pub disk_size: u64,
    #[serde(default)]
    pub ssh_port: Option<u16>,
    #[serde(default)]
    pub forwards: Vec<PortForward>,
    #[serde(default)]
    pub backup_dir: Option<String>,
    pub admin_public_key: String,
    #[serde(default)]
    pub original: Option<String>,
    #[serde(default)]
    pub host_key: Option<String>,
    #[serde(skip)]
    pub admin_key: Option<PathBuf>,
    #[serde(skip)]
    pub key_recipients: Vec<String>,
}

#[derive(clap::Subcommand, Debug)]
pub enum VmAction {
    /// The restore VMs on a host (default: this computer and every host you
    /// made one on), with phase, state, SSH port and uptime.
    List {
        /// local, user@host[:port] or an ssh_config alias.
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Start a VM from its encrypted disk. The disk key comes from the age
    /// file on the host (or on this computer) and opens with your admin key.
    Start {
        name: String,
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// Start even when the original machine answers over SSH.
        #[arg(long)]
        force: bool,
        /// Admin ssh-ed25519 private key that opens the disk key
        /// (default: ~/.ssh/id_ed25519).
        #[arg(long)]
        key: Vec<PathBuf>,
    },
    /// Shut the VM down (ACPI power button, up to 180 s, then off).
    Stop {
        name: String,
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// Turn it off at once, without a shutdown.
        #[arg(long)]
        now: bool,
    },
    /// Delete the VM for good: stop it, delete its encrypted disk, its state
    /// and both copies of its key file.
    Rm {
        name: String,
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// The VM's serial console (Ctrl-] leaves it).
    Console {
        name: String,
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
    },
    /// SSH into the VM (as homeserver), through the host. The host key must be
    /// the machine's escrowed one.
    Ssh {
        name: String,
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// Log in as this user.
        #[arg(long, default_value = "homeserver")]
        user: String,
        /// Command to run instead of a shell.
        #[arg(last = true)]
        command: Vec<String>,
    },
}

#[derive(clap::Subcommand, Debug)]
pub enum VmHostAction {
    Preflight {
        #[arg(long)]
        spec: String,
        #[arg(long)]
        require_linger: bool,
    },
    Create {
        #[arg(long)]
        spec: String,
        #[arg(long)]
        runtime: String,
    },
    Start {
        name: String,
    },
    Stop {
        name: String,
        #[arg(long)]
        now: bool,
    },
    Rm {
        name: String,
    },
    List,
    Key {
        name: String,
    },
    Console {
        name: String,
    },
}

fn parse_spec(json: &str) -> Result<VmSpec> {
    serde_json::from_str(json).context("parse --spec")
}

pub fn host_run(action: VmHostAction) -> Result<()> {
    match action {
        VmHostAction::Preflight {
            spec,
            require_linger,
        } => {
            let facts = host::preflight(&parse_spec(&spec)?, require_linger)?;
            println!("{}", serde_json::to_string(&facts)?);
            Ok(())
        }
        VmHostAction::Create { spec, runtime } => host::create(&parse_spec(&spec)?, &runtime),
        VmHostAction::Start { name } => host::start(&name),
        VmHostAction::Stop { name, now } => host::stop(&name, now),
        VmHostAction::Rm { name } => host::rm(&name),
        VmHostAction::List => {
            println!("{}", serde_json::to_string(&host::list()?)?);
            Ok(())
        }
        VmHostAction::Key { name } => host::key(&name),
        VmHostAction::Console { name } => host::console(&name),
    }
}

fn candidate_hosts() -> Vec<String> {
    let mut hosts = vec![remote::LOCAL.to_string()];
    for h in key::known_hosts() {
        if !hosts.contains(&h) {
            hosts.push(h);
        }
    }
    hosts
}

pub fn host_for(name: &str, on: Option<&str>) -> Result<Runner> {
    if let Some(on) = on {
        return Runner::open(on);
    }
    let hosts = key::hosts_with(name);
    match hosts.as_slice() {
        [one] => Runner::open(one),
        [] => {
            let local = Runner::open(remote::LOCAL)?;
            if local.status(name).is_ok() {
                return Ok(local);
            }
            bail!("no VM named {name} is known here: give its host with --on HOST")
        }
        many => bail!(
            "VMs named {name} exist on {}: pick one with --on HOST",
            many.join(", ")
        ),
    }
}

pub fn run(action: VmAction) -> Result<()> {
    match action {
        VmAction::List { on, json } => list(on.as_deref(), json),
        VmAction::Start {
            name,
            on,
            force,
            key,
        } => start(&name, on.as_deref(), force, &key),
        VmAction::Stop { name, on, now } => {
            let host = host_for(&name, on.as_deref())?;
            host.stop(&name, now)
        }
        VmAction::Rm { name, on, yes } => rm(&name, on.as_deref(), yes),
        VmAction::Console { name, on } => host_for(&name, on.as_deref())?.console(&name),
        VmAction::Ssh {
            name,
            on,
            user,
            command,
        } => ssh(&name, on.as_deref(), &user, &command),
    }
}

fn uptime(since: Option<i64>) -> String {
    let Some(s) = since else {
        return "-".into();
    };
    let secs = (crate::utils::time::now_epoch() - s).max(0);
    match secs {
        s if s >= 86_400 => format!("{}d {}h", s / 86_400, (s % 86_400) / 3600),
        s if s >= 3600 => format!("{}h {}m", s / 3600, (s % 3600) / 60),
        s => format!("{}m", s / 60),
    }
}

fn list(on: Option<&str>, json: bool) -> Result<()> {
    let hosts = match on {
        Some(h) => vec![h.to_string()],
        None => candidate_hosts(),
    };
    let mut rows: Vec<(String, VmStatus)> = Vec::new();
    for h in &hosts {
        match Runner::open(h).and_then(|host| host.list()) {
            Ok(vms) => rows.extend(vms.into_iter().map(|v| (h.clone(), v))),
            Err(e) if on.is_some() => return Err(e),
            Err(e) => crate::say_warn_err!("{h}: {e:#}"),
        }
    }
    if json {
        let docs: Vec<serde_json::Value> = rows
            .iter()
            .map(|(h, v)| {
                let mut d = serde_json::to_value(v).unwrap_or_default();
                d["host"] = serde_json::Value::String(h.clone());
                d
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&docs)?);
        return Ok(());
    }
    if rows.is_empty() {
        println!("No restore VMs on {}.", hosts.join(", "));
        return Ok(());
    }
    println!(
        "{:<20} {:<16} {:<11} {:<10} {:<6} UPTIME",
        "HOST", "NAME", "PHASE", "STATE", "SSH"
    );
    for (h, v) in &rows {
        let state = if v.running() { "running" } else { "stopped" };
        println!(
            "{:<20} {:<16} {:<11} {:<10} {:<6} {}",
            h,
            v.meta.name,
            v.meta.phase.as_str(),
            state,
            v.meta.ssh_port,
            uptime(v.since)
        );
    }
    Ok(())
}

pub fn original_answers(meta: &VmMeta) -> Option<String> {
    let original = meta.original.as_deref()?;
    let login = Login::new(original, None, false);
    let mut c = Command::new("ssh-keyscan");
    c.args(["-T", "10", "-t", "ed25519"]);
    if let Some(p) = &login.port {
        c.args(["-p", p]);
    }
    let out = c.arg(login.host()).output().ok()?;
    let found = String::from_utf8_lossy(&out.stdout);
    let keys: Vec<String> = found
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(' ').map(|(_, k)| key_body(k)))
        .filter(|k| !k.is_empty())
        .collect();
    if keys.is_empty() {
        return None;
    }
    match &meta.host_key {
        Some(recorded) => keys
            .iter()
            .any(|k| *k == key_body(recorded))
            .then(|| format!("{original} answers with the machine's own host key")),
        None => Some(format!("{original} answers over SSH")),
    }
}

fn identities(keys: &[PathBuf]) -> Vec<PathBuf> {
    if keys.is_empty() {
        default_key().into_iter().collect()
    } else {
        keys.to_vec()
    }
}

fn start(name: &str, on: Option<&str>, force: bool, keys: &[PathBuf]) -> Result<()> {
    let host = host_for(name, on)?;
    let vm = host.status(name)?;
    if vm.running() {
        bail!("{name} runs already on {}", host.label());
    }
    if vm.meta.phase == Phase::Installing {
        bail!(
            "the restore into {name} did not finish: neo vm rm {name} --on {}, then restore again",
            host.label()
        );
    }
    if !force {
        match original_answers(&vm.meta) {
            Some(why) => bail!(
                "{why}: the original is still alive, so two copies would run. Stop it first, or pass --force"
            ),
            None if vm.meta.original.is_none() => crate::say_warn!(
                "no address of the original is recorded, so nobody checked that it is down"
            ),
            None => {}
        }
    }
    let ids = identities(keys);
    let key = match host.key_file(name) {
        Ok(cipher) if !cipher.is_empty() => DiskKey::decrypt(&cipher, &ids)?,
        _ => {
            let path = key::client_key_path(host.label(), name)?;
            crate::say_warn!(
                "the key file on {} is missing; using {}",
                host.label(),
                path.display()
            );
            DiskKey::load(&path, &ids)?
        }
    };
    println!("Starting {name} on {} …", host.label());
    host.start(name, &key)?;
    crate::say_ok!(
        "{name} runs on {}. Log in: neo vm ssh {name} --on {}",
        host.label(),
        host.label()
    );
    Ok(())
}

fn rm(name: &str, on: Option<&str>, yes: bool) -> Result<()> {
    let host = host_for(name, on)?;
    if !yes {
        crate::utils::command::confirm(&format!(
            "This deletes the VM {name} on {} for good: its encrypted disk, its state and its key files.",
            host.label()
        ))?;
    }
    match host.rm(name) {
        Ok(()) => {}
        Err(e) if key::client_key_path(host.label(), name).is_ok_and(|p| p.exists()) => {
            crate::say_warn!("{e:#}");
        }
        Err(e) => return Err(e),
    }
    key::remove_client_key(host.label(), name)?;
    crate::say_ok!("{name} removed from {}", host.label());
    Ok(())
}

fn ssh(name: &str, on: Option<&str>, user: &str, command: &[String]) -> Result<()> {
    let host = host_for(name, on)?;
    let vm = host.status(name)?;
    if !vm.running() {
        bail!("{name} is not running: neo vm start {name}");
    }
    let tmp = TempDir::new("neo-vm-ssh")?;
    let known = match &vm.meta.host_key {
        Some(k) => {
            let path = tmp.join("known_hosts");
            let line = format!("[127.0.0.1]:{} {}\n", vm.meta.ssh_port, key_body(k));
            write_private(&path, line.as_bytes())?;
            Some(path)
        }
        None => None,
    };
    let status = host
        .guest_ssh(&vm, user, known.as_deref(), command)
        .status()
        .context("run ssh")?;
    drop(tmp);
    std::io::stdout().flush()?;
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_keeps_client_paths_off_the_wire() {
        let spec = VmSpec {
            name: "wohlen".into(),
            machine: "wohlen".into(),
            memory: 8 << 30,
            cores: 4,
            disk_size: 128 << 30,
            admin_public_key: "ssh-ed25519 AAAA".into(),
            admin_key: Some(PathBuf::from("/home/me/.ssh/id_ed25519")),
            key_recipients: vec!["ssh-ed25519 AAAA".into()],
            ..VmSpec::default()
        };
        let json = serde_json::to_string(&spec).unwrap();
        assert!(
            !json.contains("id_ed25519") && !json.contains("ecipients"),
            "{json}"
        );
        let back: VmSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back.memory, 8 << 30);
        assert!(back.admin_key.is_none());
    }
}
