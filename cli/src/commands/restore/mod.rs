//! `neo restore <repo>`: rebuild a machine from its config repository and its
//! backup (docs/design/backup-restore.md §4, docs/RESTORE.md).
//!
//! Without Disko in the config, the target must be partitioned and mounted by hand; restore installs into it.

use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

use crate::utils::fsutil::write_private;
use crate::utils::secrets_store::{decrypt_with_key, IDENTITY_FILE};
use crate::utils::secrets_yaml::{self, Backend, Node};
use crate::utils::settings::{self, item_at, recorded_host_key};
use crate::utils::ssh::key_body;

mod alive;
pub(crate) mod disks;
pub(crate) mod local;
pub(crate) mod remote;
mod remote_store;
pub(crate) mod store;
pub(crate) mod vm;
pub(crate) mod vm_host;
mod vm_profile;

pub(crate) const DEFAULT_TARGET: &str = "/mnt";

/// What the data of the restored machine comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum DataSource {
    #[default]
    Backup,
    None,
}

/// `--host` with `--from-store`: how the new machine reaches the store
/// (docs/design/backup-store-ssh.md §4.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum StoreVia {
    /// Direct, and the relay when direct fails.
    #[default]
    Auto,
    /// The new machine logs in to the store server itself, with your agent.
    Direct,
    /// Through this computer; keep it connected until the data is copied.
    Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum BuildOn {
    #[value(help = "The machine being restored builds its system itself.")]
    Target,
    #[value(help = "This computer builds the system and copies it to the machine.")]
    Client,
}

#[derive(clap::Args, Debug, Clone)]
pub struct RestoreArgs {
    /// Config repository (git URL or local checkout; HEAD is restored).
    /// Leave it out with --from-backup, --from-store or --backup-dir to use the copy in the backup.
    #[arg(required_unless_present_any = ["from_backup", "from_store", "backup_dir"])]
    pub repo: Option<String>,
    /// Restore from this backup instead of the one in the settings:
    /// user@host:folder (relative to the home folder),
    /// ssh://user@host:port/folder, https://name@store/folder,
    /// ssh+store://name@<login>/folder, or a local folder (a mounted disk).
    /// An encrypted backup opens with --key.
    #[arg(long, value_name = "BACKUP")]
    pub from_backup: Option<String>,
    /// A backup store, reached over your normal SSH login to its server
    /// (user@host, ssh://user@host:port or an ssh_config alias): for when its
    /// web address is down. Lists what it holds and picks the server to
    /// restore; with a repo, its store destinations are read this way first.
    /// Repeat it for several stores.
    #[arg(long, value_name = "LOGIN")]
    pub from_store: Vec<String>,
    /// With --from-store: the server to restore (default: the one your keys open).
    #[arg(long, requires = "from_store")]
    pub client: Option<String>,
    /// With --host and --from-store: how the new machine reaches the store.
    #[arg(long, value_enum, default_value_t)]
    pub store_via: StoreVia,
    /// The ways to the stores, written by --host on the new machine.
    #[arg(long, hide = true)]
    pub store_routes: Option<PathBuf>,
    /// Restore that machine from here (root@IP[:PORT]). nixos-anywhere boots it
    /// into an installer first when it runs another system.
    #[arg(long)]
    pub host: Option<String>,
    /// Disk to install onto (sets disko.mainDisk), e.g. /dev/disk/by-id/….
    #[arg(long)]
    pub disk: Option<String>,
    /// Put the additional disk at this mount point onto another disk of the
    /// machine (MOUNT=/dev/disk/by-id/…), or leave it out (MOUNT=none). Repeat it per disk.
    #[arg(long, value_name = "MOUNT=DISK")]
    pub additional_disk: Vec<disks::DiskOverride>,
    /// Turn on Neo's disk layout with this format (sets disko.enabled and
    /// disko.filesystem): moves a machine partitioned by hand onto it.
    #[arg(long, value_parser = ["zfs", "ext4"])]
    pub disko: Option<String>,
    /// Admin ssh-ed25519 private key (default: ~/.ssh/id_ed25519).
    #[arg(long)]
    pub key: Option<PathBuf>,
    /// `backup`: data from the backup configured in the repo; `none`: empty.
    #[arg(long, value_enum, default_value_t)]
    pub data: DataSource,
    /// Read a plain-files backup from this folder (e.g. a mounted disk).
    #[arg(long)]
    pub data_from: Option<PathBuf>,
    /// Another key that may log in to the backup.
    #[arg(long)]
    pub backup_key: Option<PathBuf>,
    /// Keep the repo's hardware-configuration.nix instead of generating one.
    #[arg(long)]
    pub keep_hardware: bool,
    /// Only check and print the plan.
    #[arg(long)]
    pub check: bool,
    /// Do not ask before erasing the disk.
    #[arg(long)]
    pub yes: bool,
    /// Reboot into the restored system when done.
    #[arg(long)]
    pub reboot: bool,
    /// Root of the target system.
    #[arg(long, default_value = DEFAULT_TARGET)]
    pub target: PathBuf,
    /// nixosConfigurations entry to install.
    #[arg(long, default_value = "neo")]
    pub config: String,
    /// Only clone the repo and restore the host key.
    #[arg(long)]
    pub no_install: bool,
    /// Neo flake ref to run on the target (remote mode).
    #[arg(long)]
    pub neo: Option<String>,
    #[arg(
        long,
        value_enum,
        value_name = "WHERE",
        requires = "host",
        help = "With --host: where the system is built (default: target). client builds it on this computer and copies it, for a machine with little memory; --vm always does that"
    )]
    pub build_on: Option<BuildOn>,
    #[arg(long, hide = true, value_name = "PATH")]
    pub disko_script: Option<PathBuf>,
    #[arg(long, hide = true, value_name = "PATH")]
    pub system: Option<PathBuf>,
    /// Remote of the restored repo ("" for none; default: the repo URL).
    #[arg(long, hide = true)]
    pub origin: Option<String>,
    /// Delete --key and --backup-key when done.
    #[arg(long, hide = true)]
    pub shred_key: bool,
    /// Restore into a new VM on --on instead of a machine (default name: the
    /// config's server name).
    #[arg(long, value_name = "NAME", num_args = 0..=1, default_missing_value = "", requires = "on", conflicts_with_all = ["host", "keep_hardware", "disk", "additional_disk", "no_install", "data_from"])]
    pub vm: Option<String>,
    /// With --vm: the machine that runs the VM (user@host[:port], an
    /// ssh_config alias, or local for this computer).
    #[arg(long, value_name = "HOST", requires = "vm")]
    pub on: Option<String>,
    /// With --vm: where the original machine answers over SSH. The restore
    /// refuses while it answers with its own host key.
    #[arg(long, value_name = "LOGIN", requires = "vm")]
    pub original: Option<String>,
    /// With --vm: restore even when the original still answers, or when it
    /// cannot be checked.
    #[arg(long, requires = "vm")]
    pub force: bool,
    /// With --vm: memory of the VM (e.g. 8G).
    #[arg(long, value_name = "SIZE", default_value = "8G", value_parser = vm::parse_size, requires = "vm")]
    pub memory: u64,
    /// With --vm: virtual CPUs of the VM.
    #[arg(long, value_name = "N", default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..), requires = "vm")]
    pub cores: u32,
    /// With --vm: size of the VM's disk (default: twice the backup, at least 128G).
    #[arg(long, value_name = "SIZE", value_parser = vm::parse_size, requires = "vm")]
    pub disk_size: Option<u64>,
    /// With --vm: port on the VM host's 127.0.0.1 for the VM's SSH
    /// (default: the first free one from 22220).
    #[arg(long, value_name = "PORT", requires = "vm")]
    pub ssh_port: Option<u16>,
    /// With --vm: another port on the VM host's 127.0.0.1 forwarded into the
    /// VM (HOST:GUEST, e.g. 8443:443). Repeat it per port.
    #[arg(long, value_name = "HOST:GUEST", requires = "vm")]
    pub forward: Vec<vm_host::PortForward>,
    /// With --vm: a backup folder on the VM host, shared read-only into the
    /// VM for the restore (files or encrypted backups).
    #[arg(long, value_name = "PATH", requires = "vm", conflicts_with_all = ["from_backup", "from_store"])]
    pub backup_dir: Option<String>,
    /// With --vm: keep the VM's disk and key after a failed restore (neo vm rm removes them).
    #[arg(long, requires = "vm")]
    pub keep_on_failure: bool,
    /// The restored repo is a VM copy of this name: pushes are refused.
    #[arg(long, hide = true, value_name = "NAME")]
    pub vm_copy: Option<String>,
}

pub fn restore(args: &RestoreArgs, dry_run: bool) -> Result<()> {
    if args.vm.is_some() {
        if dry_run {
            println!(
                "DRY-RUN: would restore {} into a VM on {}",
                args.repo.as_deref().unwrap_or("-"),
                args.on.as_deref().unwrap_or("-")
            );
            return Ok(());
        }
        return vm::run(args);
    }
    if dry_run {
        println!(
            "DRY-RUN: would restore {} {}",
            args.repo
                .as_deref()
                .or(args.from_backup.as_deref())
                .unwrap_or("-"),
            args.host
                .as_deref()
                .map(|h| format!("on {h}"))
                .unwrap_or_else(|| "on this machine".into())
        );
        return Ok(());
    }
    match &args.host {
        Some(host) => remote::run(args, host),
        None => local::run(args),
    }
}

/// Inside `target` (absolute path joined below it).
pub(crate) fn under(target: &Path, abs: &str) -> PathBuf {
    target.join(abs.trim_start_matches('/'))
}

pub(crate) fn int_setting(doc: &DocumentMut, key: &str, default: i64) -> i64 {
    item_at(doc, &["core", key])
        .and_then(|v| v.as_integer())
        .unwrap_or(default)
}

/// `access-tokens = host=token …` from whichever place holds core.git.tokens.
pub(crate) fn access_tokens(
    repo: &Path,
    doc: &DocumentMut,
    key: Option<&Path>,
) -> Result<Option<String>> {
    let mut tokens: Vec<(String, String)> = Vec::new();
    if let Some(t) = item_at(doc, &["core", "git", "tokens"]).and_then(|t| t.as_table_like()) {
        for (k, v) in t.iter() {
            if let Some(s) = v.as_str() {
                tokens.push((k.to_string(), s.to_string()));
            }
        }
    }
    let tree = match secrets_yaml::backend_for(&repo.join(settings::FILE)) {
        Backend::Sops(p) => Some(decrypt_with_key(&p, key)?),
        Backend::Plain(p) => Some(secrets_yaml::read_plain(&p)?),
        Backend::Inline => None,
    };
    if let Some(Node::Map(m)) = tree
        .as_ref()
        .and_then(|t| secrets_yaml::lookup(t, &["core", "git", "tokens"]))
    {
        for (k, n) in m {
            if let Node::Leaf(v) = n {
                tokens.retain(|(h, _)| h != k);
                tokens.push((k.clone(), v.clone()));
            }
        }
    }
    if tokens.is_empty() {
        return Ok(None);
    }
    let line: Vec<String> = tokens.iter().map(|(h, t)| format!("{h}={t}")).collect();
    Ok(Some(format!("access-tokens = {}", line.join(" "))))
}

/// Write the escrowed host key into <target>/etc/ssh.
pub(crate) fn restore_identity(
    repo: &Path,
    target: &Path,
    doc: &DocumentMut,
    key: Option<&Path>,
) -> Result<bool> {
    let escrow = repo.join(IDENTITY_FILE);
    if !escrow.exists() {
        if repo.join(secrets_yaml::SOPS_FILE).exists() {
            bail!(
                "{} is encrypted but {IDENTITY_FILE} is missing: a new host key could not decrypt it. \
                 Decrypt and re-encrypt from a checkout first (`neo secrets disable` / `enable`).",
                secrets_yaml::SOPS_FILE
            );
        }
        return Ok(false);
    }
    let tree = decrypt_with_key(&escrow, key)?;
    let (Some(Node::Leaf(private)), Some(Node::Leaf(public))) = (
        secrets_yaml::lookup(&tree, &["ssh_host_ed25519_key"]),
        secrets_yaml::lookup(&tree, &["ssh_host_ed25519_key_pub"]),
    ) else {
        bail!("{IDENTITY_FILE} does not hold ssh_host_ed25519_key(_pub)");
    };
    let recorded = recorded_host_key(doc);
    if let Some(r) = recorded {
        if key_body(r) != key_body(public) {
            bail!("escrowed host key does not match core.secrets.hostKey; refusing to restore a foreign identity");
        }
    }
    let ssh = under(target, "/etc/ssh");
    fs::create_dir_all(&ssh).with_context(|| format!("create {}", ssh.display()))?;
    let priv_path = ssh.join("ssh_host_ed25519_key");
    let pub_path = ssh.join("ssh_host_ed25519_key.pub");
    write_private(&priv_path, private.as_bytes())?;
    fs::write(&pub_path, format!("{}\n", public.trim()))?;
    fs::set_permissions(&pub_path, fs::Permissions::from_mode(0o644))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_from_settings_and_plain_file() {
        let dir = std::env::temp_dir().join(format!("neo-restore-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(secrets_yaml::PLAIN_FILE),
            "core:\n  git:\n    tokens:\n      github.com: \"pat\"\n",
        )
        .unwrap();
        let doc: DocumentMut =
            "[core.git.tokens]\n\"gitlab.com\" = \"gl\"\n\"github.com\" = \"old\"\n"
                .parse()
                .unwrap();
        let line = access_tokens(&dir, &doc, None).unwrap().unwrap();
        assert!(line.contains("gitlab.com=gl"));
        assert!(line.contains("github.com=pat") && !line.contains("old"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn under_joins_absolute_paths() {
        assert_eq!(
            under(Path::new("/mnt"), "/etc/ssh"),
            PathBuf::from("/mnt/etc/ssh")
        );
    }
}
