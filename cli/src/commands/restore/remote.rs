//! Remote mode: `neo restore <repo> --host root@IP` from a client. Brings the
//! target into a NixOS installer (nixos-anywhere kexec) when it is not one,
//! copies the repo, the admin key and this neo into its RAM and runs the local
//! mode there as a systemd unit, streaming its journal back.

use anyhow::{bail, Context, Result};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::disks;
use super::local::{
    commit_restore, default_origin, set_disko, stage_repo, write_hardware, COPY_MARK,
    SYSTEM_COPIED, WORK_DIR,
};
use super::remote_store::{self, ROUTES_FILE};
use super::store;
use super::{BuildOn, DataSource, RestoreArgs, DEFAULT_TARGET};
use crate::commands::bootstrap::probe::probe;
use crate::commands::bootstrap::prompt::Prompt;
use crate::utils::backup::config_repo::{commit_uncommitted, remote_url};
use crate::utils::backup::store_ssh::StoreRoute;
use crate::utils::backup::{self, default_key, Access, Source};
use crate::utils::command::execute_command;
use crate::utils::command::{
    confirm, nix_command, output_with_stdin, shell_quote, shell_words, stdout_checked,
};
use crate::utils::fsutil::TempDir;
use crate::utils::settings;
use crate::utils::ssh::{self, Login};

const UNIT: &str = "neo-restore";

const RESULT_MARK: &str = "NEO-RESTORE-RESULT=";
/// The keys in the installer's work folder.
pub(super) const ADMIN_KEY: &str = "admin-key";
pub(super) const BACKUP_KEY: &str = "backup-key";

impl RestoreArgs {
    /// `neo restore` arguments for the target (not yet shell-quoted), the same for
    /// its preflight and its run. `run` adds what only applies to the run. A new
    /// field fails to compile here until it is forwarded or marked client-only.
    pub(super) fn forwarded_argv(&self, origin: &str) -> Vec<String> {
        let RestoreArgs {
            // Replaced: copied into the installer's work folder.
            repo: _,
            key: _,
            // Client-only.
            host: _,
            neo: _,
            build_on: _,
            vm: _,
            on: _,
            original: _,
            force: _,
            memory: _,
            cores: _,
            disk_size: _,
            ssh_port: _,
            forward: _,
            backup_dir: _,
            keep_on_failure: _,
            // Client-only: asked here and passed on as `store_routes`.
            from_store: _,
            client: _,
            store_via: _,
            // Added per stage: --check for the preflight; --yes, --shred-key and
            // --reboot for the run.
            check: _,
            yes: _,
            reboot: _,
            shred_key: _,
            // Passed on as the resolved `origin` argument.
            origin: _,
            from_backup,
            store_routes,
            disk,
            additional_disk,
            disko,
            data,
            data_from,
            backup_key,
            keep_hardware,
            target,
            config,
            no_install,
            vm_copy,
            disko_script,
            system,
        } = self;
        let mut argv: Vec<String> = vec![
            "restore".into(),
            format!("{WORK_DIR}/repo"),
            "--origin".into(),
            origin.into(),
            "--key".into(),
            format!("{WORK_DIR}/{ADMIN_KEY}"),
            "--config".into(),
            config.clone(),
        ];
        let mut opt = |flag: &str, value: Option<String>| {
            if let Some(v) = value {
                argv.extend([flag.to_string(), v]);
            }
        };
        opt("--disk", disk.clone());
        for o in additional_disk {
            opt("--additional-disk", Some(o.to_string()));
        }
        opt("--disko", disko.clone());
        opt(
            "--data-from",
            data_from.as_ref().map(|p| p.display().to_string()),
        );
        opt("--from-backup", from_backup.clone());
        opt("--vm-copy", vm_copy.clone());
        opt(
            "--disko-script",
            disko_script.as_ref().map(|p| p.display().to_string()),
        );
        opt("--system", system.as_ref().map(|p| p.display().to_string()));
        opt(
            "--store-routes",
            store_routes
                .as_ref()
                .map(|_| format!("{WORK_DIR}/{ROUTES_FILE}")),
        );
        opt(
            "--backup-key",
            backup_key
                .as_ref()
                .map(|_| format!("{WORK_DIR}/{BACKUP_KEY}")),
        );
        opt(
            "--target",
            (target.as_os_str() != DEFAULT_TARGET).then(|| target.display().to_string()),
        );
        if *data == DataSource::None {
            argv.extend(["--data".to_string(), "none".to_string()]);
        }
        if *keep_hardware {
            argv.push("--keep-hardware".into());
        }
        if *no_install {
            argv.push("--no-install".into());
        }
        argv
    }
}

/// A NixOS installer: root on tmpfs (or the ISO's overlay) and nixos-install.
pub(crate) const INSTALLER_TEST: &str = "test -e /etc/NIXOS && command -v nixos-install >/dev/null && case $(findmnt -no FSTYPE /) in tmpfs|overlay|rootfs) true;; *) false;; esac";

pub(super) struct Target {
    /// Ephemeral; the admin key also logs in (besides the agent and ssh's defaults).
    pub(super) login: Login,
    key: PathBuf,
}

impl Target {
    fn new(spec: &str, key: PathBuf) -> Self {
        Self {
            login: Login::new(spec, Some(&key), true),
            key,
        }
    }

    /// ssh with the options, without the host (for `-N -R …`).
    pub(super) fn ssh_command(&self) -> Command {
        let mut c = Command::new("ssh");
        c.args(self.login.opts());
        c
    }

    /// With your agent forwarded (`-A`): the new machine logs in to the store
    /// server with it (store over SSH, direct).
    pub(super) fn ssh_agent(&self, script: &str) -> Command {
        let mut c = Command::new("ssh");
        c.args(self.login.opts())
            .args(["-A", "-o", "ForwardAgent=yes"])
            .arg(&self.login.user_host)
            .arg(script);
        c
    }

    /// A private file `dir/name` on the new machine.
    pub(super) fn write_file(&self, dir: &str, name: &str, content: &[u8]) -> Result<()> {
        let out = output_with_stdin(
            &mut self.login.ssh(&format!(
                "umask 077; mkdir -p {d} && cat > {d}/{name}",
                d = shell_quote(dir)
            )),
            content,
            "write a file on the new machine",
        )?;
        if !out.status.success() {
            bail!("writing {dir}/{name} on {} failed", self.login.user_host);
        }
        Ok(())
    }

    fn nix_to_store(&self, args: &[&str]) -> Command {
        let mut c = nix_command("nix");
        c.args(args)
            .args(["--no-check-sigs", "--to"])
            .arg(format!("ssh-ng://{}", self.login.user_host))
            .env("NIX_SSHOPTS", self.login.opts().join(" "));
        c
    }

    fn kexec(&self) -> Result<()> {
        // nixos-anywhere wants a system to install even for the kexec phase alone:
        // hand it a placeholder store path.
        let tmp = TempDir::new("neo-restore-fake")?;
        fs::write(tmp.join("system"), "x86_64-linux")?;
        let out = stdout_checked(
            nix_command("nix")
                .args(["store", "add-path"])
                .arg(tmp.path())
                .args(["--name", "neo-restore-placeholder"]),
            "nix store add-path",
        )?;
        let p = out.trim().to_string();
        let mut anywhere = Command::new("nixos-anywhere");
        anywhere.args([
            "--phases",
            "kexec",
            "--store-paths",
            &p,
            &p,
            "--target-host",
            &self.login.user_host,
        ]);
        if let Some(port) = &self.login.port {
            anywhere.args(["--ssh-port", port]);
        }
        // Not `-i`: that ssh-adds the key to the user's agent (a gpg-agent then
        // asks for a passphrase to store it).
        anywhere
            .arg("--ssh-option")
            .arg(format!("IdentityFile={}", self.key.display()));
        execute_command(&mut anywhere)?;
        println!("Waiting for the installer …");
        if !ssh::poll_until(Duration::from_secs(600), Duration::from_secs(5), || {
            self.login.ok(INSTALLER_TEST)
        }) {
            bail!(
                "{} did not come back as a NixOS installer",
                self.login.user_host
            );
        }
        Ok(())
    }

    fn map_disks(
        &self,
        args: &RestoreArgs,
        fwd: &mut RestoreArgs,
        repo: &Path,
    ) -> Result<Option<disks::Layout>> {
        let doc =
            settings::load(&repo.join(settings::FILE)).context("the repository's settings.toml")?;
        if args.disko.is_none() && !settings::disko_enabled(&doc) {
            return Ok(None);
        }
        let login = if self.login.ok(INSTALLER_TEST) {
            self.login.clone()
        } else {
            Login {
                ephemeral: false,
                ..self.login.clone()
            }
        };
        let disks = probe(&login)?.disks;
        let prompt = Prompt { auto: false };
        let layout = disks::resolve(
            &doc,
            args.disk.as_deref(),
            &args.additional_disk,
            &disks,
            (!args.yes).then_some(&prompt),
            &self.login.user_host,
        )?;
        println!("Disks on {}:", self.login.user_host);
        layout.print(&disks);
        fwd.disk = Some(layout.main.clone());
        fwd.additional_disk = layout.overrides();
        Ok(Some(layout))
    }

    fn hardware_config(&self, disko: bool, target: &Path) -> Result<String> {
        let host = &self.login.user_host;
        let script = if disko {
            "nixos-generate-config --show-hardware-config --no-filesystems".to_string()
        } else {
            let t = shell_quote(&target.display().to_string());
            if !self
                .login
                .ok(&format!("findmnt -n --mountpoint {t} >/dev/null"))
            {
                bail!(
                    "Disko is off in this config: partition the disk of {host} by hand and mount it at {} (with /boot), then run neo restore again",
                    target.display()
                );
            }
            format!("nixos-generate-config --show-hardware-config --root {t}")
        };
        self.login.output(&script).with_context(|| {
            format!("could not make hardware-configuration.nix on {host} (pass --keep-hardware to keep the one in the repo)")
        })
    }

    fn build_here(
        &self,
        args: &RestoreArgs,
        fwd: &mut RestoreArgs,
        repo: &Path,
        layout: Option<&disks::Layout>,
    ) -> Result<Built> {
        let path = repo.join(settings::FILE);
        let mut doc = settings::load(&path).context("the repository's settings.toml")?;
        let mut changes = Vec::new();
        if let Some(fs) = &args.disko {
            changes.push(set_disko(&mut doc, fs));
            fwd.disko = None;
        }
        if let Some(l) = layout {
            changes.extend(l.write(&mut doc));
            fwd.additional_disk = Vec::new();
        }
        if !changes.is_empty() {
            fs::write(&path, doc.to_string())
                .with_context(|| format!("write {}", path.display()))?;
        }
        let disko = settings::disko_enabled(&doc);
        if !args.keep_hardware {
            let hw = self.hardware_config(disko, &args.target)?;
            changes.extend(write_hardware(repo, &hw)?);
            fwd.keep_hardware = true;
        }
        commit_restore(repo, &changes)?;
        let build = |a: &str| -> Result<PathBuf> {
            let attr = format!(
                "{}#nixosConfigurations.{}.config.system.build.{a}",
                repo.display(),
                args.config
            );
            let out = stdout_checked(
                nix_command("nix")
                    .args(["build", "--no-link", "--print-out-paths"])
                    .arg(attr)
                    .stderr(Stdio::inherit()),
                &format!("nix build {a}"),
            )
            .context("the configuration does not build here")?;
            Ok(PathBuf::from(out.trim()))
        };
        println!(
            "Building the system here (nixosConfigurations.{}; the first run builds a lot) …",
            args.config
        );
        let system = build("toplevel")?;
        let disko_script = if disko {
            Some(build("diskoScript")?)
        } else {
            None
        };
        if let Some(d) = &disko_script {
            println!(
                "Copying the disk layout script to {} …",
                self.login.user_host
            );
            let copied = self
                .nix_to_store(&["copy", "--substitute-on-destination"])
                .arg(d)
                .status()
                .context("nix copy")?;
            if !copied.success() {
                bail!("copying {} to {} failed", d.display(), self.login.user_host);
            }
        }
        fwd.system = Some(system.clone());
        fwd.disko_script = disko_script;
        Ok(Built { system })
    }

    fn copy_system(&self, system: &Path, root: &str) -> Command {
        let store = format!("local?root={root}")
            .replace('%', "%25")
            .replace('?', "%3F")
            .replace('=', "%3D")
            .replace('/', "%2F");
        let mut c = nix_command("nix");
        c.args([
            "copy",
            "--no-check-sigs",
            "--substitute-on-destination",
            "--to",
        ])
        .arg(format!(
            "ssh-ng://{}?remote-store={store}",
            self.login.user_host
        ))
        .arg(system)
        .env("NIX_SSHOPTS", self.login.opts().join(" "));
        c
    }

    /// An installer already? Otherwise kexec into one (the disk is not touched).
    fn ensure_installer(&self, yes: bool) -> Result<()> {
        if self.login.ok(INSTALLER_TEST) {
            return Ok(());
        }
        let host = &self.login.user_host;
        let known_host = Login {
            ephemeral: false,
            ..self.login.clone()
        };
        if !known_host.ok("true") {
            bail!("cannot log in to {host} as root with your SSH key");
        }
        println!(
            "{host} is not a NixOS installer: nixos-anywhere will boot one into its RAM (kexec)."
        );
        if !yes {
            confirm("The running system on it stops.")?;
        }
        self.kexec()
    }

    /// Where the running neo comes from: the wrapper's store path, copied to the
    /// target, or a flake ref run there.
    fn neo(&self, args: &RestoreArgs, repo: &Path) -> Result<String> {
        if let Some(r) = &args.neo {
            return Ok(nix_run_neo(r));
        }
        if let Ok(pkg) = env::var("NEO_PACKAGE") {
            if pkg.starts_with("/nix/store/") && Path::new(&pkg).exists() {
                println!("Copying this neo to {} …", self.login.user_host);
                let copied = self
                    .nix_to_store(&["copy"])
                    .arg(&pkg)
                    .status()
                    .context("nix copy")?;
                if copied.success() {
                    return Ok(format!("{pkg}/bin/neo"));
                }
                crate::say_warn!("nix copy failed, running the neo pinned in the repo instead");
            }
        }
        Ok(nix_run_neo(&pinned_neo(repo)))
    }

    fn copy_repo_and_key(&self, staged: &Path) -> Result<()> {
        let host = &self.login.user_host;
        println!("Copying the config repo and your key into the installer's RAM …");
        let mut tar = Command::new("tar")
            .arg("-C")
            .arg(staged)
            .args(["-cf", "-", "config"])
            .stdout(Stdio::piped())
            .spawn()
            .context("tar")?;
        let unpack = self.login.ssh(&format!("set -e; rm -rf {WORK_DIR}/repo {WORK_DIR}/config; mkdir -p {WORK_DIR}; chmod 700 {WORK_DIR}; tar -C {WORK_DIR} -xf -; mv {WORK_DIR}/config {WORK_DIR}/repo; chown -R root:root {WORK_DIR}/repo"),
        )
        .stdin(tar.stdout.take().context("tar stdout")?)
        .status()?;
        if !tar.wait()?.success() || !unpack.success() {
            bail!("copying the repo to {host} failed");
        }
        self.copy_private_file(&self.key, ADMIN_KEY)
            .with_context(|| format!("copying the key to {host} failed"))
    }

    /// A key file into the installer's work folder, readable by root only.
    fn copy_private_file(&self, from: &Path, name: &str) -> Result<()> {
        let file = fs::File::open(from).with_context(|| format!("open {}", from.display()))?;
        if !self
            .login
            .ssh(&format!("umask 077; cat > {WORK_DIR}/{name}"))
            .stdin(file)
            .status()?
            .success()
        {
            bail!("writing {name} failed");
        }
        Ok(())
    }

    /// Keys out of the installer's RAM when no restore follows. A started
    /// restore removes them itself (--shred-key).
    fn remove_keys(&self) {
        self.login.ok(&format!(
            "rm -f {WORK_DIR}/{ADMIN_KEY} {WORK_DIR}/{BACKUP_KEY}"
        ));
    }

    /// Every locked input (nixpkgs, neo, plugins) into the installer's store:
    /// fetched here with this computer's credentials, so private plugins need
    /// no tokens there and the target does not download them again.
    fn copy_inputs(&self, repo: &Path) -> Result<()> {
        println!("Copying the config's inputs to {} …", self.login.user_host);
        let archived = self
            .nix_to_store(&["flake", "archive"])
            .arg(repo)
            .status()
            .context("nix flake archive")?;
        if !archived.success() {
            crate::say_warn!("Copying the inputs failed; the target fetches them itself");
        }
        Ok(())
    }

    /// Stream the unit's journal until it ends; fail unless it succeeded.
    fn follow(&self, rebooting: bool, built: Option<&Built>) -> Result<()> {
        let host = &self.login.user_host;
        let script = format!(
            "journalctl -fu {UNIT} -o cat -n all & j=$!; \
             while [ \"$(systemctl show -p ActiveState --value {UNIT})\" != inactive ] && [ \"$(systemctl show -p ActiveState --value {UNIT})\" != failed ]; do sleep 2; done; \
             sleep 1; kill $j; echo {RESULT_MARK}$(systemctl show -p Result --value {UNIT})"
        );
        let mut child = self
            .login
            .ssh(&script)
            .stdout(Stdio::piped())
            .spawn()
            .context("follow the restore")?;
        let mut result = None;
        let mut saw_reboot = false;
        let mut copy = None;
        for line in BufReader::new(child.stdout.take().context("ssh stdout")?).lines() {
            let line = line.unwrap_or_default();
            if let Some(r) = line.strip_prefix(RESULT_MARK) {
                result = Some(r.to_string());
            } else if let (Some(root), Some(b), None) =
                (line.strip_prefix(COPY_MARK), built, copy.as_ref())
            {
                println!(
                    "Copying the system built here into {root} on {host} (paths in a public cache come from there) …"
                );
                copy = Some(SystemCopy::start(self, &b.system, root));
            } else {
                saw_reboot |= line.starts_with("Rebooting");
                println!("{line}");
            }
        }
        let _ = child.wait();
        if let Some(c) = copy {
            c.stop();
        }
        match result.as_deref() {
            Some("success") => {
                crate::say_ok!("Restore finished on {host}");
                Ok(())
            }
            None if rebooting && saw_reboot => {
                crate::say_ok!("Restore finished; {host} is rebooting into the restored system");
                Ok(())
            }
            Some(r) => {
                bail!("the restore on {host} failed ({r}); its last lines are above. The whole log: ssh {host} journalctl -u {UNIT}")
            }
            None => bail!("lost the connection to {host}; the restore may still run: ssh {host} journalctl -fu {UNIT}"),
        }
    }
}

pub(super) struct Built {
    system: PathBuf,
}

struct SystemCopy {
    child: Arc<Mutex<Option<Child>>>,
    thread: std::thread::JoinHandle<()>,
}

impl SystemCopy {
    fn start(target: &Target, system: &Path, root: &str) -> Self {
        let target = Target {
            login: target.login.clone(),
            key: target.key.clone(),
        };
        let child = target.copy_system(system, root).spawn();
        let started = child.is_ok();
        let child = Arc::new(Mutex::new(child.ok()));
        let slot = child.clone();
        let thread = std::thread::spawn(move || {
            let status = loop {
                let Ok(mut guard) = slot.lock() else {
                    break None;
                };
                let Some(c) = guard.as_mut() else {
                    break None;
                };
                match c.try_wait() {
                    Ok(Some(st)) => break Some(st),
                    Ok(None) => {}
                    Err(_) => break None,
                }
                drop(guard);
                std::thread::sleep(Duration::from_secs(1));
            };
            let msg = match status {
                Some(st) if st.success() => "ok".to_string(),
                Some(st) => format!("nix copy failed ({st}); its output is on the client"),
                None if !started => "nix copy did not start on the client".to_string(),
                None => "nix copy was stopped".to_string(),
            };
            match target.write_file(WORK_DIR, SYSTEM_COPIED, format!("{msg}\n").as_bytes()) {
                Err(e) => crate::say_fail!(
                    "could not tell {} about the copy: {e:#}",
                    target.login.user_host
                ),
                Ok(()) if msg == "ok" => {
                    crate::say_ok!("System copied to {}", target.login.user_host)
                }
                Ok(()) => crate::say_fail!("{msg}"),
            }
        });
        Self { child, thread }
    }

    fn stop(self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(c) = guard.as_mut() {
                if matches!(c.try_wait(), Ok(None)) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        }
        let _ = self.thread.join();
    }
}

fn nix_run_neo(flake_ref: &str) -> String {
    format!(
        "nix --extra-experimental-features 'nix-command flakes' run {}#neo --",
        shell_quote(flake_ref)
    )
}

/// The neo revision the config's flake.lock pins (github inputs), else the default.
fn pinned_neo(repo: &Path) -> String {
    let lock = fs::read_to_string(repo.join("flake.lock")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&lock).unwrap_or_default();
    let l = &v["nodes"]["neo"]["locked"];
    match (
        l["type"].as_str(),
        l["owner"].as_str(),
        l["repo"].as_str(),
        l["rev"].as_str(),
    ) {
        (Some("github"), Some(o), Some(r), Some(rev)) => format!("github:{o}/{r}/{rev}"),
        _ => crate::utils::profile::DEFAULT_NEO_INPUT.into(),
    }
}

pub(super) struct Prepared {
    key: PathBuf,
    stores: store::Stores,
    from_backup: Option<String>,
    backup_key: Option<PathBuf>,
    tmp: TempDir,
    pub(super) origin: String,
}

impl Prepared {
    pub(super) fn repo(&self) -> PathBuf {
        self.tmp.join("config")
    }

    pub(super) fn key(&self) -> &Path {
        &self.key
    }

    pub(super) fn stores(&self) -> &store::Stores {
        &self.stores
    }

    pub(super) fn read_from(&mut self, backup: &str) {
        self.from_backup = Some(backup.to_string());
    }
}

pub fn run(args: &RestoreArgs, host: &str) -> Result<()> {
    let prepared = prepare(args)?;
    run_prepared(args, host, prepared)
}

pub(super) fn prepare(args: &RestoreArgs) -> Result<Prepared> {
    let key = args
        .key
        .clone()
        .or_else(default_key)
        .context("pass --key with an admin ssh-ed25519 private key")?;
    // What the new machine gets: the stores over SSH become routes it can use.
    let mut fwd = args.clone();
    let mut stores = store::open_stores(
        &args.from_store,
        Some(&key),
        args.client.as_deref(),
        args.repo.is_none() && args.from_backup.is_none(),
        !args.yes,
    )?;
    if let Some(spec) = &args.from_backup {
        // ssh+store:// works from here only: the new machine gets the way in.
        if let Some(route) = store::spec_route(spec, Some(&key))? {
            stores.routes.push(route);
            fwd.from_backup = None;
        }
    }
    if fwd.backup_key.is_none() {
        // The key that opens the store's pick, when it is not --key.
        fwd.backup_key = stores.key.clone().filter(|k| k != &key);
    }
    // Unreadable keys must show now, not after the kexec stopped the running system.
    for k in std::iter::once(&key).chain(&fwd.backup_key) {
        fs::File::open(k).with_context(|| format!("open {}", k.display()))?;
        if crate::utils::ssh::has_passphrase(k) {
            eprintln!(
                "! {} has a passphrase. The new machine gets a copy of the file and logs in to the backup without prompts, so it can use the key only through your forwarded SSH agent (--from-store with the direct way, the key loaded with ssh-add). Otherwise the login fails with \"Permission denied (publickey)\": use a key without a passphrase for the login (--backup-key).",
                k.display()
            );
        }
    }

    // Stage it on the client: it has the credentials for a private repo. Without
    // a repo, take it out of the backup here (the admin key opens it).
    let tmp = TempDir::new("neo-restore")?;
    let local = tmp.join("config");
    let from_backup = match &fwd.from_backup {
        Some(spec) => {
            if spec.starts_with('/') || spec.starts_with('.') {
                bail!("with --host, --from-backup takes user@host:folder, ssh://… or https://…; for a disk attached to the new machine use --data-from or run neo restore on it");
            }
            Some(Source::from_location(spec)?)
        }
        None => {
            let mut picked = None;
            for r in &stores.routes {
                if let Some(s) = r.picked_source(&tmp.join("backup"))? {
                    picked = Some(s);
                    break;
                }
            }
            picked
        }
    };
    let repo = args.repo.as_deref();
    if let (None, Some(source)) = (repo, &from_backup) {
        let access = Access {
            identities: fwd
                .backup_key
                .iter()
                .cloned()
                .chain([key.clone()])
                .collect(),
            known_hosts: tmp.join("known_hosts"),
            work: tmp.join("backup"),
            own_ssh_config: false,
        };
        let source = backup::detect(&access, source.clone())?;
        println!(
            "Taking the config repo out of the backup ({}) …",
            source.describe()
        );
        backup::extract_config(&access, &source, &local)?;
        let _ = fs::remove_dir_all(tmp.join("backup"));
        commit_uncommitted(&local)?;
    } else {
        let repo = repo.context("give the config repo, or --from-backup <backup>")?;
        stage_repo(repo, &local)?;
    }
    let origin = match (&args.origin, repo) {
        (Some(o), _) => o.clone(),
        (None, None) => remote_url(&local),
        (None, Some(r)) => default_origin(r),
    };
    Ok(Prepared {
        key,
        stores,
        from_backup: fwd.from_backup,
        backup_key: fwd.backup_key,
        tmp,
        origin,
    })
}

pub(super) fn run_prepared(args: &RestoreArgs, host: &str, prepared: Prepared) -> Result<()> {
    let Prepared {
        key,
        stores,
        from_backup,
        backup_key,
        tmp,
        origin,
    } = prepared;
    let local = tmp.join("config");
    let mut fwd = args.clone();
    fwd.from_backup = from_backup;
    fwd.backup_key = backup_key;
    let target = Target::new(host, key.clone());
    let host = target.login.user_host.as_str();
    let store_clients = clients_per_store(&local, &stores.routes);
    let layout = target.map_disks(args, &mut fwd, &local)?;

    target.ensure_installer(args.yes)?;
    let built = match args.build_on {
        Some(BuildOn::Client) => {
            Some(target.build_here(args, &mut fwd, &local, layout.as_ref())?)
        }
        _ => None,
    };
    target.copy_repo_and_key(tmp.path())?;
    if let Some(k) = &fwd.backup_key {
        target
            .copy_private_file(k, BACKUP_KEY)
            .with_context(|| format!("copying the backup key to {host} failed"))?;
    }
    let mut paths = None;
    if !stores.routes.is_empty() && args.data == DataSource::Backup {
        let (routes, p) = remote_store::open(
            &target,
            &stores.routes,
            &store_clients,
            args.store_via,
            fwd.backup_key.is_some(),
        )?;
        target.write_file(WORK_DIR, ROUTES_FILE, &serde_json::to_vec_pretty(&routes)?)?;
        fwd.store_routes = Some(PathBuf::from(format!("{WORK_DIR}/{ROUTES_FILE}")));
        paths = Some(p);
    }
    let close = |paths: &mut Option<remote_store::StorePaths>| {
        if let Some(p) = paths {
            p.close(&target);
        }
    };
    let neo = target.neo(args, &local)?;
    if built.is_none() {
        target.copy_inputs(&local)?;
    }
    // The clone holds the config: gone before the long part starts.
    drop(tmp);

    let cmd = format!("{neo} {}", shell_words(fwd.forwarded_argv(&origin)));

    // Plan first (no changes), then the run after a yes here.
    let check = format!("{cmd} --check");
    println!("Checking on {host} …");
    if !target
        .login
        .ssh(&format!("PATH=/run/current-system/sw/bin:$PATH {check}"))
        .status()?
        .success()
    {
        target.remove_keys();
        close(&mut paths);
        bail!("the preflight on {host} failed (see above); nothing was changed");
    }
    if let Some(p) = &paths {
        for l in &p.lines {
            println!("  store     {l}");
        }
        println!();
    }
    if args.check {
        target.remove_keys();
        close(&mut paths);
        return Ok(());
    }
    if !args.yes {
        if let Err(e) = confirm("Restore with this plan?") {
            target.remove_keys();
            close(&mut paths);
            println!("{host} runs the NixOS installer now; its disks are not touched.");
            return Err(e);
        }
    }
    let reboot = if args.reboot { " --reboot" } else { "" };
    let start = format!(
        "systemctl reset-failed {UNIT} 2>/dev/null; systemd-run --unit={UNIT} -p LimitNOFILE=1048576 -p WorkingDirectory=/root -E HOME=/root -E PATH=/run/current-system/sw/bin {cmd} --yes --shred-key{reboot}"
    );
    execute_command(&mut target.login.ssh(&start))?;
    println!("Restore runs on {host} as unit {UNIT}; it keeps going if this connection drops (ssh root@… journalctl -fu {UNIT}).");
    if paths.as_ref().is_some_and(|p| p.has_relay()) {
        crate::say_warn!("The data comes through this computer: keep this terminal open until the data is copied (step 6).");
    }
    let result = target.follow(args.reboot, built.as_ref());
    let relay_dropped = paths
        .as_mut()
        .is_some_and(|p| p.has_relay() && !p.relays_alive());
    close(&mut paths);
    match result {
        Err(e) if relay_dropped => Err(e.context(
            "the relay through your computer stopped; run the same command again (it starts the copy over)",
        )),
        r => r,
    }
}

/// The store accounts each route serves: the picked client and the
/// `storeClient` of every destination in the config with that store.
fn clients_per_store(repo: &Path, routes: &[StoreRoute]) -> Vec<Vec<String>> {
    let sources = crate::utils::settings::load(&repo.join(crate::utils::settings::FILE))
        .ok()
        .and_then(|doc| Source::from_settings(&doc).ok())
        .unwrap_or_default();
    routes
        .iter()
        .map(|r| {
            let mut clients: Vec<String> = r.picked.iter().map(|p| p.client.clone()).collect();
            for s in &sources {
                if let Some(st) = s.store.as_ref().filter(|st| st.url == r.url) {
                    if !clients.contains(&st.client) {
                        clients.push(st.client.clone());
                    }
                }
            }
            clients
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The target's clap parses what the client sends.
    fn parse(argv: &[String]) -> RestoreArgs {
        use clap::{Args, FromArgMatches};
        let cmd = RestoreArgs::augment_args(clap::Command::new("neo"));
        let m = cmd
            .try_get_matches_from(
                std::iter::once("neo").chain(argv[1..].iter().map(String::as_str)),
            )
            .unwrap();
        RestoreArgs::from_arg_matches(&m).unwrap()
    }

    fn all_set() -> RestoreArgs {
        RestoreArgs {
            repo: Some("/home/me/config".into()),
            from_backup: Some("me@backup:it's here".into()),
            from_store: vec!["homeserver@brugg".into()],
            client: Some("meilen".into()),
            store_via: super::super::StoreVia::Relay,
            store_routes: Some("/tmp/routes.json".into()),
            host: Some("root@box".into()),
            disk: Some("/dev/disk/by-id/a b".into()),
            additional_disk: vec!["/var/neo/DATA/Media=/dev/sdb".parse().unwrap()],
            disko: Some("ext4".into()),
            key: Some("/home/me/.ssh/admin".into()),
            data: DataSource::None,
            data_from: Some("/mnt/old disk".into()),
            backup_key: Some("/home/me/.ssh/backup".into()),
            keep_hardware: true,
            check: true,
            yes: true,
            reboot: true,
            target: "/mnt2".into(),
            config: "other".into(),
            no_install: true,
            neo: Some("github:me/neo".into()),
            origin: Some("ignored".into()),
            shred_key: true,
            vm: Some("wohlen".into()),
            on: Some("homeserver@brugg".into()),
            original: Some("homeserver@wohlen".into()),
            force: true,
            memory: 16 << 30,
            cores: 8,
            disk_size: Some(256 << 30),
            ssh_port: Some(22230),
            forward: vec!["8443:443".parse().unwrap()],
            backup_dir: Some("/srv/backup".into()),
            keep_on_failure: true,
            vm_copy: Some("wohlen".into()),
            build_on: Some(super::super::BuildOn::Client),
            disko_script: Some("/nix/store/x-disko".into()),
            system: Some("/nix/store/y-system".into()),
        }
    }

    #[test]
    fn every_flag_reaches_the_target() {
        let args = all_set();
        let got = parse(&args.forwarded_argv("git@github.com:me/c.git"));
        assert_eq!(got.repo.as_deref(), Some("/root/neo-restore/repo"));
        assert_eq!(got.origin.as_deref(), Some("git@github.com:me/c.git"));
        assert_eq!(got.key, Some("/root/neo-restore/admin-key".into()));
        assert_eq!(got.backup_key, Some("/root/neo-restore/backup-key".into()));
        assert_eq!(got.from_backup, args.from_backup);
        assert_eq!(
            got.store_routes,
            Some("/root/neo-restore/store-routes.json".into())
        );
        // The logins work from here only; the target gets the routes.
        assert!(got.from_store.is_empty() && got.client.is_none());
        assert_eq!(got.disk, args.disk);
        assert_eq!(got.additional_disk, args.additional_disk);
        assert_eq!(got.disko, args.disko);
        assert_eq!(got.data, args.data);
        assert_eq!(got.data_from, args.data_from);
        assert_eq!(got.target, args.target);
        assert_eq!(got.config, args.config);
        assert!(got.keep_hardware && got.no_install);
        assert_eq!(got.vm_copy.as_deref(), Some("wohlen"));
        assert_eq!(got.disko_script, args.disko_script);
        assert_eq!(got.system, args.system);
        assert!(got.build_on.is_none());
        // Client-only or added per stage.
        assert!(got.host.is_none() && got.neo.is_none());
        assert!(got.vm.is_none() && got.on.is_none() && got.original.is_none());
        assert!(got.backup_dir.is_none() && got.forward.is_empty() && !got.force);
        assert!(!got.check && !got.yes && !got.reboot && !got.shred_key);
    }

    #[test]
    fn defaults_stay_off_the_command_line() {
        let args = parse(&["neo".to_string(), "/repo".to_string()]);
        let argv = args.forwarded_argv("");
        assert!(!argv.iter().any(|a| a == "--target"), "{argv:?}");
        assert!(!argv.iter().any(|a| a == "--backup-key"), "{argv:?}");
        assert!(!argv.iter().any(|a| a == "--data"), "{argv:?}");
        // An empty origin still arrives, as "no remote".
        assert_eq!(parse(&argv).origin.as_deref(), Some(""));
    }

    /// Names every flag so a new one needs a decision here too (the exhaustive
    /// pattern in forwarded_argv covers the code, this the clap declaration).
    #[test]
    fn flags_are_forwarded_or_client_only() {
        use clap::Args;
        const FORWARDED: &[&str] = &[
            "from_backup",
            "store_routes",
            "disk",
            "additional_disk",
            "disko",
            "data",
            "data_from",
            "backup_key",
            "keep_hardware",
            "target",
            "config",
            "no_install",
            "vm_copy",
            "disko_script",
            "system",
        ];
        const REPLACED: &[&str] = &["repo", "key", "origin"];
        const BY_STAGE: &[&str] = &["check", "yes", "reboot", "shred_key"];
        const CLIENT_ONLY: &[&str] = &[
            "host",
            "neo",
            "build_on",
            "from_store",
            "client",
            "store_via",
            "vm",
            "on",
            "original",
            "force",
            "memory",
            "cores",
            "disk_size",
            "ssh_port",
            "forward",
            "backup_dir",
            "keep_on_failure",
        ];
        let cmd = RestoreArgs::augment_args(clap::Command::new("neo"));
        for arg in cmd.get_arguments() {
            let id = arg.get_id().as_str();
            assert!(
                [FORWARDED, REPLACED, BY_STAGE, CLIENT_ONLY]
                    .iter()
                    .any(|l| l.contains(&id)),
                "--{id}: forward it in forwarded_argv or list it as client-only"
            );
        }
    }

    #[test]
    fn the_shell_on_the_target_keeps_arguments_whole() {
        let argv = all_set().forwarded_argv("it's");
        let line = shell_words(&argv);
        let out = Command::new("sh")
            .args(["-c", &format!("printf '%s\\n' {line}")])
            .output()
            .unwrap();
        let got: Vec<&str> = std::str::from_utf8(&out.stdout).unwrap().lines().collect();
        assert_eq!(got, argv);
    }

    #[test]
    fn ssh_options_carry_port_and_key() {
        let t = Target::new("root@box:2222", PathBuf::from("/k"));
        let o = t.login.opts().join(" ");
        assert!(o.contains("-p 2222") && o.ends_with("-i /k"), "{o}");
        assert!(o.contains("UserKnownHostsFile=/dev/null"));
        let o = Login {
            ephemeral: false,
            ..Target::new("root@box", PathBuf::from("/k")).login
        }
        .opts()
        .join(" ");
        assert!(!o.contains("-p ") && o.contains("accept-new"), "{o}");
        assert_eq!(t.login.user_host, "root@box");
    }

    #[test]
    fn pinned_neo_from_lock() {
        let dir = env::temp_dir().join(format!("neo-pin-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("flake.lock"),
            r#"{"nodes":{"neo":{"locked":{"type":"github","owner":"madebydamo","repo":"neo","rev":"abc123"}}}}"#,
        )
        .unwrap();
        assert_eq!(pinned_neo(&dir), "github:madebydamo/neo/abc123");
        fs::write(
            dir.join("flake.lock"),
            r#"{"nodes":{"neo":{"locked":{"type":"git","url":"file:///x"}}}}"#,
        )
        .unwrap();
        assert_eq!(pinned_neo(&dir), "github:madebydamo/neo");
        let _ = fs::remove_dir_all(&dir);
    }
}
