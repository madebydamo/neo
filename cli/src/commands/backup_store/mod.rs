//! `neo backup-store`: the store's rescue portal on the store's machine
//! (nix/services/backup-store, docs/design/backup-store-rescue.md).
//!
//! - `report`: what the store holds per client → [`REPORT_FILE`] (root, timer),
//!   and the restore keys of encrypted clients → [`RECIPIENT_KEYS_DIR`].
//! - `list`: what the store holds and how to reach it over SSH, for
//!   `neo restore --from-store` (any user; docs/design/backup-store-ssh.md).
//! - `rescue`: restore a client onto a new machine from here (root, started by
//!   the web UI through systemd-run).
//!
//! Both read [`STORE_FILE`], which Nix writes from the store's settings.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub mod list;
pub mod recipients;
pub mod report;
pub mod rescue;

/// The store's settings as Nix renders them (backup-store/default.nix).
pub const STORE_FILE: &str = "/etc/neo/backup-store/store.json";
/// Written by `neo backup-store report`, read by the portal.
pub const REPORT_FILE: &str = "/var/lib/neo-backup-store/report.json";
/// Second AuthorizedKeysFile folder of the store's sshd: a rescue's short-lived key.
pub const RESCUE_KEYS_DIR: &str = "/run/neo-backup-store/rescue";
/// Third AuthorizedKeysFile folder: the admin keys an encrypted client's
/// backup is encrypted to, read-only ([`recipients`]).
pub const RECIPIENT_KEYS_DIR: &str = "/run/neo-backup-store/recipients";

/// A client with a backup newer than this is "current" (green).
pub const CURRENT_SECS: i64 = 36 * 3600;
/// Older than this, or never: red.
pub const STALE_SECS: i64 = 7 * 24 * 3600;
/// A connection this recent means the old server may still run.
pub const RECENT_CONNECTION_SECS: i64 = 3600;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreClient {
    pub format: String,
    #[serde(default)]
    pub public_keys: Vec<String>,
    /// Second argument of the gate: the client's dataset, or "-".
    pub gate_prefix: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreConfig {
    /// https://<subdomain>.<domain>
    pub url: String,
    pub path: String,
    /// dataset | folder
    pub storage: String,
    #[serde(default)]
    pub dataset: String,
    /// ingress includes `web`: a new machine on the internet reaches the store.
    pub internet: bool,
    /// The portal asks for a login (tinyauth).
    pub login: bool,
    /// The forced command of the store's accounts (takes --read-only first).
    pub gate: String,
    /// Port of the store's sshd on loopback (the way in over SSH).
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    /// Public half of the sshd's host key.
    #[serde(default)]
    pub host_key_file: String,
    #[serde(default)]
    pub clients: BTreeMap<String, StoreClient>,
}

fn default_ssh_port() -> u16 {
    18023
}

impl StoreConfig {
    pub fn load() -> Result<Self> {
        Self::from_file(Path::new(STORE_FILE))
    }

    fn from_file(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read {} (is the backup store on?)", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
    }

    pub fn home(&self, client: &str) -> PathBuf {
        Path::new(&self.path).join(client)
    }

    /// An authorized_keys line that may only read the client's backups.
    pub fn read_only_key_line(&self, format: &str, gate_prefix: &str, key: &str) -> String {
        format!(
            "restrict,command=\"{} --read-only {format} {gate_prefix}\" {key}\n",
            self.gate
        )
    }

    /// The client's dataset (dataset storage).
    pub fn client_dataset(&self, client: &str) -> Option<String> {
        (self.storage == "dataset").then(|| format!("{}/{client}", self.dataset))
    }

    /// `https://<client>@<host>/<folder>`: the --from-backup of a client's backup
    /// folder ("" or "." = the home folder).
    pub fn backup_url(&self, client: &str, folder: &str) -> String {
        let authority = self
            .url
            .trim_start_matches("https://")
            .trim_end_matches('/');
        let folder = match folder.trim_matches('/') {
            "." => "",
            f => f,
        };
        format!("https://{client}@{authority}/{folder}")
    }
}

/// One allowed key, for people to compare with theirs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct KeyInfo {
    /// The key's comment, or its type when it has none.
    pub label: String,
    /// `SHA256:…` as `ssh-keygen -l` prints it.
    pub fingerprint: String,
    /// What the key may do (encrypted clients; "" when unknown):
    /// `server` the client's own key, `unlock` an admin key that opens the
    /// backup and may read it, `access` may connect but cannot open it.
    #[serde(default)]
    pub role: String,
}

/// One stored backup (a snapshot, or a plain-files folder).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    /// Unix time of this backup.
    pub time: i64,
    /// Short identifier (restic short ID, ZFS snapshot name, or folder label).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Backup folder (files/encrypted) or relative dataset (zfs).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// Full logical/referenced size of this backup in bytes, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Unique / added bytes held by this backup, when known
    /// (restic data_added_packed, ZFS snapshot `used`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_bytes: Option<u64>,
    /// Time comes from file mtime rather than snapshot metadata or neo-backup.last.
    #[serde(default)]
    pub estimated: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientReport {
    pub name: String,
    /// files | encrypted | zfs | "" (a removed client whose format is unknown)
    pub format: String,
    /// Still in the settings (false: its data stayed after removal).
    pub configured: bool,
    pub keys: Vec<KeyInfo>,
    /// Unix time of the newest backup.
    pub last_backup: Option<i64>,
    /// Unix time of the oldest known backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_backup: Option<i64>,
    /// last_backup comes from file times, not from neo-backup.last or a snapshot.
    pub estimated: bool,
    pub versions: Option<u64>,
    pub size_bytes: Option<u64>,
    /// Last SSH login of the client's account (journal of backup-store-sshd).
    pub last_connection: Option<i64>,
    /// Backup folders in the home ("." = the home itself), files/encrypted.
    pub folders: Vec<String>,
    /// The config repo's `origin`, when the store can read it (files).
    pub git_remote: Option<String>,
    /// Hostname from neo-backup.last.
    pub host: Option<String>,
    /// Individual backups stored for this client, newest first.
    #[serde(default)]
    pub backups: Vec<BackupEntry>,
}

impl ClientReport {
    /// The report knows which keys open the backup (encrypted clients).
    pub fn roles_known(&self) -> bool {
        self.keys.iter().any(|k| !k.role.is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreSummary {
    pub url: String,
    pub internet: bool,
    pub login: bool,
    /// Total bytes stored across all clients in this store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_size_bytes: Option<u64>,
    /// Storage backend: "dataset" or "folder".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub storage: String,
    /// Total capacity of the store's dataset/filesystem, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_total_bytes: Option<u64>,
    /// Bytes used on the store's dataset/filesystem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_used_bytes: Option<u64>,
    /// Bytes available on the store's dataset/filesystem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_available_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Unix time the report was written.
    pub generated: i64,
    pub store: StoreSummary,
    pub clients: Vec<ClientReport>,
}

impl Report {
    pub fn load() -> Result<Self> {
        crate::utils::fsutil::read_json(Path::new(REPORT_FILE))
    }

    pub fn client(&self, name: &str) -> Option<&ClientReport> {
        self.clients.iter().find(|c| c.name == name)
    }

    /// Total bytes stored across all clients: from `store.total_size_bytes`, or
    /// summed from the clients for reports written before that field existed.
    pub fn total_size_bytes(&self) -> Option<u64> {
        self.store
            .total_size_bytes
            .or_else(|| sum_sizes(&self.clients))
    }
}

/// None when no client's size is known (but 0 for no clients).
fn sum_sizes(clients: &[ClientReport]) -> Option<u64> {
    (clients.is_empty() || clients.iter().any(|c| c.size_bytes.is_some()))
        .then(|| clients.iter().filter_map(|c| c.size_bytes).sum())
}

/// A client account's keys file below an AuthorizedKeysFile folder.
pub fn keys_file_name(client: &str) -> String {
    format!("backup-{client}")
}

/// Client names: what the store's settings allow (also keeps paths sane).
pub fn client_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 24
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// "5 minutes ago", "3 hours ago", "2 days ago".
pub fn ago(secs: i64) -> String {
    let secs = secs.max(0);
    let (n, unit) = if secs < 120 {
        return "just now".into();
    } else if secs < 7200 {
        (secs / 60, "minute")
    } else if secs < 2 * 86400 {
        (secs / 3600, "hour")
    } else {
        (secs / 86400, "day")
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// Bytes as people read them (powers of 1000).
pub fn size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "kB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 || v >= 100.0 {
        format!("{:.0} {}", v, UNITS[u])
    } else {
        format!("{:.1} {}", v, UNITS[u])
    }
}

pub fn run(action: BackupStoreAction) -> Result<()> {
    match action {
        BackupStoreAction::Report { out } => report::run(&out),
        BackupStoreAction::Rescue(args) => rescue::run(&args),
        BackupStoreAction::List { json } => list::run(json),
    }
}

#[derive(clap::Subcommand, Debug)]
pub enum BackupStoreAction {
    /// Collect what the store holds per client into the portal's report (root).
    Report {
        #[arg(long, default_value = REPORT_FILE)]
        out: PathBuf,
    },
    /// Restore a client onto a new machine from this store (root; the web
    /// portal starts it).
    Rescue(rescue::RescueArgs),
    /// What this store holds, who can restore it and how to reach the store
    /// over this server's SSH (any user; `neo restore --from-store` reads --json).
    List {
        #[arg(long)]
        json: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_names() {
        assert!(client_name_ok("brugg"));
        assert!(client_name_ok("dev-2"));
        for bad in ["", "-x", "Brugg", "a/b", "..", "a b", &"x".repeat(25)] {
            assert!(!client_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn backup_urls() {
        let s: StoreConfig = serde_json::from_str(
            r#"{"url":"https://backup.example.com","path":"/var/backup-store","storage":"folder","internet":true,"login":true,"gate":"/g"}"#,
        )
        .unwrap();
        assert_eq!(
            s.backup_url("brugg", "backups"),
            "https://brugg@backup.example.com/backups"
        );
        assert_eq!(
            s.backup_url("brugg", "."),
            "https://brugg@backup.example.com/"
        );
        assert_eq!(s.client_dataset("brugg"), None);
    }
}
