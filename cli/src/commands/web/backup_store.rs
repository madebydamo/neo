//! Rescue portal of the backup store (docs/design/backup-store-rescue.md §3–4).
//! On the store's own address (SWAG sets `X-Neo-Site`) [`PortalSite`] serves only the
//! portal; elsewhere it is at `/backup-store/portal`.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Command;

use rocket::fairing::{Fairing, Info, Kind};
use rocket::form::{Form, FromForm};
use rocket::http::uri::Origin;
use rocket::http::Status;
use rocket::request::{FromRequest, Outcome};
use rocket::response::content::RawHtml;
use rocket::{get, post, routes, Data, Request};
use rocket_dyn_templates::Template;
use serde_json::{json, Value};

use super::locks::probe;
use super::ops::monitor::monitor_fragment;
use super::trigger::neo_oneshot_command;
use super::util::{alert_html, AlertKind};
use crate::commands::backup_store::{
    ago, client_name_ok, format_date_utc, format_utc, now, rescue, size, ClientReport, KeyInfo,
    Report, StoreConfig, CURRENT_SECS, RECENT_CONNECTION_SECS, STALE_SECS,
};
use crate::utils::bins;
use crate::utils::command::{env_or, get_timestamp, output_checked, shell_quote};
use crate::utils::locks::OpInfo;
use crate::utils::ops::{OperationKind, OperationLog};

pub const SITE_HEADER: &str = "X-Neo-Site";
const SITE: &str = "backup-store";
const BASE: &str = "/backup-store/portal";
/// The admin key's way to the rescue job (neo-web's RuntimeDirectory, 0700).
const HANDOFF_DIR: &str = "/run/neo-web";
const NEO_FLAKE: &str = "github:madebydamo/neo";
const REPO_PLACEHOLDER: &str = "<your config repo>";

pub fn routes() -> Vec<rocket::Route> {
    routes![portal, portal_client, portal_rescue, portal_not_found]
}

pub struct PortalSite;

#[rocket::async_trait]
impl Fairing for PortalSite {
    fn info(&self) -> Info {
        Info {
            name: "backup-store portal site",
            kind: Kind::Request,
        }
    }

    async fn on_request(&self, req: &mut Request<'_>, _: &mut Data<'_>) {
        if req.headers().get_one(SITE_HEADER) != Some(SITE) {
            return;
        }
        if let Some(to) = site_path(req.uri().path().as_str()) {
            if let Ok(uri) = Origin::parse_owned(to) {
                req.set_uri(uri);
            }
        }
    }
}

/// Where a path on the store's address goes: None keeps it (query included).
fn site_path(path: &str) -> Option<String> {
    const ALLOWED: &[&str] = &["/static/", "/ws/op/rescue_", "/op/monitor/rescue_"];
    if path == "/" || path.is_empty() {
        return Some(BASE.to_string());
    }
    if path == BASE
        || path.starts_with(&format!("{BASE}/"))
        || ALLOWED.iter().any(|p| path.starts_with(p))
    {
        return None;
    }
    Some(format!("{BASE}/not-found"))
}

pub struct OnStoreSite(bool);

#[rocket::async_trait]
impl<'r> FromRequest<'r> for OnStoreSite {
    type Error = ();
    async fn from_request(req: &'r Request<'_>) -> Outcome<Self, ()> {
        Outcome::Success(OnStoreSite(
            req.headers().get_one(SITE_HEADER) == Some(SITE),
        ))
    }
}

#[get("/backup-store/portal/not-found")]
fn portal_not_found() -> Status {
    Status::NotFound
}

/// On the store's address without a login: only the general help (no client names,
/// keys or sizes), and no rescue.
fn private_ok(site: &OnStoreSite, report: &Report) -> bool {
    !site.0 || report.store.login
}

fn load() -> Result<Report, String> {
    match Report::load() {
        Ok(r) => Ok(r),
        Err(_) if StoreConfig::load().is_err() => {
            Err("The backup store is not on on this server.".into())
        }
        Err(_) => Err("The first report of the stored backups is not ready yet. It is made every 15 minutes; reload in a minute.".into()),
    }
}

#[get("/backup-store/portal")]
fn portal(site: OnStoreSite) -> Template {
    let report = match load() {
        Ok(r) => r,
        Err(msg) => return Template::render("backup_store/portal", json!({ "error": msg })),
    };
    let private = private_ok(&site, &report);
    let t = now();
    let store_total = report.total_size_bytes();
    let clients: Vec<Value> = if private {
        report
            .clients
            .iter()
            .map(|c| client_card(c, t, store_total))
            .collect()
    } else {
        Vec::new()
    };
    Template::render(
        "backup_store/portal",
        json!({
            "store": store_view(&report, t, private),
            "private": private,
            "clients": clients,
            "has_clients": !clients.is_empty(),
            "report_age": ago(t - report.generated),
            "web_port": web_port(),
        }),
    )
}

#[get("/backup-store/portal/client/<name>")]
fn portal_client(name: &str, site: OnStoreSite) -> Option<Template> {
    let report = load().ok()?;
    if !private_ok(&site, &report) {
        return None;
    }
    let c = report.client(name)?;
    let t = now();
    let store_total = report.total_size_bytes();
    let can_rescue = c.configured && private_ok(&site, &report);
    let folder = c.folders.first().cloned().unwrap_or_else(|| ".".into());
    let store = StoreConfig::load().ok();
    let url = store
        .as_ref()
        .map(|s| s.backup_url(&c.name, &folder))
        .unwrap_or_default();
    let names = server_names();
    let tunnel_down = tunnel_down();
    let rescue_off_reason = if !c.configured {
        "This server is no longer in the store's settings."
    } else if !private_ok(&site, &report) {
        "Turn on the login of this page (Backup store → Require login) to restore from here."
    } else {
        ""
    };
    let wizard = wizard_data(
        c,
        store.as_ref(),
        &report,
        &names,
        tunnel_down,
        can_rescue,
        rescue_off_reason,
    );
    let recent = c
        .last_connection
        .filter(|l| t - l < RECENT_CONNECTION_SECS)
        .map(|l| ago(t - l));
    Some(Template::render(
        "backup_store/client",
        json!({
            "title": format!("Restore {}", c.name),
            "store": store_view(&report, t, true),
            "client": client_card(c, t, store_total),
            "zfs": c.format == "zfs",
            "encrypted": c.format == "encrypted",
            "backup_url": url,
            "folders": c.folders,
            "many_folders": c.folders.len() > 1,
            "git_remote": c.git_remote,
            "recent_connection": recent,
            "can_rescue": can_rescue,
            "rescue_off_reason": rescue_off_reason,
            "cmd_computer": command_computer(c, &url),
            "cmd_nixos": command_nixos(c, &url),
            "cmd_ssh": command_ssh(c),
            "server_names": names,
            "login_suggestions": names.iter().map(|n| format!("homeserver@{n}")).collect::<Vec<_>>(),
            "web_port": web_port(),
            "tunnel_down": tunnel_down,
            "wizard_json": wizard,
        }),
    ))
}

/// Data of static/backup_store_wizard.js, as JSON safe inside a `<script>` element.
fn wizard_data(
    c: &ClientReport,
    store: Option<&StoreConfig>,
    report: &Report,
    names: &[String],
    tunnel_down: bool,
    can_rescue: bool,
    rescue_off_reason: &str,
) -> String {
    let folders: Vec<String> = if c.folders.is_empty() {
        vec![".".into()]
    } else {
        c.folders.clone()
    };
    let urls: serde_json::Map<String, Value> = folders
        .iter()
        .map(|f| {
            let url = store.map(|s| s.backup_url(&c.name, f)).unwrap_or_default();
            (f.clone(), Value::String(url))
        })
        .collect();
    let data = json!({
        "client": c.name,
        "format": c.format,
        "url": urls.get(&folders[0]).cloned().unwrap_or(Value::Null),
        "urls": urls,
        "storeUrl": report.store.url,
        "folders": if c.format == "zfs" { Vec::new() } else { folders },
        "gitRemote": c.git_remote,
        "keys": c.keys,
        "tunnelDown": tunnel_down,
        "internet": report.store.internet,
        "canRescue": can_rescue,
        "rescueOffReason": rescue_off_reason,
        "loginExample": names.first().map(|n| format!("homeserver@{n}")),
    });
    data.to_string().replace("</", "<\\/")
}

/// docs/design/backup-store-ssh.md §3.
fn command_ssh(c: &ClientReport) -> String {
    let repo = zfs_repo(c).map(|r| format!(" {r}")).unwrap_or_default();
    format!(
        "nix run {NEO_FLAKE} -- restore{repo} \\\n  --from-store <your login to this server> --client {} \\\n  --host root@<new IP>",
        c.name
    )
}

/// Hostname, addresses and Tailscale name.
fn server_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .into_iter()
        .collect();
    let run = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    };
    if let Some(out) = run("ip", &["-o", "addr", "show", "scope", "global"]) {
        names.extend(addresses(&out));
    }
    if let Some(out) = run("tailscale", &["status", "--json", "--peers=false"]) {
        if let Some(n) = serde_json::from_str::<Value>(&out)
            .ok()
            .and_then(|v| {
                v["Self"]["DNSName"]
                    .as_str()
                    .map(|s| s.trim_end_matches('.').to_string())
            })
            .filter(|n| !n.is_empty())
        {
            names.push(n);
        }
    }
    names.dedup();
    names
}

/// Addresses from `ip -o addr show scope global`, without Docker's bridges.
fn addresses(ip_out: &str) -> Vec<String> {
    ip_out
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let dev = *w.get(1)?;
            if dev.starts_with("docker") || dev.starts_with("br-") || dev.starts_with("veth") {
                return None;
            }
            let i = w.iter().position(|x| *x == "inet" || *x == "inet6")?;
            Some(w.get(i + 1)?.split('/').next()?.to_string())
        })
        .collect()
}

fn web_port() -> String {
    env_or("ROCKET_PORT", "8091")
}

/// The store's WebSocket tunnel is not running.
fn tunnel_down() -> bool {
    std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", "backup-store-tunnel"])
        .status()
        .is_ok_and(|s| !s.success())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientState {
    Ok,
    Late,
    Stale,
    None,
}

impl ClientState {
    fn as_str(self) -> &'static str {
        match self {
            ClientState::Ok => "ok",
            ClientState::Late => "late",
            ClientState::Stale => "stale",
            ClientState::None => "none",
        }
    }
}

fn client_state(c: &ClientReport, t: i64) -> (ClientState, String) {
    match c.last_backup {
        None if c.versions == Some(0) || c.folders.is_empty() => {
            (ClientState::None, "No backup yet".to_string())
        }
        None => (ClientState::None, "Last backup unknown".to_string()),
        Some(b) => {
            let age = t - b;
            let state = if age <= CURRENT_SECS {
                ClientState::Ok
            } else if age <= STALE_SECS {
                ClientState::Late
            } else {
                ClientState::Stale
            };
            (state, format!("Backed up {}", ago(age)))
        }
    }
}

fn store_view(report: &Report, t: i64, private: bool) -> Value {
    let host = report
        .store
        .url
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_string();
    if !private {
        return json!({
            "url": report.store.url,
            "host": host,
            "internet": report.store.internet,
            "login": report.store.login,
        });
    }
    let storage_label = match report.store.storage.as_str() {
        "dataset" => "ZFS dataset",
        "folder" => "Folder",
        _ => "",
    };
    let disk_percent = match (
        report.store.disk_used_bytes,
        report.store.disk_total_bytes.filter(|&tot| tot > 0),
    ) {
        (Some(used), Some(tot)) => {
            Some(((used as f64 / tot as f64) * 100.0).round().min(100.0) as u64)
        }
        _ => None,
    };
    let mut configured = 0usize;
    let mut removed = 0usize;
    let mut ok_count = 0usize;
    let mut late_count = 0usize;
    let mut bad_count = 0usize;
    let mut total_backups = 0u64;
    for c in &report.clients {
        let count = if !c.backups.is_empty() {
            c.backups.len() as u64
        } else {
            c.versions.unwrap_or(0)
        };
        total_backups += count;
        if c.configured {
            configured += 1;
            match client_state(c, t).0 {
                ClientState::Ok => ok_count += 1,
                ClientState::Late => late_count += 1,
                ClientState::Stale | ClientState::None => bad_count += 1,
            }
        } else {
            removed += 1;
        }
    }
    json!({
        "url": report.store.url,
        "host": host,
        "internet": report.store.internet,
        "login": report.store.login,
        "total_size": report.total_size_bytes().map(size),
        "storage_label": storage_label,
        "disk_total": report.store.disk_total_bytes.map(size),
        "disk_used": report.store.disk_used_bytes.map(size),
        "disk_available": report.store.disk_available_bytes.map(size),
        "disk_percent": disk_percent,
        "disk_high": disk_percent.is_some_and(|p| (85..95).contains(&p)),
        "disk_critical": disk_percent.is_some_and(|p| p >= 95),
        "server_count": configured,
        "removed_count": removed,
        "ok_count": ok_count,
        "late_count": late_count,
        "bad_count": bad_count,
        "total_backups": total_backups,
        "generated_utc": format_utc(report.generated),
    })
}

fn client_card(c: &ClientReport, t: i64, store_total: Option<u64>) -> Value {
    let (state, label) = client_state(c, t);
    let format = match c.format.as_str() {
        "files" => "Plain files",
        "encrypted" => "Encrypted",
        "zfs" => "ZFS snapshots",
        _ => "Unknown format",
    };
    let version_count = c
        .versions
        .or_else(|| (!c.backups.is_empty()).then_some(c.backups.len() as u64));
    let version_label =
        version_count.map(|n| format!("{n} backup{}", if n == 1 { "" } else { "s" }));
    let history_span = match (c.oldest_backup, c.last_backup) {
        (Some(oldest), Some(newest)) => {
            let a = format_date_utc(oldest);
            let b = format_date_utc(newest);
            (a != b).then(|| format!("{a} – {b}"))
        }
        _ => None,
    };
    let size_share = match (c.size_bytes, store_total.filter(|&tot| tot > 0)) {
        (Some(bytes), Some(tot)) if bytes > 0 => {
            let pct = (bytes as f64 / tot as f64) * 100.0;
            if pct < 1.0 {
                Some("<1%".to_string())
            } else {
                Some(format!("{:.0}%", pct))
            }
        }
        _ => None,
    };
    let show_host = c
        .host
        .as_deref()
        .filter(|h| !h.is_empty() && *h != c.name)
        .map(String::from);
    let show_folders = if c.folders.len() > 1 || c.folders.first().is_some_and(|f| f != ".") {
        Some(c.folders.join(", "))
    } else {
        None
    };
    let distinct_folders: std::collections::BTreeSet<&str> = c
        .backups
        .iter()
        .map(|b| b.folder.as_str())
        .filter(|f| !f.is_empty() && *f != ".")
        .collect();
    let show_backup_folder = distinct_folders.len() > 1;
    let has_backup_deltas = c.backups.iter().any(|b| b.delta_bytes.is_some());
    let missing_encrypted_sizes = c.format == "encrypted"
        && !c.backups.is_empty()
        && c.backups.iter().any(|b| b.size_bytes.is_none());
    let (size_heading, delta_heading) = match c.format.as_str() {
        "zfs" => ("Snapshot size", "Unique"),
        "encrypted" => ("Backup size", "Added"),
        _ => ("Size", "Delta"),
    };
    let backups: Vec<Value> = c
        .backups
        .iter()
        .map(|b| {
            json!({
                "time_utc": format_utc(b.time),
                "age": ago(t - b.time),
                "id": b.id,
                "folder": b.folder,
                "size": b.size_bytes.map(size),
                "delta": b.delta_bytes.map(size),
                "estimated": b.estimated,
            })
        })
        .collect();
    json!({
        "name": c.name,
        "configured": c.configured,
        "format": format,
        "state": state.as_str(),
        "state_ok": state == ClientState::Ok,
        "state_late": state == ClientState::Late,
        "state_bad": matches!(state, ClientState::Stale | ClientState::None),
        "state_label": label,
        "estimated": c.estimated && c.last_backup.is_some(),
        "last_backup_utc": c.last_backup.map(format_utc),
        "history_span": history_span,
        "versions": c.versions.filter(|v| *v > 1),
        "version_count": version_count,
        "version_label": version_label,
        "size": c.size_bytes.map(size),
        "size_share": size_share,
        "last_connection": c.last_connection.map(|l| ago(t - l)),
        "last_connection_utc": c.last_connection.map(format_utc),
        "keys": c.keys,
        "roles_known": c.keys.iter().any(|k| !k.role.is_empty()),
        "unlock_keys": keys_with(c, "unlock"),
        "server_keys": keys_with(c, "server"),
        "access_keys": keys_with(c, "access"),
        "host": c.host,
        "show_host": show_host,
        "show_folders": show_folders,
        "backups": backups,
        "has_backups": !c.backups.is_empty(),
        "backup_count": c.backups.len(),
        "show_backup_folder": show_backup_folder,
        "has_backup_deltas": has_backup_deltas,
        "missing_encrypted_sizes": missing_encrypted_sizes,
        "size_heading": size_heading,
        "delta_heading": delta_heading,
    })
}

fn keys_with<'a>(c: &'a ClientReport, role: &str) -> Vec<&'a KeyInfo> {
    c.keys.iter().filter(|k| k.role == role).collect()
}

/// The config repo a ZFS restore starts from, quoted for the shown command; the
/// placeholder stays unquoted: the reader replaces it.
fn zfs_repo(c: &ClientReport) -> Option<String> {
    (c.format == "zfs").then(|| match c.git_remote.as_deref() {
        Some(r) => shell_quote(r),
        None => REPO_PLACEHOLDER.to_string(),
    })
}

/// The config repo (ZFS) or the backup URL.
fn restore_source(c: &ClientReport, url: &str) -> String {
    match zfs_repo(c) {
        Some(repo) => format!(" {repo}"),
        None => format!(" \\\n  --from-backup {url}"),
    }
}

fn command_computer(c: &ClientReport, url: &str) -> String {
    let src = restore_source(c, url);
    format!(
        "nix run {NEO_FLAKE} -- restore{src} \\\n  --host root@<new IP> --key ~/.ssh/id_ed25519"
    )
}

fn command_nixos(c: &ClientReport, url: &str) -> String {
    let nix = "nix --extra-experimental-features 'nix-command flakes'";
    let src = restore_source(c, url);
    format!("{nix} run {NEO_FLAKE} -- restore{src} \\\n  --key /root/admin_key --shred-key")
}

#[derive(FromForm)]
struct RescueForm {
    host: String,
    disk: Option<String>,
    folder: Option<String>,
    key: String,
    passphrase: Option<String>,
    /// "check" or "restore".
    action: String,
    confirm: Option<String>,
}

#[post("/backup-store/portal/client/<name>/rescue", data = "<form>")]
fn portal_rescue(name: &str, site: OnStoreSite, form: Form<RescueForm>) -> RawHtml<String> {
    let form = form.into_inner();
    match start_rescue(name, &site, &form) {
        Ok(html) => RawHtml(html),
        Err(msg) => RawHtml(alert_html(AlertKind::Error, &msg)),
    }
}

fn start_rescue(name: &str, site: &OnStoreSite, form: &RescueForm) -> Result<String, String> {
    let report = load()?;
    if !private_ok(site, &report) {
        return Err("Restoring from here needs the login of this page.".into());
    }
    let store = StoreConfig::load().map_err(|e| format!("{e:#}"))?;
    if !client_name_ok(name) || !store.clients.contains_key(name) {
        return Err(format!("{name} is not a client of this store."));
    }
    let check = match form.action.as_str() {
        "check" => true,
        "restore" => false,
        _ => return Err("Unknown action.".into()),
    };
    if !check && form.confirm.as_deref().map(str::trim) != Some(name) {
        return Err(format!(
            "Type {name} to confirm: the new machine's disk is erased."
        ));
    }
    let host = form.host.trim();
    if !host_ok(host) {
        return Err("Give the new machine as root@IP or root@IP:port.".into());
    }
    let disk = opt(&form.disk);
    if disk.is_some_and(|d| !d.starts_with("/dev/") || !plain(d)) {
        return Err("The disk is a path like /dev/disk/by-id/… or /dev/vda.".into());
    }
    let folder = opt(&form.folder);
    if folder.is_some_and(|f| !plain(f) || f.split('/').any(|p| p == "..") || f.starts_with('-')) {
        return Err("Unknown backup folder.".into());
    }
    let key = normalize_key(&form.key).ok_or(
        "Paste the private key: the text from -----BEGIN OPENSSH PRIVATE KEY----- to the END line.",
    )?;
    let passphrase = opt(&form.passphrase);

    probe(
        &rescue::lock_spec(name),
        OpInfo::new("rescue", format!("Rescue of {name}")),
    )
    .map_err(|b| b.0)?;

    let ts = get_timestamp();
    let op = OperationLog::new(OperationKind::Rescue, &ts);
    let suffix = op.suffix().to_string();
    let key_file = handoff_file(&suffix, "key", key.as_bytes())?;
    let pass_file = match passphrase {
        Some(p) => Some(
            handoff_file(&suffix, "pass", p.as_bytes()).inspect_err(|_| {
                shred(&key_file);
            })?,
        ),
        None => None,
    };
    op.init_for_web_trigger(&ts);

    let mut args: Vec<String> = vec![
        "backup-store".into(),
        "rescue".into(),
        name.into(),
        "--host".into(),
        host.into(),
        "--key-file".into(),
        key_file.display().to_string(),
        "--op".into(),
        suffix.clone(),
    ];
    if let Some(p) = &pass_file {
        args.extend(["--passphrase-file".into(), p.display().to_string()]);
    }
    if let Some(d) = disk {
        args.extend(["--disk".into(), d.into()]);
    }
    if let Some(f) = folder {
        args.extend(["--folder".into(), f.into()]);
    }
    if check {
        args.push("--check".into());
    }
    if let Err(e) = output_checked(&mut rescue_command(name, &suffix, &args), "systemd-run") {
        shred(&key_file);
        if let Some(p) = &pass_file {
            shred(p);
        }
        op.fail("start", &format!("{e:#}"));
    }
    let note = if check {
        "The check boots the new machine into the NixOS installer and changes nothing on its disk. You may close this page."
    } else {
        "The new machine's disk is erased, then the server is restored and reboots. You may close this page: the restore keeps running."
    };
    Ok(monitor_fragment(op.id(), Some(note)))
}

/// The job as root in its own unit, with a private RuntimeDirectory for the keys.
fn rescue_command(name: &str, suffix: &str, args: &[String]) -> Command {
    let options = [
        "-p".to_string(),
        format!("RuntimeDirectory=neo-rescue-{suffix}"),
        "-p".into(),
        "RuntimeDirectoryMode=0700".into(),
        "-p".into(),
        format!("Description=Neo rescue of {name}"),
        "-E".into(),
        "HOME=/root".into(),
        "-E".into(),
        format!("NIX_BINARY_PATH={}", bins::nix()),
        "-E".into(),
        "PATH=/run/current-system/sw/bin:/usr/bin:/bin".into(),
    ];
    neo_oneshot_command(
        &format!("neo-rescue-{name}-{suffix}.service"),
        &options,
        args,
    )
}

/// `root@host` or `root@host:port`, nothing a shell or ssh would read as more.
fn host_ok(h: &str) -> bool {
    let Some((user, rest)) = h.split_once('@') else {
        return false;
    };
    user == "root"
        && !rest.is_empty()
        && !rest.starts_with('-')
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
}

fn plain(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-:".contains(c))
}

fn opt(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// An OpenSSH private key with Unix line ends and a final newline.
fn normalize_key(text: &str) -> Option<String> {
    let k = text.replace("\r\n", "\n").replace('\r', "\n");
    let k = k.trim();
    (k.starts_with("-----BEGIN ") && k.contains("PRIVATE KEY-----") && k.ends_with("-----"))
        .then(|| format!("{k}\n"))
}

/// A 0600 file in neo-web's private runtime folder; the job takes it over.
fn handoff_file(suffix: &str, what: &str, content: &[u8]) -> Result<PathBuf, String> {
    let path = PathBuf::from(HANDOFF_DIR).join(format!("rescue-{suffix}.{what}"));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| format!("cannot hand the key to the job ({}): {e}", path.display()))?;
    f.write_all(content)
        .map_err(|e| format!("cannot hand the key to the job: {e}"))?;
    Ok(path)
}

fn shred(path: &PathBuf) {
    if let Ok(meta) = fs::metadata(path) {
        let _ = fs::write(path, vec![0u8; meta.len() as usize]);
    }
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_site_only_reaches_the_portal() {
        assert_eq!(site_path("/").as_deref(), Some(BASE));
        for keep in [
            BASE,
            "/backup-store/portal/client/brugg",
            "/static/neo-ui.css",
            "/ws/op/rescue_20261119-120000",
            "/op/monitor/rescue_20261119-120000",
        ] {
            assert_eq!(site_path(keep), None, "{keep}");
        }
        for deny in [
            "/configuration",
            "/backup-store/portalx",
            "/ws/op/activation_1",
            "/ws/status",
            "/secrets/card",
            "/mcp",
        ] {
            assert_eq!(
                site_path(deny).as_deref(),
                Some("/backup-store/portal/not-found"),
                "{deny}"
            );
        }
    }

    #[test]
    fn hosts_and_keys() {
        assert!(host_ok("root@203.0.113.7"));
        assert!(host_ok("root@203.0.113.7:2222"));
        assert!(host_ok("root@[2001:db8::1]"));
        assert!(host_ok("root@vps.example.com"));
        for bad in [
            "203.0.113.7",
            "admin@x",
            "root@",
            "root@-oProxyCommand=x",
            "root@a b",
            "root@a;b",
        ] {
            assert!(!host_ok(bad), "{bad}");
        }
        let k = normalize_key("\r\n-----BEGIN OPENSSH PRIVATE KEY-----\r\nabc\r\n-----END OPENSSH PRIVATE KEY-----\r\n  ").unwrap();
        assert_eq!(
            k,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n"
        );
        assert!(normalize_key("ssh-ed25519 AAAA me").is_none());
    }

    #[test]
    fn people_read_ages_and_sizes() {
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(300), "5 minutes ago");
        assert_eq!(ago(5 * 3600), "5 hours ago");
        assert_eq!(ago(3 * 86400), "3 days ago");
        assert_eq!(size(512), "512 B");
        assert_eq!(size(182_400_000_000), "182 GB");
        assert_eq!(size(1_500_000), "1.5 MB");
    }

    #[test]
    fn commands_for_each_format() {
        let mut c = ClientReport {
            name: "brugg".into(),
            format: "encrypted".into(),
            ..Default::default()
        };
        let url = "https://brugg@backup.example.com/backups";
        assert!(command_computer(&c, url)
            .contains("--from-backup https://brugg@backup.example.com/backups"));
        assert!(command_nixos(&c, url).contains("--key /root/admin_key"));
        c.format = "zfs".into();
        c.git_remote = Some("git@github.com:me/conf.git".into());
        let z = command_computer(&c, url);
        assert!(z.contains("restore git@github.com:me/conf.git") && !z.contains("--from-backup"));
    }

    fn render(name: &str, ctx: &Value) -> String {
        use rocket_dyn_templates::handlebars::Handlebars;
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/templates/");
        let mut hb = Handlebars::new();
        hb.set_strict_mode(false);
        for (t, f) in [
            ("partials/head_meta", "partials/head_meta.html.hbs"),
            (
                "partials/vendor_scripts",
                "partials/vendor_scripts.html.hbs",
            ),
            (name, &format!("{name}.html.hbs")),
        ] {
            hb.register_template_string(t, std::fs::read_to_string(format!("{dir}{f}")).unwrap())
                .unwrap();
        }
        hb.render(name, ctx).unwrap()
    }

    fn report() -> ClientReport {
        ClientReport {
            name: "brugg".into(),
            format: "encrypted".into(),
            configured: true,
            keys: vec![crate::commands::backup_store::KeyInfo {
                label: "damian@laptop".into(),
                fingerprint: "SHA256:abc".into(),
                role: String::new(),
            }],
            last_backup: Some(1_795_575_600),
            oldest_backup: Some(1_794_366_000),
            versions: Some(14),
            size_bytes: Some(182_000_000_000),
            folders: vec!["backups".into()],
            backups: vec![
                crate::commands::backup_store::BackupEntry {
                    time: 1_795_575_600,
                    id: "a1b2c3d4".into(),
                    folder: "backups".into(),
                    size_bytes: Some(210_000_000_000),
                    delta_bytes: Some(450_000_000),
                    estimated: false,
                },
                crate::commands::backup_store::BackupEntry {
                    time: 1_795_489_200,
                    id: "deadbeef".into(),
                    folder: "backups".into(),
                    size_bytes: Some(209_000_000_000),
                    delta_bytes: Some(320_000_000),
                    estimated: false,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn portal_lists_the_clients() {
        let c = report();
        let now_t = 1_795_575_600 + 5 * 3600;
        let full = Report {
            generated: now_t - 60,
            store: crate::commands::backup_store::StoreSummary {
                url: "https://backup.example.com".into(),
                internet: true,
                login: true,
                total_size_bytes: Some(182_000_000_000),
                storage: "dataset".into(),
                disk_total_bytes: Some(2_000_000_000_000),
                disk_used_bytes: Some(400_000_000_000),
                disk_available_bytes: Some(1_600_000_000_000),
            },
            clients: vec![c.clone()],
        };
        let html = render(
            "backup_store/portal",
            &json!({
                "store": store_view(&full, now_t, true),
                "private": true,
                "has_clients": true,
                "clients": [client_card(&c, now_t, full.total_size_bytes())],
                "report_age": "just now",
            }),
        );
        for want in [
            "Backed up 5 hours ago",
            "badge-success",
            "14 backups",
            "182 GB",
            "1.6 TB free of 2.0 TB",
            "a1b2c3d4",
            "210 GB",
            "450 MB",
            "deadbeef",
            r#"href="/backup-store/portal/client/brugg""#,
            "damian@laptop",
        ] {
            assert!(html.contains(want), "missing {want} in portal html");
        }
        let public = render(
            "backup_store/portal",
            &json!({"store": store_view(&full, now_t, false), "private": false}),
        );
        assert!(
            !public.contains("brugg")
                && !public.contains("182 GB")
                && !public.contains("a1b2c3d4")
                && public.contains("Require login")
        );
    }

    #[test]
    fn client_page_is_a_wizard() {
        let c = report();
        let now_t = 1_795_575_600 + 3600;
        let url = "https://brugg@backup.example.com/backups";
        let r: Report = serde_json::from_value(json!({
            "generated": now_t,
            "store": {"url": "https://backup.example.com", "internet": true, "login": true},
            "clients": [],
        }))
        .unwrap();
        let ctx = |can: bool, internet: bool| {
            json!({
                "title": "Restore brugg",
                "store": {"url": "https://backup.example.com", "host": "backup.example.com", "internet": internet, "login": true},
                "client": client_card(&c, now_t, Some(182_000_000_000)),
                "encrypted": true,
                "backup_url": url,
                "folders": c.folders,
                "recent_connection": "5 minutes ago",
                "can_rescue": can,
                "rescue_off_reason": "Turn on the login",
                "cmd_computer": command_computer(&c, url),
                "cmd_nixos": command_nixos(&c, url),
                "cmd_ssh": command_ssh(&c),
                "server_names": ["brugg", "192.168.1.20"],
                "login_suggestions": ["homeserver@brugg"],
                "web_port": "8091",
                "tunnel_down": !internet,
                "wizard_json": wizard_data(&c, None, &r, &["brugg".into()], !internet, can, ""),
            })
        };
        let html = render("backup_store/client", &ctx(true, true));
        for want in [
            "<title>Restore brugg</title>",
            "data-neo-wiz",
            r#"id="neo-wizard-data">{"#,
            "/static/backup_store_wizard.js",
            r#"data-neo-wiz-step="where""#,
            r#"data-neo-wiz-step="login""#,
            r#"data-neo-wiz-step="rescue""#,
            "From your computer",
            "This server does it",
            "On the new machine itself",
            "Over SSH to this server",
            r#"<option value="homeserver@brugg">"#,
            "Show all commands",
            "--from-store &lt;your login to this server&gt; --client brugg",
            "brugg, 192.168.1.20",
            "ssh -N -L 8091:127.0.0.1:8091",
            r#"hx-post="/backup-store/portal/client/brugg/rescue""#,
            "SHA256:abc",
            "connected 5 minutes ago",
            "System → SSH on brugg",
            "Stored backups (2)",
            "a1b2c3d4",
            "210 GB",
            "--from-backup https://brugg@backup.example.com/backups",
        ] {
            assert!(html.contains(want), "{want}");
        }
        let html = render("backup_store/client", &ctx(false, false));
        assert!(!html.contains(r#"hx-post="#));
        assert!(html.contains("Turn on the login"));
        assert!(html.contains("not open to the internet"));
        assert!(html.contains("web address of this store is down"));
    }

    #[test]
    fn wizard_data_is_safe_in_a_script_element() {
        let mut c = report();
        c.name = "x</script><b>".into();
        let r = Report::default();
        let text = wizard_data(&c, None, &r, &[], true, false, "off");
        assert!(!text.contains("</"), "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["client"], "x</script><b>");
        assert_eq!(v["tunnelDown"], true);
        assert_eq!(v["canRescue"], false);
    }

    #[test]
    fn rescue_command_line() {
        let cmd = rescue_command(
            "brugg",
            "20261205-120000",
            &["backup-store".into(), "rescue".into(), "brugg".into()],
        );
        let got: Vec<String> = std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let want: Vec<String> = [
            bins::sudo().as_str(),
            "-n",
            "systemd-run",
            "--collect",
            "--no-ask-password",
            "--no-block",
            "--unit",
            "neo-rescue-brugg-20261205-120000.service",
            "--service-type=oneshot",
            "-p",
            "RuntimeDirectory=neo-rescue-20261205-120000",
            "-p",
            "RuntimeDirectoryMode=0700",
            "-p",
            "Description=Neo rescue of brugg",
            "-E",
            "HOME=/root",
            "-E",
            &format!("NIX_BINARY_PATH={}", bins::nix()),
            "-E",
            "PATH=/run/current-system/sw/bin:/usr/bin:/bin",
            &crate::commands::web::util::neo_bin(),
            "backup-store",
            "rescue",
            "brugg",
        ]
        .map(String::from)
        .into();
        assert_eq!(got, want);
    }

    #[test]
    fn zfs_commands_quote_the_repo() {
        let mut c = ClientReport {
            name: "brugg".into(),
            format: "zfs".into(),
            ..Default::default()
        };
        assert!(command_ssh(&c).contains("restore <your config repo> \\\n"));
        c.git_remote = Some("/srv/my conf".into());
        assert!(command_nixos(&c, "").contains("restore '/srv/my conf' \\\n  --key"));
    }

    #[test]
    fn addresses_skip_docker() {
        let out = "2: enp1s0    inet 192.168.1.20/24 brd 192.168.1.255 scope global enp1s0\\       valid_lft forever\n3: docker0    inet 172.17.0.1/16 scope global docker0\n2: enp1s0    inet6 2001:db8::5/64 scope global\n";
        assert_eq!(addresses(out), ["192.168.1.20", "2001:db8::5"]);
    }
}
