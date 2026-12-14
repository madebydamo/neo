use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::image;
use super::key::DiskKey;
use super::qemu::{self, Boot, Qmp, Runtime};
use super::state::{
    all_metas, human_size, pick_port, port_free, private_dir, state_root, used_ports,
    user_runtime_dir, Paths, Phase, VmMeta,
};
use super::VmSpec;
use crate::utils::command::check_output;
use crate::utils::fsutil::write_private;
use crate::utils::locks::{LockGuard, LockManager, LockSpec, OpInfo};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostFacts {
    pub mem_available: u64,
    pub cpus: u32,
    pub disk_free: u64,
    pub plain_swap: bool,
    pub ssh_port: u16,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub facts: HostFacts,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VmStatus {
    #[serde(flatten)]
    pub meta: VmMeta,
    pub state: String,
    pub since: Option<i64>,
}

impl VmStatus {
    pub fn running(&self) -> bool {
        is_up(&self.state)
    }
}

pub fn user_systemd(program: &str) -> Command {
    let mut c = Command::new(program);
    let run = user_runtime_dir();
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        c.env("XDG_RUNTIME_DIR", &run);
    }
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        c.env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", run.join("bus").display()),
        );
    }
    c
}

fn is_up(state: &str) -> bool {
    matches!(
        state,
        "active" | "activating" | "reloading" | "deactivating"
    )
}

pub fn unit_state(name: &str) -> (String, Option<i64>) {
    let out = user_systemd("systemctl")
        .args([
            "--user",
            "show",
            "--timestamp=unix",
            "-p",
            "ActiveState",
            "-p",
            "ActiveEnterTimestamp",
        ])
        .arg(format!("{}.service", qemu::unit_name(name)))
        .output();
    let text = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => return ("unknown".into(), None),
    };
    let mut state = "unknown".to_string();
    let mut since = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("ActiveState=") {
            state = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("ActiveEnterTimestamp=@") {
            since = v.trim().parse().ok();
        }
    }
    if !is_up(&state) {
        since = None;
    }
    (state, since)
}

fn running(name: &str) -> bool {
    is_up(&unit_state(name).0)
}

fn lock(name: &str, kind: &str, label: String) -> Result<LockGuard> {
    LockManager::system()
        .try_acquire(&LockSpec::vm(name), &OpInfo::new(kind, label))
        .map_err(|e| anyhow!("{e}"))
}

struct KeyFile(PathBuf);

impl KeyFile {
    fn write(path: &Path, key: &DiskKey) -> Result<KeyFile> {
        write_private(path, key.expose().as_bytes())?;
        Ok(KeyFile(path.to_path_buf()))
    }
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        shred(&self.0);
    }
}

fn shred(path: &Path) {
    if path.exists() {
        let _ = Command::new("shred").args(["-u", "-z"]).arg(path).status();
        let _ = fs::remove_file(path);
    }
}

fn read_line(input: &mut impl BufRead) -> Result<Option<String>> {
    let mut line = String::new();
    if input.read_line(&mut line).context("read stdin")? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_string()))
}

fn tail(path: &Path, lines: usize) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

fn wait_running(paths: &Paths, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        if paths.qmp().exists() {
            if let Ok(status) = Qmp::connect(&paths.qmp()).and_then(|mut q| q.status()) {
                if status == "running" {
                    return Ok(());
                }
            }
        }
        if !running(&paths.name) {
            bail!(
                "QEMU for {} stopped while starting:\n{}",
                paths.name,
                tail(&paths.qemu_log(), 20)
            );
        }
        if start.elapsed() > timeout {
            bail!(
                "QEMU for {} did not report running within {} s:\n{}",
                paths.name,
                timeout.as_secs(),
                tail(&paths.qemu_log(), 20)
            );
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn wait_stopped(name: &str, timeout: Duration) -> bool {
    crate::utils::ssh::poll_until(timeout, Duration::from_millis(500), || !running(name))
}

fn launch(rt: &Runtime, meta: &VmMeta, paths: &Paths, boot: &Boot, key: &DiskKey) -> Result<()> {
    if running(&meta.name) {
        bail!("{} runs already", meta.name);
    }
    private_dir(&paths.run)?;
    for stale in [paths.qmp(), paths.console(), paths.qemu_log()] {
        let _ = fs::remove_file(stale);
    }
    let _key = KeyFile::write(&paths.key(), key)?;
    let argv = qemu::argv(rt, meta, paths, boot);
    let out = qemu::systemd_run(&argv, meta, paths)
        .output()
        .context("run systemd-run --user")?;
    check_output(out, "systemd-run --user")?;
    wait_running(paths, Duration::from_secs(90))
}

pub fn stop_vm(paths: &Paths, graceful: bool) -> Result<bool> {
    let name = paths.name.as_str();
    let was = running(name);
    if was && graceful {
        if let Ok(mut q) = Qmp::connect(&paths.qmp()) {
            let _ = q.execute("system_powerdown");
        }
        eprintln!("Waiting up to 180 s for {name} to shut down …");
        wait_stopped(name, Duration::from_secs(180));
    }
    if running(name) {
        if let Ok(mut q) = Qmp::connect(&paths.qmp()) {
            let _ = q.execute("quit");
        }
        wait_stopped(name, Duration::from_secs(15));
    }
    if running(name) {
        let _ = user_systemd("systemctl")
            .args(["--user", "stop"])
            .arg(format!("{}.service", qemu::unit_name(name)))
            .status();
        wait_stopped(name, Duration::from_secs(40));
    }
    if running(name) {
        bail!("{name} does not stop");
    }
    shred(&paths.key());
    if paths.run.exists() {
        fs::remove_dir_all(&paths.run)
            .with_context(|| format!("remove {}", paths.run.display()))?;
    }
    Ok(was)
}

fn remove_all(paths: &Paths, keep_image: bool) -> Result<()> {
    stop_vm(paths, false)?;
    if !keep_image && paths.state.exists() {
        fs::remove_dir_all(&paths.state)
            .with_context(|| format!("remove {}", paths.state.display()))?;
    }
    Ok(())
}

fn gc_root(link: &Path, store_path: &str) {
    let ok = Command::new("nix-store")
        .arg("--add-root")
        .arg(link)
        .args(["--realise", store_path])
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        crate::say_warn_err!("could not protect {store_path} from garbage collection");
    }
}

fn read_meminfo(field: &str) -> u64 {
    fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kib| kib * 1024)
        .unwrap_or(0)
}

fn free_disk(dir: &Path) -> u64 {
    let mut probe = dir.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return 0;
        }
    }
    Command::new("df")
        .args(["-B1", "--output=avail"])
        .arg(&probe)
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .nth(1)
                .and_then(|l| l.trim().parse().ok())
        })
        .unwrap_or(0)
}

fn unprotected_swap() -> Vec<String> {
    let text = fs::read_to_string("/proc/swaps").unwrap_or_default();
    text.lines()
        .skip(1)
        .filter_map(|l| l.split_whitespace().next())
        .filter(|dev| {
            if dev.starts_with("/dev/zram") {
                return false;
            }
            let real = fs::canonicalize(dev).unwrap_or_else(|_| PathBuf::from(dev));
            let base = real
                .file_name()
                .map(|b| b.to_string_lossy().into_owned())
                .unwrap_or_default();
            !(base.starts_with("dm-")
                && fs::read_to_string(format!("/sys/block/{base}/dm/uuid"))
                    .is_ok_and(|u| u.starts_with("CRYPT-")))
        })
        .map(str::to_string)
        .collect()
}

fn lingering() -> bool {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default();
    if !user.is_empty() && Path::new("/var/lib/systemd/linger").join(&user).exists() {
        return true;
    }
    Command::new("loginctl")
        .args(["show-user", &user, "-p", "Linger", "--value"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "yes")
}

pub fn preflight(spec: &VmSpec, require_linger: bool) -> Result<Preflight> {
    let root = state_root()?;
    let swap = unprotected_swap();
    let mut f = Preflight {
        facts: HostFacts {
            mem_available: read_meminfo("MemAvailable:"),
            cpus: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            disk_free: free_disk(&root),
            plain_swap: !swap.is_empty(),
            ssh_port: 0,
        },
        ..Preflight::default()
    };
    let user = std::env::var("USER").unwrap_or_else(|_| "$USER".into());
    let arch = std::env::consts::ARCH;
    if arch != "x86_64" {
        f.errors.push(format!(
            "this host is {arch}: restore VMs run on x86_64 hosts only"
        ));
    }
    let nix = Command::new("nix-store")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !nix {
        f.errors
            .push("Nix is missing on this host: install it (https://nixos.org/download)".into());
    }
    let kvm = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok();
    if !kvm {
        f.errors.push(format!(
            "/dev/kvm is missing or not writable for {user}: turn on virtualization in the firmware, then: sudo usermod -aG kvm {user} (and log in again)"
        ));
    }
    if !lingering() {
        let msg = format!(
            "lingering is off for {user}, so the VM stops when the last login session ends: sudo loginctl enable-linger {user}"
        );
        if require_linger {
            f.errors.push(msg);
        } else {
            f.warnings.push(msg);
        }
    }
    let want = spec.memory;
    if want + 2 * GIB > f.facts.mem_available {
        f.errors.push(format!(
            "the VM wants {} of RAM, but this host has {} available (2 GiB stay for the host): give less with --memory",
            human_size(want),
            human_size(f.facts.mem_available)
        ));
    }
    if spec.cores > f.facts.cpus {
        f.errors.push(format!(
            "the VM wants {} cores, this host has {}: give fewer with --cores",
            spec.cores, f.facts.cpus
        ));
    }
    if !swap.is_empty() {
        f.warnings.push(format!(
            "this host swaps to {} without encryption: parts of the VM's memory can land there",
            swap.join(", ")
        ));
    }
    let paths = Paths::new(&spec.name)?;
    if paths.state.exists() {
        f.errors.push(format!(
            "a VM named {} exists on this host already: neo vm rm {}",
            spec.name, spec.name
        ));
    }
    if let Some(dir) = &spec.backup_dir {
        if !Path::new(dir).is_dir() {
            f.errors
                .push(format!("--backup-dir {dir} is not a folder on this host"));
        }
    }
    let metas = all_metas()?;
    let used = used_ports(&metas);
    match spec.ssh_port {
        Some(p) if used.contains(&p) || !port_free(p) => {
            f.errors.push(format!("port {p} is in use on this host"));
        }
        Some(p) => f.facts.ssh_port = p,
        None => match pick_port(&used, port_free) {
            Some(p) => f.facts.ssh_port = p,
            None => f
                .errors
                .push("no free port in 22220–22299 on this host: give one with --ssh-port".into()),
        },
    }
    for fw in &spec.forwards {
        if used.contains(&fw.host) || !port_free(fw.host) {
            f.errors.push(format!(
                "port {} (--forward) is in use on this host",
                fw.host
            ));
        }
    }
    Ok(f)
}

fn decode_cipher(line: Option<String>) -> Result<Vec<u8>> {
    let line = line.context("no key file on stdin")?;
    base64::engine::general_purpose::STANDARD
        .decode(line.trim())
        .context("the key file on stdin is not base64")
}

fn say(line: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()?;
    Ok(())
}

pub fn create(spec: &VmSpec, runtime: &str) -> Result<()> {
    let paths = Paths::new(&spec.name)?;
    let _lock = lock(
        &spec.name,
        "vm-create",
        format!("Restore into VM {}", spec.name),
    )?;
    if paths.state.exists() {
        bail!(
            "a VM named {} exists on this host already: neo vm rm {}",
            spec.name,
            spec.name
        );
    }
    let rt = Runtime::new(runtime)?;
    let mut input = io::stdin().lock();
    let key = DiskKey::parse(&read_line(&mut input)?.context("no disk key on stdin")?)?;
    let cipher = decode_cipher(read_line(&mut input)?)?;
    let metas = all_metas()?;
    let used = used_ports(&metas);
    for fw in &spec.forwards {
        if used.contains(&fw.host) || !port_free(fw.host) {
            bail!("port {} (--forward) is in use on this host", fw.host);
        }
    }
    let ssh_port = match spec.ssh_port {
        Some(p) if used.contains(&p) || !port_free(p) => bail!("port {p} is in use on this host"),
        Some(p) => p,
        None => pick_port(&used, port_free).context("no free port in 22220–22299")?,
    };
    let meta = VmMeta {
        name: spec.name.clone(),
        machine: spec.machine.clone(),
        phase: Phase::Installing,
        memory_mib: (spec.memory / MIB).max(1),
        cores: spec.cores,
        disk_size: spec.disk_size,
        ssh_port,
        forwards: spec.forwards.clone(),
        runtime: runtime.to_string(),
        original: spec.original.clone(),
        host_key: spec.host_key.clone(),
        created: crate::utils::time::now_epoch(),
    };
    let made = (|| -> Result<()> {
        private_dir(&paths.state)?;
        write_private(&paths.key_age(), &cipher)?;
        let vars = fs::read(rt.ovmf_vars())
            .with_context(|| format!("read {}", rt.ovmf_vars().display()))?;
        write_private(&paths.efi_vars(), &vars)?;
        gc_root(&paths.runtime_link(), runtime);
        private_dir(&paths.run)?;
        {
            let _k = KeyFile::write(&paths.key(), &key)?;
            eprintln!(
                "Creating the encrypted disk ({}) …",
                human_size(spec.disk_size)
            );
            image::create(&rt, &paths.disk(), &paths.key(), spec.disk_size)?;
        }
        paths.save(&meta)?;
        eprintln!("Starting the installer …");
        launch(
            &rt,
            &meta,
            &paths,
            &Boot::Installer {
                cmdline: rt.cmdline()?,
                admin_public_key: &spec.admin_public_key,
                backup_dir: spec.backup_dir.as_deref(),
            },
            &key,
        )
    })();
    drop(key);
    if let Err(e) = made {
        let _ = remove_all(&paths, false);
        return Err(e);
    }
    say(&format!("READY {ssh_port}"))?;
    loop {
        match read_line(&mut input)?.as_deref() {
            None => return Ok(()),
            Some("finish") => {
                let key = DiskKey::parse(&read_line(&mut input)?.context("no disk key on stdin")?)?;
                match finish(&rt, &paths, &key) {
                    Ok(()) => say("STARTED")?,
                    Err(e) => {
                        eprintln!("{}", crate::utils::term::report(&e));
                        say("FAILED")?;
                    }
                }
            }
            Some(cmd @ ("abort" | "abort keep")) => {
                let r = remove_all(&paths, cmd == "abort keep");
                say("ABORTED")?;
                return r;
            }
            Some(other) => bail!("unknown command {other:?} on stdin"),
        }
    }
}

fn finish(rt: &Runtime, paths: &Paths, key: &DiskKey) -> Result<()> {
    eprintln!("Waiting for QEMU to exit after the install …");
    if !wait_stopped(&paths.name, Duration::from_secs(900)) {
        bail!(
            "the installer of {} still runs 15 minutes after the restore",
            paths.name
        );
    }
    let mut meta = paths.load()?;
    meta.phase = Phase::Installed;
    paths.save(&meta)?;
    eprintln!("QEMU exited. Starting {} from its disk …", paths.name);
    launch(rt, &meta, paths, &Boot::Disk, key)
}

pub fn start(name: &str) -> Result<()> {
    let paths = Paths::new(name)?;
    let _lock = lock(name, "vm-start", format!("Start of VM {name}"))?;
    let meta = paths.load()?;
    if meta.phase == Phase::Installing {
        bail!("the restore into {name} did not finish: remove it with neo vm rm {name} and restore again");
    }
    if running(name) {
        bail!("{name} runs already");
    }
    let key =
        DiskKey::parse(&read_line(&mut io::stdin().lock())?.context("no disk key on stdin")?)?;
    let rt = Runtime::new(&meta.runtime)?;
    launch(&rt, &meta, &paths, &Boot::Disk, &key)?;
    say("STARTED")
}

pub fn stop(name: &str, now: bool) -> Result<()> {
    let paths = Paths::new(name)?;
    let _lock = lock(name, "vm-stop", format!("Stop of VM {name}"))?;
    paths.load()?;
    if stop_vm(&paths, !now)? {
        eprintln!("{name} stopped.");
    } else {
        eprintln!("{name} was not running.");
    }
    Ok(())
}

pub fn rm(name: &str) -> Result<()> {
    let paths = Paths::new(name)?;
    let _lock = lock(name, "vm-rm", format!("Removal of VM {name}"))?;
    if !paths.state.exists() && !paths.run.exists() {
        bail!("there is no VM named {name} on this host");
    }
    remove_all(&paths, false)?;
    eprintln!("{name} removed: its disk, its key file and its state are gone.");
    Ok(())
}

pub fn list() -> Result<Vec<VmStatus>> {
    Ok(all_metas()?
        .into_iter()
        .map(|meta| {
            let (state, since) = unit_state(&meta.name);
            VmStatus { meta, state, since }
        })
        .collect())
}

pub fn key(name: &str) -> Result<()> {
    let paths = Paths::new(name)?;
    let cipher =
        fs::read(paths.key_age()).with_context(|| format!("read {}", paths.key_age().display()))?;
    io::stdout().write_all(&cipher)?;
    Ok(())
}

pub fn console(name: &str) -> Result<()> {
    let paths = Paths::new(name)?;
    let meta = paths.load()?;
    if !running(name) {
        bail!("{name} is not running: neo vm start {name}");
    }
    let rt = Runtime::new(&meta.runtime)?;
    let tty = io::stdin().is_terminal();
    if tty {
        eprintln!("Console of {name}. Ctrl-] leaves it.");
    }
    let status = Command::new(rt.socat())
        .arg(if tty { "-,raw,echo=0,escape=0x1d" } else { "-" })
        .arg(format!("UNIX-CONNECT:{}", paths.console().display()))
        .status()
        .context("run socat")?;
    if !status.success() {
        bail!("socat ended with {status}");
    }
    Ok(())
}
