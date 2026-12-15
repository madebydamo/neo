//! Local mode: as root on the machine being restored, booted from a NixOS
//! installer (docs/design/backup-restore.md §4).

use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toml_edit::DocumentMut;

use super::disks;
use super::store::{self, Stores};
use super::{access_tokens, int_setting, restore_identity, under, RestoreArgs};
use crate::commands::bootstrap::probe::probe_local;
use crate::commands::bootstrap::prompt::Prompt;
use crate::utils::backup::config_repo::{commit_uncommitted, git, remote_url};
use crate::utils::backup::store_ssh::{self, StoreRoute};
use crate::utils::backup::{self, default_key, mount_zfs, Access, RestoreInto, Source};
use crate::utils::command::execute_command;
use crate::utils::command::{confirm, is_root, stdout_checked};
use crate::utils::settings::{self, disko_enabled, disko_zfs, FILE as SETTINGS_FILE};
use std::io::IsTerminal;

mod preflight;
mod repo;

use preflight::{preflight, Plan};
pub(crate) use repo::{default_origin, stage_repo};

pub const WORK_DIR: &str = "/root/neo-restore";
pub(crate) const COPY_MARK: &str = "NEO-RESTORE-COPY-SYSTEM=";
pub(crate) const SYSTEM_COPIED: &str = "system-copied";
const SYSTEM_WAIT: std::time::Duration = std::time::Duration::from_secs(4 * 3600);

/// Folders under [`WORK_DIR`] the restore works in.
struct Dirs {
    work: PathBuf,
    /// Clone of the config repo, adapted to this machine.
    staging: PathBuf,
    /// The escrowed host key, unpacked to open the backup.
    identity: PathBuf,
}

/// `--from-backup`: the backup, and the config repo taken out of it when no
/// repo was given. Also the backup picked in a store (`--from-store`).
struct FromBackup {
    source: Source,
    repo: Option<PathBuf>,
    /// `--from-backup`: the data comes from this backup only. A store's pick:
    /// the settings' destinations follow it.
    only: bool,
}

struct Staged {
    doc: DocumentMut,
    /// Disko with the ZFS layout (not ext4).
    zfs: bool,
    /// Target already mounted by hand (no Disko).
    mounted: bool,
}

struct Unlocked {
    /// The escrowed host key was restored.
    identity: bool,
    host_key: PathBuf,
    /// `NIX_CONFIG` for builds (flakes plus tokens for private plugins).
    nix_config: String,
}

fn is_mountpoint(p: &Path) -> bool {
    Command::new("findmnt")
        .arg("-n")
        .arg("--mountpoint")
        .arg(p)
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Empty the data folder after a failed copy, before the next destination.
/// With Disko it is the data dataset's mountpoint, mounted again if a failed
/// ZFS receive left it unmounted.
fn reset_data_root(data_root: &Path, dataset: Option<&str>) -> Result<()> {
    if let (Some(ds), false) = (dataset, is_mountpoint(data_root)) {
        mount_zfs(ds, data_root)?;
    }
    for entry in fs::read_dir(data_root)? {
        let path = entry?.path();
        if path.is_dir() && !path.is_symlink() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Cap the ZFS ARC: the installer's Nix store is a tmpfs in the same RAM, and
/// a filling ARC made nix die with SIGBUS on the real move.
fn cap_arc() {
    let param = Path::new("/sys/module/zfs/parameters/zfs_arc_max");
    let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
        return;
    };
    let kb: u64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    if param.exists() && kb > 0 {
        let _ = fs::write(param, (kb * 1024 / 4).to_string());
    }
}

pub fn run(args: &RestoreArgs) -> Result<()> {
    if !is_root() {
        bail!("run neo restore as root on the machine to restore, or pass --host root@<machine> from another computer");
    }
    if !args.target.is_dir() {
        fs::create_dir_all(&args.target)?;
    }
    let work = PathBuf::from(WORK_DIR);
    fs::create_dir_all(&work)?;
    fs::set_permissions(&work, fs::Permissions::from_mode(0o700))?;
    let dirs = Dirs {
        staging: work.join("config"),
        identity: work.join("identity"),
        work,
    };
    // Opens neo-backup.age (age reads ~/.ssh/id_ed25519 only when told to).
    let admin_key = args.key.clone().or_else(default_key);
    let stores = open_stores(args, admin_key.as_deref())?;
    // The key that opens the store's pick goes first.
    let admin_keys: Vec<PathBuf> =
        stores
            .key
            .iter()
            .chain(&admin_key)
            .cloned()
            .fold(Vec::new(), |mut v, k| {
                if !v.contains(&k) {
                    v.push(k);
                }
                v
            });

    let from_backup = open_from_backup(args, &dirs, &admin_keys, &stores.routes)?;
    let (repo_url, origin) = repo_and_origin(args, from_backup.as_ref())?;
    let staged = stage_and_adapt(args, &dirs, &repo_url)?;
    let unlocked = unlock(&dirs, &staged.doc, args.key.as_deref())?;
    let plan = preflight(
        args,
        &dirs,
        &staged,
        &unlocked,
        from_backup.as_ref(),
        &admin_keys,
        &stores.routes,
    )?;
    plan.print(args, &staged.doc, unlocked.identity);
    if args.check {
        let _ = fs::remove_dir_all(&dirs.identity);
        return Ok(());
    }
    if !args.yes {
        confirm(&format!("This erases {}.", plan.main_disk))?;
    }

    partition(args, &plan)?;
    if args.system.is_some() && !args.no_install {
        println!("{COPY_MARK}{}", args.target.display());
    }
    restore_data(args, &plan)?;
    let repo = install_repo(args, &dirs, &staged.doc, &plan, &origin)?;
    if args.no_install {
        println!(
            "Config repository at {} (skipped nixos-install)",
            repo.display()
        );
        return finish(args);
    }
    install(args, &dirs, &unlocked)?;
    boot_entry();
    println!("Installed {}.", backup::hostname(&staged.doc));
    finish(args)
}

/// `--from-store` (asked here) and `--store-routes` (written by
/// `--host`): the stores read over SSH.
fn open_stores(args: &RestoreArgs, admin_key: Option<&Path>) -> Result<Stores> {
    let pick = args.repo.is_none() && args.from_backup.is_none();
    let mut stores = store::open_stores(
        &args.from_store,
        admin_key,
        args.client.as_deref(),
        pick,
        !args.yes,
    )?;
    if let Some(f) = &args.store_routes {
        stores
            .routes
            .extend(crate::utils::fsutil::read_json::<Vec<store_ssh::StoreRoute>>(f)?);
    }
    Ok(stores)
}

/// `--from-backup` or a store's pick: the backup to restore from, and
/// the config repo in it when no repo is given (the admin key opens an
/// encrypted backup).
fn open_from_backup(
    args: &RestoreArgs,
    dirs: &Dirs,
    admin_keys: &[PathBuf],
    routes: &[StoreRoute],
) -> Result<Option<FromBackup>> {
    let access = Access {
        identities: args.backup_key.iter().chain(admin_keys).cloned().collect(),
        known_hosts: dirs.work.join("known_hosts"),
        work: dirs.work.join("backup"),
        own_ssh_config: false,
    };
    let (source, only) = match &args.from_backup {
        Some(spec) => (
            store::backup_source(spec, &dirs.work, admin_keys.first().map(PathBuf::as_path))?,
            true,
        ),
        None => {
            let mut picked = None;
            for r in routes {
                if let Some(s) = r.picked_source(&dirs.work)? {
                    picked = Some(s);
                    break;
                }
            }
            match picked {
                Some(s) => (s, false),
                None => return Ok(None),
            }
        }
    };
    access.warn_locked_keys();
    let source = backup::detect(&access, source)?;
    let repo = if args.repo.is_none() {
        let out = dirs.work.join("from-backup");
        let _ = fs::remove_dir_all(&out);
        println!(
            "Taking the config repo out of the backup ({}) …",
            source.describe()
        );
        backup::extract_config(&access, &source, &out)?;
        commit_uncommitted(&out)?;
        Some(out)
    } else {
        None
    };
    Ok(Some(FromBackup { source, repo, only }))
}

/// The repo to clone and the remote of the installed copy (the backup's copy
/// keeps its own).
fn repo_and_origin(
    args: &RestoreArgs,
    from_backup: Option<&FromBackup>,
) -> Result<(String, String)> {
    let backup_repo = from_backup.and_then(|fb| fb.repo.as_ref());
    let repo_url = match backup_repo {
        Some(r) => r.display().to_string(),
        None => args
            .repo
            .clone()
            .context("give the config repo, or --from-backup <backup>")?,
    };
    let origin = match (&args.origin, backup_repo) {
        (Some(o), _) => o.clone(),
        (None, Some(r)) => remote_url(r),
        (None, None) => default_origin(&repo_url),
    };
    Ok((repo_url, origin))
}

/// Steps 1–2: clone the repo (HEAD only: uncommitted changes in a source
/// checkout are not restored) and adapt it to this machine.
fn stage_and_adapt(args: &RestoreArgs, dirs: &Dirs, repo_url: &str) -> Result<Staged> {
    let staging = &dirs.staging;
    let _ = fs::remove_dir_all(staging);
    stage_repo(repo_url, staging)?;
    let settings_path = staging.join(SETTINGS_FILE);
    let mut doc = settings::load(&settings_path).context("the repository's settings.toml")?;

    let mut changes = Vec::new();
    if let Some(fs) = &args.disko {
        changes.push(set_disko(&mut doc, fs));
        fs::write(&settings_path, doc.to_string())?;
    }
    let disko_on = disko_enabled(&doc);
    let zfs = disko_zfs(&doc);
    // With Disko the target is always made fresh (a rerun after a failure
    // finds the last attempt still mounted). Without it, what is mounted is
    // the target.
    let mounted = !disko_on && is_mountpoint(&args.target);
    if !mounted && !disko_on {
        bail!(
            "Disko is off in this config: partition the disk by hand and mount it at {} (with /boot), then run neo restore again. Or turn on disko (disko.enabled, disko.filesystem = \"ext4\" for a plain filesystem) so restore partitions the disk itself",
            args.target.display()
        );
    }

    if disko_on {
        let disks = probe_local().map(|p| p.disks).unwrap_or_else(|e| {
            crate::say_warn!("{e:#}");
            Vec::new()
        });
        let prompt = Prompt { auto: false };
        let ask = !args.yes && std::io::stdin().is_terminal();
        let layout = disks::resolve(
            &doc,
            args.disk.as_deref(),
            &args.additional_disk,
            &disks,
            ask.then_some(&prompt),
            "this machine",
        )?;
        let written = layout.write(&mut doc);
        if !written.is_empty() {
            fs::write(&settings_path, doc.to_string())?;
            changes.extend(written);
        }
    }
    if !args.keep_hardware {
        // Disko declares the filesystems itself. A disk mounted by hand is
        // read from the target, so the new UUIDs replace the old machine's.
        let mut cmd = Command::new("nixos-generate-config");
        cmd.arg("--show-hardware-config");
        if mounted {
            cmd.arg("--root").arg(&args.target);
        } else {
            cmd.arg("--no-filesystems");
        }
        let hw = stdout_checked(&mut cmd, "nixos-generate-config")
            .context("could not make hardware-configuration.nix for this machine (pass --keep-hardware to keep the one in the repo)")?;
        changes.extend(write_hardware(staging, &hw)?);
    }
    if args.system.is_some() && !changes.is_empty() {
        bail!(
            "the system was built from another config than this machine needs ({}): run the restore again",
            changes.join(", ")
        );
    }
    commit_restore(staging, &changes)?;
    Ok(Staged { doc, zfs, mounted })
}

pub(crate) fn set_disko(doc: &mut DocumentMut, fs: &str) -> String {
    doc["disko"]["enabled"] = toml_edit::value(true);
    doc["disko"]["filesystem"] = toml_edit::value(fs);
    format!("disko.filesystem = {fs}")
}

pub(crate) fn write_hardware(staging: &Path, hw: &str) -> Result<Option<String>> {
    let hw = hw.trim();
    let path = staging.join("hardware-configuration.nix");
    if fs::read_to_string(&path).unwrap_or_default().trim() == hw {
        return Ok(None);
    }
    fs::write(&path, format!("{hw}\n")).with_context(|| format!("write {}", path.display()))?;
    Ok(Some("hardware-configuration.nix for this machine".into()))
}

pub(crate) fn commit_restore(staging: &Path, changes: &[String]) -> Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    execute_command(git(staging).args(["add", "-A"]))?;
    execute_command(git(staging).args([
        "commit",
        "-q",
        "-m",
        &format!("restore: {}", changes.join(", ")),
    ]))
}

/// Escrowed host key and the tokens for private plugins.
fn unlock(dirs: &Dirs, doc: &DocumentMut, key: Option<&Path>) -> Result<Unlocked> {
    let _ = fs::remove_dir_all(&dirs.identity);
    let identity = restore_identity(&dirs.staging, &dirs.identity, doc, key)?;
    let host_key = dirs.identity.join("etc/ssh/ssh_host_ed25519_key");
    let tokens = access_tokens(&dirs.staging, doc, key)?;
    let mut nix_config = "experimental-features = nix-command flakes\n".to_string();
    if let Some(t) = &tokens {
        nix_config.push_str(t);
        nix_config.push('\n');
    }
    Ok(Unlocked {
        identity,
        host_key,
        nix_config,
    })
}

fn partition(args: &RestoreArgs, plan: &Plan) -> Result<()> {
    cap_arc();
    if let Some(script) = &plan.disko_script {
        if is_mountpoint(&args.target) {
            let _ = Command::new("umount").arg("-R").arg(&args.target).status();
        }
        // The last attempt's pool (not a backup pool on an attached disk).
        if plan.zfs {
            let _ = Command::new("zpool").args(["export", &plan.pool]).status();
        }
        execute_command(Command::new(script).arg("--yes-wipe-all-disks"))?;
        cap_arc();
    }
    Ok(())
}

/// Data, from the next destination when one fails.
fn restore_data(args: &RestoreArgs, plan: &Plan) -> Result<()> {
    let (Some(first), Some(rel)) = (plan.first, &plan.config_rel) else {
        return Ok(());
    };
    let data_root = under(&args.target, &plan.root);
    let dataset = format!("{}/neo", plan.pool);
    fs::create_dir_all(&data_root)?;
    let mut errors = Vec::new();
    for (i, s) in plan.sources.iter().enumerate().skip(first) {
        if i != first {
            if let Err(e) = plan.usable(s, args.data_from.as_deref()) {
                crate::say_fail!("cannot read the backup {}: {e:#}", s.describe());
                errors.push(format!("{}: {e:#}", s.describe()));
                continue;
            }
            println!("→ trying the next backup: {}", s.describe());
            reset_data_root(&data_root, plan.zfs.then_some(dataset.as_str()))?;
        }
        let into = RestoreInto {
            data_from: args.data_from.as_deref(),
            target_root: &data_root,
            config_rel: rel,
            local_dataset: &dataset,
            root: &plan.root,
        };
        match backup::restore_into(&plan.access, s, &into) {
            Ok(()) => return Ok(()),
            Err(e) => {
                crate::say_fail!("restoring from {} failed: {e:#}", s.describe());
                errors.push(format!("{}: {e:#}", s.describe()));
            }
        }
    }
    bail!(
        "no backup destination could be restored: {}",
        errors.join("; ")
    )
}

/// The config repo and the host key on the target.
fn install_repo(
    args: &RestoreArgs,
    dirs: &Dirs,
    doc: &DocumentMut,
    plan: &Plan,
    origin: &str,
) -> Result<PathBuf> {
    let repo = under(&args.target, &plan.config_path);
    if repo.exists() && fs::read_dir(&repo)?.next().is_some() {
        bail!("{} already exists and is not empty", repo.display());
    }
    if let Some(parent) = repo.parent() {
        fs::create_dir_all(parent)?;
    }
    execute_command(
        Command::new("git")
            .args(["-c", "safe.directory=*", "clone", "-q", "--no-hardlinks"])
            .arg(&dirs.staging)
            .arg(&repo),
    )?;
    if origin.is_empty() || Path::new(origin).is_dir() {
        execute_command(git(&repo).args(["remote", "remove", "origin"]))?;
    } else {
        execute_command(git(&repo).args(["remote", "set-url", "origin", origin]))?;
    }
    if args.vm_copy.is_some() {
        refuse_pushes(&repo, &backup::hostname(doc))?;
    }
    if restore_identity(&repo, &args.target, doc, args.key.as_deref())? {
        println!(
            "✓ Host key restored from the escrow: same identity, secrets decrypt on first boot"
        );
    } else {
        crate::say_warn!(
            "No identity escrow: the machine gets a new host key (re-trust it on clients)"
        );
    }
    let uid = int_setting(doc, "uid", 1000);
    let gid = int_setting(doc, "gid", 1000);
    execute_command(
        Command::new("chown")
            .arg("-R")
            .arg(format!("{uid}:{gid}"))
            .arg(&repo),
    )?;
    let _ = fs::remove_dir_all(&dirs.identity);
    let _ = fs::remove_dir_all(dirs.work.join("backup"));
    Ok(repo)
}

const VM_COPY_PUSH_URL: &str = "neo-vm-copy::";

fn refuse_pushes(repo: &Path, hostname: &str) -> Result<()> {
    let has_origin = git(repo)
        .args(["remote", "get-url", "origin"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if has_origin {
        execute_command(git(repo).args([
            "config",
            "remote.origin.pushurl",
            &format!("{VM_COPY_PUSH_URL}{hostname}"),
        ]))?;
    }
    let hooks = repo.join(".git/hooks");
    fs::create_dir_all(&hooks)?;
    let hook = hooks.join("pre-push");
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\necho 'This config is a VM copy of {}; push from the real machine' >&2\nexit 1\n",
            hostname.replace('\'', "")
        ),
    )?;
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn wait_for_system(system: &Path, target: &Path) -> Result<()> {
    let done = Path::new(WORK_DIR).join(SYSTEM_COPIED);
    println!(
        "Waiting for {} (the client copies it into {}) …",
        system.display(),
        target.display()
    );
    let start = std::time::Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(&done) {
            let _ = fs::remove_file(&done);
            let text = text.trim();
            if text == "ok" {
                return Ok(());
            }
            bail!("the client could not copy the system: {text}");
        }
        if start.elapsed() > SYSTEM_WAIT {
            bail!(
                "the client did not copy the system within {} hours; run the restore again",
                SYSTEM_WAIT.as_secs() / 3600
            );
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

fn install(args: &RestoreArgs, dirs: &Dirs, unlocked: &Unlocked) -> Result<()> {
    if let Some(system) = &args.system {
        wait_for_system(system, &args.target)?;
        return execute_command(
            Command::new("nixos-install")
                .arg("--root")
                .arg(&args.target)
                .args(["--no-root-passwd", "--no-channel-copy", "--system"])
                .arg(system),
        );
    }
    // From the staging clone: the same commit, but owned by root. Nix refuses
    // the installed repo (owned by the neo user) as root ("not owned by
    // current user").
    execute_command(
        Command::new("nixos-install")
            .arg("--root")
            .arg(&args.target)
            .arg("--no-root-passwd")
            .arg("--flake")
            .arg(format!("{}#{}", dirs.staging.display(), args.config))
            .env("NIX_CONFIG", &unlocked.nix_config),
    )
}

/// Boot entry (UEFI): Neo's boot loader install puts NixOS first.
fn boot_entry() {
    if !Path::new("/sys/firmware/efi/efivars").exists() {
        return;
    }
    let Ok(out) = stdout_checked(&mut Command::new("efibootmgr"), "efibootmgr") else {
        return;
    };
    let first = out
        .lines()
        .find_map(|l| l.strip_prefix("BootOrder: "))
        .and_then(|o| o.split(',').next())
        .unwrap_or("");
    let ours = out
        .lines()
        .any(|l| l.starts_with(&format!("Boot{first}")) && l.contains("NixOS"));
    if ours {
        crate::say_ok!("Firmware boots NixOS first (Boot{first})");
    } else {
        crate::say_warn!("NixOS is not first in the firmware boot order:\n{out}");
    }
}

fn finish(args: &RestoreArgs) -> Result<()> {
    if args.shred_key {
        for k in args.key.iter().chain(&args.backup_key) {
            let _ = fs::remove_file(k);
        }
    }
    if args.reboot {
        println!("Rebooting …");
        let _ = Command::new("sync").status();
        let _ = Command::new("umount").arg("-R").arg(&args.target).status();
        let _ = Command::new("zpool").args(["export", "-a"]).status();
        execute_command(Command::new("systemd-run").args([
            "--on-active=3",
            "systemctl",
            "reboot",
        ]))?;
    } else {
        println!(
            "Reboot when ready (umount -R {} && zpool export -a && reboot).",
            args.target.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::fsutil::TempDir;

    #[test]
    fn a_vm_copy_pushes_nowhere() {
        let t = TempDir::new("neo-vm-copy").unwrap();
        let bare = t.join("origin.git");
        execute_command(
            Command::new("git")
                .args(["init", "-q", "--bare"])
                .arg(&bare),
        )
        .unwrap();
        let repo = t.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("settings.toml"), "x = 1\n").unwrap();
        commit_uncommitted(&repo).unwrap();
        execute_command(git(&repo).args(["remote", "add", "origin"]).arg(&bare)).unwrap();
        refuse_pushes(&repo, "wohlen").unwrap();
        let url = stdout_checked(
            git(&repo).args(["config", "remote.origin.pushurl"]),
            "git config",
        )
        .unwrap();
        assert_eq!(url.trim(), "neo-vm-copy::wohlen");
        let origin = git(&repo)
            .args(["push", "-q", "origin", "HEAD"])
            .output()
            .unwrap();
        assert!(!origin.status.success());
        let other = git(&repo)
            .arg("push")
            .arg(&bare)
            .arg("HEAD:x")
            .output()
            .unwrap();
        assert!(!other.status.success());
        assert!(
            String::from_utf8_lossy(&other.stderr).contains("VM copy of wohlen"),
            "{}",
            String::from_utf8_lossy(&other.stderr)
        );
        assert!(git(&repo)
            .args(["fetch", "-q", "origin"])
            .status()
            .unwrap()
            .success());
    }
}
