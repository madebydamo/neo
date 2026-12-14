use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use toml_edit::DocumentMut;

use super::alive;
use super::remote::{self, Prepared, INSTALLER_TEST};
use super::store::Stores;
use super::vm_host::{self, DiskKey, HostFacts, Install, VmHost, VmSpec};
use super::vm_profile::{self, Profile, VM_DISK};
use super::{DataSource, RestoreArgs};
use crate::commands::bootstrap::finish::{http_status, wait_for_ssh};
use crate::utils::backup::config_repo::{commit_uncommitted, remote_url};
use crate::utils::backup::{self, Access, Format, Location, Source};
use crate::utils::command::{confirm, nix_command, shell_quote, stdout_checked};
use crate::utils::fsutil::TempDir;
use crate::utils::secrets_store::{decrypt_with_key, IDENTITY_FILE};
use crate::utils::secrets_yaml::{self, Node};
use crate::utils::settings::{self, authorized_keys, recorded_host_key, str_at};
use crate::utils::ssh::{self, key_body, Login};

const GIB: u64 = 1 << 30;
const SHARE: &str = "/run/neo-backup-share";
const LOCAL: &str = "local";

pub(crate) fn parse_size(s: &str) -> Result<u64, String> {
    let bad = || format!("{s}: give a size like 8G, 512M or 1T");
    let t = s.trim();
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (n, unit) = t.split_at(end);
    let n: u64 = n.parse().map_err(|_| bad())?;
    let unit = unit.trim().to_ascii_uppercase();
    let shift = match unit.trim_end_matches("IB").trim_end_matches('B') {
        "" => 0,
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        _ => return Err(bad()),
    };
    n.checked_mul(1u64 << shift)
        .filter(|&b| b > 0)
        .ok_or_else(bad)
}

fn gib(bytes: u64) -> String {
    let g = bytes as f64 / GIB as f64;
    if g >= 10.0 {
        format!("{g:.0} GiB")
    } else {
        format!("{g:.1} GiB")
    }
}

fn default_disk_size(data: Option<u64>) -> u64 {
    let step = 64 * GIB;
    match data {
        None => 256 * GIB,
        Some(d) => d.saturating_mul(2).max(128 * GIB).div_ceil(step) * step,
    }
}

fn valid_name(name: &str) -> Result<()> {
    let ok = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        bail!("{name}: a VM name has lowercase letters, digits and -, and starts with a letter or digit (pass --vm NAME)");
    }
    Ok(())
}

fn first_login(m: &vm_host::Machine) -> Option<String> {
    m.ssh.first().map(|s| ssh::with_user(s, "homeserver"))
}

fn with_machine(args: &RestoreArgs, name: Option<&str>) -> Result<RestoreArgs> {
    let mut a = args.clone();
    let Some(m) = name.map(vm_host::machine).transpose()?.flatten() else {
        return Ok(a);
    };
    let no_source = a.from_backup.is_none() && a.backup_dir.is_none() && a.from_store.is_empty();
    if a.repo.is_none() && no_source {
        a.repo = m.repo.clone();
    }
    if no_source {
        if let Some(store) = &m.store {
            let login = match vm_host::machine(store)? {
                Some(sm) => first_login(&sm).unwrap_or_else(|| store.clone()),
                None => store.clone(),
            };
            a.from_store = vec![login];
        }
    }
    if a.original.is_none() {
        a.original = first_login(&m);
    }
    Ok(a)
}

pub(crate) fn host_spec(on: &str) -> Result<String> {
    if on == LOCAL {
        return Ok(LOCAL.into());
    }
    match vm_host::machine(on)? {
        Some(m) if !m.vm_host => {
            bail!("{on} may not run VMs: set vmHost = true on it in the cluster config")
        }
        Some(m) => {
            first_login(&m).with_context(|| format!("{on} has no ssh login in the cluster config"))
        }
        None => Ok(on.to_string()),
    }
}

fn host_name(spec: &str) -> String {
    if spec == LOCAL {
        return fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|h| h.trim().to_string())
            .ok()
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| LOCAL.into());
    }
    Login::new(spec, None, false).host().to_string()
}

fn folder_source(on: &str, dir: &str) -> Result<Source> {
    let (location, remote_path) = if on == LOCAL {
        let p =
            fs::canonicalize(dir).with_context(|| format!("--backup-dir {dir} does not exist"))?;
        (Location::Disk, p.display().to_string())
    } else {
        if !dir.starts_with('/') {
            bail!("--backup-dir {dir}: give the folder on {on} as an absolute path");
        }
        let l = Login::new(on, None, false);
        let options = l
            .port
            .iter()
            .flat_map(|p| ["-p".to_string(), p.clone()])
            .collect();
        (
            Location::Ssh {
                dest: l.user_host.clone(),
                options,
            },
            dir.trim_end_matches('/').to_string(),
        )
    };
    Ok(Source {
        name: String::new(),
        location,
        format: Format::Files,
        remote_path,
        folder: "neo".into(),
        dataset: String::new(),
        ssh_key: String::new(),
        store: None,
    })
}

fn format_name(f: &Format) -> &'static str {
    match f {
        Format::Files => "files",
        Format::Encrypted => "encrypted",
        Format::Zfs => "zfs",
    }
}

fn check_backup_dir(folder: &Format, config: &[Format]) -> Result<()> {
    if config.contains(folder) {
        return Ok(());
    }
    if !config.is_empty() && config.iter().all(|f| *f == Format::Zfs) {
        bail!("--backup-dir: this config backs up with ZFS. A ZFS backup is a dataset, not a folder, so it cannot come through the shared folder; leave out --backup-dir and the VM pulls it over SSH from its destination");
    }
    bail!(
        "--backup-dir holds a {} backup, but no backup destination of this config has that format, so the restore would not read it",
        format_name(folder)
    )
}

struct Folder {
    source: Source,
    dir: String,
}

fn open_folder(on: &str, dir: &str, key: &Path, work: &Path) -> Result<(Folder, Access)> {
    let access = Access {
        identities: vec![key.to_path_buf()],
        known_hosts: work.join("known_hosts"),
        work: work.join("backup"),
        own_ssh_config: true,
    };
    let given = folder_source(on, dir)?;
    let shared = given.remote_path.clone();
    let source = backup::detect(&access, given).with_context(|| {
        format!("--backup-dir {dir} on {on} (a ZFS backup is a dataset, not a folder: it cannot come through --backup-dir)")
    })?;
    Ok((
        Folder {
            source,
            dir: shared,
        },
        access,
    ))
}

fn recorded_key(repo: &Path, doc: &DocumentMut, key: &Path) -> Option<String> {
    if let Some(k) = recorded_host_key(doc) {
        return Some(k.to_string());
    }
    let escrow = repo.join(IDENTITY_FILE);
    if !escrow.exists() {
        return None;
    }
    let tree = decrypt_with_key(&escrow, Some(key)).ok()?;
    match secrets_yaml::lookup(&tree, &["ssh_host_ed25519_key_pub"]) {
        Some(Node::Leaf(p)) => Some(p.clone()),
        _ => None,
    }
}

fn public_key(key: &Path) -> Result<String> {
    let pub_path = PathBuf::from(format!("{}.pub", key.display()));
    let line = match fs::read_to_string(&pub_path) {
        Ok(t) => t,
        Err(_) => stdout_checked(
            Command::new("ssh-keygen").args(["-y", "-f"]).arg(key),
            "ssh-keygen -y",
        )?,
    };
    let body = key_body(line.trim());
    if !body.starts_with("ssh-ed25519 ") {
        bail!(
            "{}: the admin key must be ssh-ed25519 (pass --key)",
            key.display()
        );
    }
    Ok(body)
}

fn recipients(admin: &str, doc: &DocumentMut) -> Vec<String> {
    let mut out = vec![admin.to_string()];
    for k in authorized_keys(doc) {
        let b = key_body(k);
        if b.starts_with("ssh-ed25519 ") && !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

fn device_containers(repo: &Path, config: &str) -> Result<Vec<String>> {
    let attr = format!(
        "{}#nixosConfigurations.{config}.config.virtualisation.oci-containers.containers",
        repo.display()
    );
    let apply = r#"cs: builtins.filter (n: builtins.any (o: builtins.match ".*/dev/(dri|nvidia).*" o != null) ((cs.${n}.extraOptions or []) ++ (cs.${n}.devices or []))) (builtins.attrNames cs)"#;
    let out = stdout_checked(
        nix_command("nix").args(["eval", "--json", &attr, "--apply", apply]),
        "nix eval",
    )?;
    serde_json::from_str(&out).context("parse the container list")
}

struct Sized<'a> {
    stores: &'a Stores,
    hostname: &'a str,
    sources: Vec<Source>,
    access: Access,
}

fn backup_sources(base: &RestoreArgs, doc: &DocumentMut) -> Vec<Source> {
    let sources = match &base.from_backup {
        Some(spec) => Source::from_location(spec).ok().into_iter().collect(),
        None => Source::from_settings(doc).unwrap_or_default(),
    };
    sources
        .into_iter()
        .filter_map(|mut s| match &mut s.location {
            Location::Ssh { options, .. } => {
                options.extend(["-o".into(), "ConnectTimeout=10".into()]);
                Some(s)
            }
            Location::Disk => None,
        })
        .collect()
}

fn backup_access(
    repo: &Path,
    doc: &DocumentMut,
    base: &RestoreArgs,
    key: &Path,
    work: &Path,
) -> Access {
    let mut identities: Vec<PathBuf> = base.backup_key.iter().cloned().collect();
    let identity = work.join("identity");
    if super::restore_identity(repo, &identity, doc, Some(key)).unwrap_or(false) {
        identities.push(identity.join("etc/ssh/ssh_host_ed25519_key"));
    }
    identities.push(key.to_path_buf());
    Access {
        identities,
        known_hosts: work.join("size_known_hosts"),
        work: work.join("size"),
        own_ssh_config: false,
    }
}

fn data_size(host: &str, dir: Option<&str>, sized: &Sized) -> Option<u64> {
    let out = match dir {
        Some(d) if host == LOCAL => {
            stdout_checked(Command::new("du").args(["-sb", d]), "du").ok()?
        }
        Some(d) => Login::new(host, None, false)
            .output(&format!("du -sb {}", shell_quote(d)))
            .ok()?,
        None => {
            return sized.stores.size_of(sized.hostname).or_else(|| {
                sized.sources.iter().find_map(|s| {
                    println!("Asking {} for the size of the backup …", s.describe());
                    backup::size(&sized.access, s).ok().flatten()
                })
            })
        }
    };
    out.split_whitespace().next()?.parse().ok()
}

fn check_facts(
    spec: &VmSpec,
    facts: &HostFacts,
    data: Option<u64>,
    force: bool,
    host: &str,
) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let room = facts.mem_available.saturating_sub(2 * GIB);
    if spec.memory > room {
        bail!(
            "--memory {}: {host} has {} free, and 2 GiB stay for the host: give at most {}",
            gib(spec.memory),
            gib(facts.mem_available),
            gib(room)
        );
    }
    if spec.cores > facts.cpus {
        bail!("--cores {}: {host} has {} CPUs", spec.cores, facts.cpus);
    }
    if let Some(d) = data {
        let need = d.saturating_mul(6) / 5 + 30 * GIB;
        if facts.disk_free < need {
            let msg = format!(
                "{host} has {} free for the VM's disk; the backup ({}) needs about {}",
                gib(facts.disk_free),
                gib(d),
                gib(need)
            );
            if !force {
                bail!("{msg} (pass --force to try anyway)");
            }
            warnings.push(msg);
        }
    }
    if facts.plain_swap {
        warnings.push(format!(
            "{host} swaps to a disk that is not encrypted: the VM's memory (and the keys in it) can land there in the clear"
        ));
    }
    Ok(warnings)
}

fn web_host(doc: &DocumentMut) -> Option<String> {
    let domain = str_at(doc, &["services", "swag", "domain"]).filter(|d| !d.is_empty())?;
    let sub = str_at(doc, &["services", "neo", "subdomain"]).unwrap_or("neo");
    Some(format!("{sub}.{domain}"))
}

struct Plan<'a> {
    name: &'a str,
    hostname: &'a str,
    host: &'a str,
    spec: &'a VmSpec,
    facts: &'a HostFacts,
    data: Option<u64>,
    source: String,
    profile: &'a Profile,
    warnings: &'a [String],
}

impl Plan<'_> {
    fn lines(&self) -> Vec<String> {
        let s = self.spec;
        let mut l = vec![
            format!(
                "Restore {} into the VM {} on {}:",
                self.hostname, self.name, self.host
            ),
            format!("  memory    {}, {} cores", gib(s.memory), s.cores),
            format!(
                "  disk      {} (grows as it fills{})",
                gib(s.disk_size),
                match self.data {
                    Some(d) => format!("; backup {}", gib(d)),
                    None => "; the backup's size is not known".into(),
                }
            ),
            format!(
                "  ssh       127.0.0.1:{} on {}",
                self.facts.ssh_port, self.host
            ),
        ];
        for f in &s.forwards {
            l.push(format!(
                "  forward   127.0.0.1:{} on {} → port {} in the VM",
                f.host, self.host, f.guest
            ));
        }
        l.push(format!("  data      {}", self.source));
        l.push(format!(
            "  settings  one commit on the branch {} (never pushed):",
            vm_profile::branch(self.name)
        ));
        for c in &self.profile.changes {
            l.push(format!("    - {c}"));
        }
        l.extend(self.warnings.iter().map(|w| format!("  ! {w}")));
        l
    }
}

fn source_line(base: &RestoreArgs, folder: Option<&Folder>, host: &str, p: &Prepared) -> String {
    if base.data == DataSource::None {
        return "none (empty data)".into();
    }
    if let Some(f) = folder {
        return format!(
            "{} backup in {} on {host}, shared read-only into the VM",
            format_name(&f.source.format),
            f.dir
        );
    }
    if let Some(b) = &base.from_backup {
        return b.clone();
    }
    for r in &p.stores().routes {
        if let Some(pk) = &r.picked {
            return format!("{} in the store {} over SSH", pk.client, r.host);
        }
    }
    "the backup destinations in the config".into()
}

fn install_and_boot(
    host: &dyn VmHost,
    spec: &VmSpec,
    key: &DiskKey,
    keep: bool,
    restore: impl FnOnce(&dyn Install) -> Result<()>,
) -> Result<Box<dyn Install>> {
    let mut install = host.create(spec, key)?;
    match restore(install.as_ref()).and_then(|()| install.finish()) {
        Ok(()) => Ok(install),
        Err(e) => {
            install.abort(keep);
            Err(e)
        }
    }
}

fn mount_share(login: &Login, tag: &str) -> Result<()> {
    login
        .output(&format!(
            "set -e; modprobe 9pnet_virtio 2>/dev/null || true; mkdir -p {SHARE}; mountpoint -q {SHARE} || mount -t 9p -o trans=virtio,version=9p2000.L,ro {} {SHARE}",
            shell_quote(tag)
        ))
        .context("mount the backup folder in the VM")?;
    Ok(())
}

fn vm_args(base: &RestoreArgs, name: &str) -> RestoreArgs {
    let mut a = base.clone();
    a.disk = Some(VM_DISK.into());
    a.additional_disk = Vec::new();
    a.disko = None;
    a.keep_hardware = false;
    a.yes = true;
    a.reboot = true;
    a.check = false;
    a.data_from = None;
    a.vm_copy = Some(name.to_string());
    a
}

fn wait_for_web(guest: &Login, web: &str) -> bool {
    let script = format!(
        "curl -sk -o /dev/null -w '%{{http_code}}' --max-time 10 --resolve {web}:443:127.0.0.1 https://{web}/"
    );
    ssh::poll_until(
        Duration::from_secs(20 * 60),
        Duration::from_secs(15),
        || {
            guest
                .output(&script)
                .is_ok_and(|c| matches!(c.trim(), "200" | "302" | "401"))
        },
    )
}

pub(super) fn run(args: &RestoreArgs) -> Result<()> {
    let on = args.on.as_deref().context("--vm needs --on HOST")?;
    let named = args.vm.as_deref().filter(|n| !n.is_empty());
    if let Some(n) = named {
        valid_name(n)?;
    }
    if let Some(b) = &args.from_backup {
        if b.starts_with('/') || b.starts_with('.') {
            bail!("with --vm, a backup folder is --backup-dir PATH: a folder on the VM host, shared into the VM");
        }
    }
    let host = host_spec(on)?;
    let mut base = with_machine(args, named)?;

    let work = TempDir::new("neo-restore-vm")?;
    let admin_key = base
        .key
        .clone()
        .or_else(backup::default_key)
        .context("pass --key with an admin ssh-ed25519 private key")?;
    let admin_public = public_key(&admin_key)?;
    let mut folder = None;
    if let Some(dir) = base.backup_dir.clone() {
        let (f, access) = open_folder(&host, &dir, &admin_key, work.path())?;
        if base.repo.is_none() {
            let repo = work.join("config");
            println!("Taking the config repo out of {dir} on {host} …");
            backup::extract_config(&access, &f.source, &repo)?;
            commit_uncommitted(&repo)?;
            base.origin = Some(remote_url(&repo));
            base.repo = Some(repo.display().to_string());
        }
        folder = Some(f);
    }

    let prepared = remote::prepare(&base)?;
    let repo = prepared.repo();
    let doc =
        settings::load(&repo.join(settings::FILE)).context("the repository's settings.toml")?;
    let hostname = backup::hostname(&doc);
    let name = named
        .map(str::to_string)
        .unwrap_or_else(|| hostname.clone());
    valid_name(&name)?;
    if let Some(f) = &folder {
        let formats: Vec<Format> = Source::from_settings(&doc)?
            .into_iter()
            .map(|s| s.format)
            .collect();
        check_backup_dir(&f.source.format, &formats)?;
    }

    let recorded = recorded_key(&repo, &doc, prepared.key());
    let verdict = alive::check(base.original.as_deref(), recorded.as_deref())?;
    alive::explain(&verdict, base.original.as_deref(), base.force)?;
    if let Some(web) = web_host(&doc) {
        if let Some(code) = http_status(&format!("https://{web}/"), &web, None).filter(|&c| c != 0)
        {
            println!("  https://{web}/ answers ({code}): the original, or the edge's error page while it is gone.");
        }
    }

    let _lock = vm_host::client_lock(&host, &name)?;
    let vm_host = vm_host::open(&host)?;
    let label = vm_host.label().to_string();
    let client_key = vm_host::client_key_path(&label, &name)?;
    if client_key.exists() {
        bail!(
            "a VM {name} on {label} exists already ({}): remove it with neo vm rm {name}, or pick another --vm NAME",
            client_key.display()
        );
    }
    let data = match base.data {
        DataSource::None => Some(0),
        DataSource::Backup => {
            let sized = Sized {
                stores: prepared.stores(),
                hostname: &hostname,
                sources: backup_sources(&base, &doc),
                access: backup_access(&repo, &doc, &base, prepared.key(), work.path()),
            };
            data_size(&host, folder.as_ref().map(|f| f.dir.as_str()), &sized)
        }
    };
    let _ = fs::remove_dir_all(work.join("identity"));
    let spec = VmSpec {
        name: name.clone(),
        machine: hostname.clone(),
        memory: base.memory,
        cores: base.cores,
        disk_size: base.disk_size.unwrap_or_else(|| default_disk_size(data)),
        ssh_port: base.ssh_port,
        forwards: base.forward.clone(),
        backup_dir: folder.as_ref().map(|f| f.dir.clone()),
        admin_public_key: admin_public.clone(),
        key_recipients: recipients(&admin_public, &doc),
        original: base.original.clone(),
        host_key: recorded_host_key(&doc).map(str::to_string),
        admin_key: None,
    };
    let facts = vm_host.preflight(&spec)?;
    let mut warnings = check_facts(&spec, &facts, data, base.force, &label)?;

    let profile = vm_profile::commit(&repo, &name, &host_name(&host), base.disko.as_deref())?;
    warnings.extend(profile.warnings.iter().cloned());
    println!("Looking for apps that need a GPU or another device of the original (evaluates the config) …");
    match device_containers(&repo, &base.config) {
        Ok(c) if !c.is_empty() => warnings.push(format!(
            "these containers use a GPU or another device the VM does not have, so they will not start: {}",
            c.join(", ")
        )),
        Ok(_) => {}
        Err(e) => warnings.push(format!("could not look for containers that need a device: {e:#}")),
    }
    let plan = Plan {
        name: &name,
        hostname: &hostname,
        host: &label,
        spec: &spec,
        facts: &facts,
        data,
        source: source_line(&base, folder.as_ref(), &label, &prepared),
        profile: &profile,
        warnings: &warnings,
    };
    println!();
    for l in plan.lines() {
        println!("{l}");
    }
    println!();
    if base.check {
        return Ok(());
    }
    if !base.yes {
        confirm(&format!(
            "Create the VM {name} on {label} and restore into it?"
        ))?;
    }

    let key = DiskKey::new()?;
    key.save(&client_key, &spec.key_recipients)?;
    println!(
        "The VM's disk key is in {} (encrypted to your key).",
        client_key.display()
    );
    let fwd = vm_args(&base, &name);
    let created = install_and_boot(
        vm_host.as_ref(),
        &spec,
        &key,
        base.keep_on_failure,
        |install| {
            let login = Login::new(&install.login().spec(), Some(prepared.key()), true);
            println!("Waiting for the installer in the VM …");
            if !ssh::poll_until(Duration::from_secs(600), Duration::from_secs(5), || {
                login.ok(INSTALLER_TEST)
            }) {
                bail!("the VM did not come up as a NixOS installer");
            }
            let mut fwd = fwd;
            if let Some(tag) = install.share_tag() {
                mount_share(&login, tag)?;
                fwd.data_from = Some(SHARE.into());
            }
            remote::run_prepared(&fwd, &login.spec(), prepared)
        },
    );
    let install = match created {
        Ok(i) => i,
        Err(e) => {
            if !base.keep_on_failure {
                let _ = fs::remove_file(&client_key);
            }
            return Err(e);
        }
    };

    let guest = Login::new(&install.login().spec(), Some(&admin_key), true).with_user("homeserver");
    println!("Waiting for {name} to start from its disk …");
    if !wait_for_ssh(&guest, Duration::from_secs(15 * 60)) {
        crate::say_warn!(
            "{name} gives no SSH login after 15 minutes: look at it with neo vm console {name}"
        );
        return Ok(());
    }
    let web = web_host(&doc);
    let web_ok = match &web {
        Some(w) => {
            println!("Waiting for https://{w}/ in the VM (the first start pulls the containers) …");
            wait_for_web(&guest, w)
        }
        None => true,
    };
    if web_ok {
        crate::say_ok!("{name} runs as a VM on {label}.");
    } else {
        crate::say_warn!("{name} runs as a VM on {label}, but its web UI does not answer yet.");
    }
    println!("  SSH:     neo vm ssh {name}");
    if let Some(w) = &web {
        println!("  Web UI:  https://{w}/");
    }
    println!("  Stop:    neo vm stop {name}    Start: neo vm start {name}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("8G"), Ok(8 * GIB));
        assert_eq!(parse_size("8GiB"), Ok(8 * GIB));
        assert_eq!(parse_size("512M"), Ok(512 << 20));
        assert_eq!(parse_size("1T"), Ok(1024 * GIB));
        assert_eq!(parse_size("4096"), Ok(4096));
        assert!(parse_size("8X").is_err());
        assert!(parse_size("G").is_err());
        assert!(parse_size("0G").is_err());
    }

    #[test]
    fn disk_size_defaults() {
        assert_eq!(default_disk_size(None), 256 * GIB);
        assert_eq!(default_disk_size(Some(10 * GIB)), 128 * GIB);
        assert_eq!(default_disk_size(Some(100 * GIB)), 256 * GIB);
        assert_eq!(default_disk_size(Some(130 * GIB)), 320 * GIB);
    }

    #[test]
    fn names() {
        assert!(valid_name("wohlen").is_ok());
        assert!(valid_name("dev-copy2").is_ok());
        assert!(valid_name("-x").is_err());
        assert!(valid_name("Wohlen").is_err());
        assert!(valid_name("a/b").is_err());
        assert!(valid_name("").is_err());
    }

    #[test]
    fn zfs_cannot_come_through_the_folder() {
        let e = check_backup_dir(&Format::Files, &[Format::Zfs])
            .unwrap_err()
            .to_string();
        assert!(e.contains("ZFS") && e.contains("over SSH"), "{e}");
        assert!(check_backup_dir(&Format::Files, &[Format::Zfs, Format::Files]).is_ok());
        assert!(check_backup_dir(&Format::Encrypted, &[Format::Encrypted]).is_ok());
        let e = check_backup_dir(&Format::Encrypted, &[Format::Files])
            .unwrap_err()
            .to_string();
        assert!(e.contains("encrypted"), "{e}");
        assert!(check_backup_dir(&Format::Files, &[]).is_err());
    }

    #[test]
    fn the_size_comes_from_the_ssh_destinations() {
        let doc: DocumentMut = "[services.backup]\nenabled = true\n\n[services.backup.destinations.a]\nhost = \"10.0.0.2\"\nextraOptions = [\"-p\", \"2300\"]\n\n[services.backup.destinations.b]\ntarget = \"disk\"\nremotePath = \"/mnt/b\"\n"
            .parse()
            .unwrap();
        let sources = backup_sources(&all_args(), &doc);
        assert_eq!(sources.len(), 1);
        let Location::Ssh { dest, options } = &sources[0].location else {
            panic!();
        };
        assert_eq!(dest, "root@10.0.0.2");
        assert_eq!(options[..2], ["-p", "2300"]);
        assert!(options.contains(&"ConnectTimeout=10".to_string()));
        let mut given = all_args();
        given.from_backup = Some("me@backup:it".into());
        let s = backup_sources(&given, &doc);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].remote_path, "it");
    }

    #[test]
    fn the_shared_folder_is_the_one_given() {
        let t = TempDir::new("neo-vm-folder").unwrap();
        let key = t.join("key");
        for (sub, data) in [("a", "neo/DATA"), ("b", "DATA")] {
            fs::create_dir_all(t.join(sub).join(data)).unwrap();
            let dir = t.join(sub).display().to_string();
            let (f, _) = open_folder(LOCAL, &dir, &key, t.path()).unwrap();
            assert_eq!(f.source.format, Format::Files);
            assert_eq!(
                f.dir,
                fs::canonicalize(t.join(sub)).unwrap().display().to_string()
            );
        }
        fs::create_dir_all(t.join("c")).unwrap();
        fs::write(t.join("c/neo-backup.age"), "x").unwrap();
        let (f, _) =
            open_folder(LOCAL, &t.join("c").display().to_string(), &key, t.path()).unwrap();
        assert_eq!(f.source.format, Format::Encrypted);
        fs::create_dir_all(t.join("empty")).unwrap();
        let e = open_folder(
            LOCAL,
            &t.join("empty").display().to_string(),
            &key,
            t.path(),
        )
        .err()
        .unwrap();
        assert!(format!("{e:#}").contains("dataset"), "{e:#}");
        assert!(open_folder("homeserver@brugg", "relative", &key, t.path()).is_err());
    }

    fn facts() -> HostFacts {
        HostFacts {
            mem_available: 16 * GIB,
            cpus: 8,
            disk_free: 500 * GIB,
            plain_swap: false,
            ssh_port: 22220,
        }
    }

    fn spec() -> VmSpec {
        VmSpec {
            name: "wohlen".into(),
            machine: "wohlen".into(),
            memory: 8 * GIB,
            cores: 4,
            disk_size: 256 * GIB,
            ssh_port: None,
            forwards: vec![],
            backup_dir: None,
            admin_public_key: "ssh-ed25519 AAAA".into(),
            key_recipients: vec!["ssh-ed25519 AAAA".into()],
            original: None,
            host_key: None,
            admin_key: None,
        }
    }

    #[test]
    fn the_host_must_have_room() {
        assert!(
            check_facts(&spec(), &facts(), Some(100 * GIB), false, "brugg")
                .unwrap()
                .is_empty()
        );
        let big = VmSpec {
            memory: 15 * GIB,
            ..spec()
        };
        let e = check_facts(&big, &facts(), None, false, "brugg").unwrap_err();
        assert!(e.to_string().contains("at most 14 GiB"), "{e}");
        let many = VmSpec { cores: 9, ..spec() };
        assert!(check_facts(&many, &facts(), None, false, "brugg").is_err());
        let full = HostFacts {
            disk_free: 100 * GIB,
            ..facts()
        };
        assert!(check_facts(&spec(), &full, Some(100 * GIB), false, "brugg").is_err());
        assert_eq!(
            check_facts(&spec(), &full, Some(100 * GIB), true, "brugg")
                .unwrap()
                .len(),
            1
        );
        let swap = HostFacts {
            plain_swap: true,
            ..facts()
        };
        assert!(check_facts(&spec(), &swap, None, false, "brugg").unwrap()[0].contains("swap"));
    }

    #[test]
    fn recipients_are_the_admin_and_the_authorized_ed25519_keys() {
        let doc: DocumentMut = "[core.ssh]\nauthorizedKeys = [\"ssh-ed25519 AAAAadmin me@laptop\", \"ssh-rsa AAAArsa x\", \"ssh-ed25519 AAAAother y\"]\n"
            .parse()
            .unwrap();
        assert_eq!(
            recipients("ssh-ed25519 AAAAadmin", &doc),
            ["ssh-ed25519 AAAAadmin", "ssh-ed25519 AAAAother"]
        );
    }

    #[test]
    fn the_target_gets_the_vm_disk_and_the_copy_mark() {
        let base = all_args();
        let a = vm_args(&base, "wohlen");
        assert_eq!(a.disk.as_deref(), Some(VM_DISK));
        assert!(a.additional_disk.is_empty() && a.disko.is_none());
        assert!(a.yes && a.reboot && !a.check && !a.keep_hardware);
        assert_eq!(a.vm_copy.as_deref(), Some("wohlen"));
        let argv = a.forwarded_argv("git@github.com:me/c.git");
        let at = argv.iter().position(|x| x == "--vm-copy").unwrap();
        assert_eq!(argv[at + 1], "wohlen");
        let at = argv.iter().position(|x| x == "--disk").unwrap();
        assert_eq!(argv[at + 1], VM_DISK);
    }

    fn all_args() -> RestoreArgs {
        use clap::{Args, FromArgMatches};
        let cmd = RestoreArgs::augment_args(clap::Command::new("neo"));
        let m = cmd
            .try_get_matches_from(["neo", "/repo", "--vm", "--on", "local", "--disko", "zfs"])
            .unwrap();
        RestoreArgs::from_arg_matches(&m).unwrap()
    }

    #[test]
    fn vm_flags_parse() {
        let a = all_args();
        assert_eq!(a.vm.as_deref(), Some(""));
        assert_eq!(a.on.as_deref(), Some("local"));
        assert_eq!(a.memory, 8 * GIB);
        assert_eq!(a.cores, 4);
        use clap::Args;
        let cmd = || RestoreArgs::augment_args(clap::Command::new("neo"));
        assert!(cmd()
            .try_get_matches_from(["neo", "/repo", "--vm", "x"])
            .is_err());
        assert!(cmd()
            .try_get_matches_from(["neo", "/repo", "--memory", "4G"])
            .is_err());
        assert!(cmd()
            .try_get_matches_from(["neo", "/repo", "--vm", "--on", "b", "--host", "root@x"])
            .is_err());
        assert!(cmd()
            .try_get_matches_from(["neo", "--vm", "w", "--on", "b", "--backup-dir", "/srv/b"])
            .is_ok());
        assert!(cmd()
            .try_get_matches_from(["neo", "/repo", "--vm-copy", "w"])
            .is_ok());
    }

    struct FakeHost {
        log: Rc<RefCell<Vec<String>>>,
    }

    struct FakeInstall {
        log: Rc<RefCell<Vec<String>>>,
        finish_fails: bool,
    }

    impl VmHost for FakeHost {
        fn label(&self) -> &str {
            "fake"
        }

        fn preflight(&self, _spec: &VmSpec) -> Result<HostFacts> {
            Ok(facts())
        }

        fn create(&self, spec: &VmSpec, _key: &DiskKey) -> Result<Box<dyn Install>> {
            self.log.borrow_mut().push(format!("create {}", spec.name));
            Ok(Box::new(FakeInstall {
                log: self.log.clone(),
                finish_fails: spec.name == "fails-late",
            }))
        }
    }

    impl Install for FakeInstall {
        fn login(&self) -> Login {
            Login::new("root@127.0.0.1:40022", None, true)
        }

        fn share_tag(&self) -> Option<&str> {
            None
        }

        fn finish(&mut self) -> Result<()> {
            self.log.borrow_mut().push("finish".into());
            if self.finish_fails {
                bail!("qemu did not exit");
            }
            Ok(())
        }

        fn abort(self: Box<Self>, keep: bool) {
            self.log.borrow_mut().push(format!("abort keep={keep}"));
        }
    }

    #[test]
    fn a_failed_restore_cleans_up_and_a_good_one_boots() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let host = FakeHost { log: log.clone() };
        let key = DiskKey::new().unwrap();
        let ok = install_and_boot(&host, &spec(), &key, false, |i| {
            assert_eq!(i.login().spec(), "root@127.0.0.1:40022");
            Ok(())
        });
        assert!(ok.is_ok());
        assert_eq!(*log.borrow(), ["create wohlen", "finish"]);

        log.borrow_mut().clear();
        let failed = install_and_boot(&host, &spec(), &key, true, |_| bail!("restore failed"));
        assert!(failed.is_err());
        assert_eq!(*log.borrow(), ["create wohlen", "abort keep=true"]);

        log.borrow_mut().clear();
        let late = VmSpec {
            name: "fails-late".into(),
            ..spec()
        };
        assert!(install_and_boot(&host, &late, &key, false, |_| Ok(())).is_err());
        assert_eq!(
            *log.borrow(),
            ["create fails-late", "finish", "abort keep=false"]
        );
    }

    #[test]
    fn the_plan_names_what_changes() {
        let profile = Profile {
            changes: vec!["core.vmCopy: a copy running on brugg".into()],
            warnings: vec![],
        };
        let warnings = vec!["one".to_string()];
        let s = VmSpec {
            forwards: vec!["8443:443".parse().unwrap()],
            ..spec()
        };
        let plan = Plan {
            name: "wohlen",
            hostname: "wohlen",
            host: "brugg",
            spec: &s,
            facts: &facts(),
            data: None,
            source: "x".into(),
            profile: &profile,
            warnings: &warnings,
        };
        let text = plan.lines().join("\n");
        assert!(text.contains("127.0.0.1:22220 on brugg"), "{text}");
        assert!(
            text.contains("127.0.0.1:8443 on brugg → port 443"),
            "{text}"
        );
        assert!(text.contains("branch vm/wohlen"), "{text}");
        assert!(text.contains("not known"), "{text}");
        assert!(text.contains("! one"), "{text}");
    }
}
