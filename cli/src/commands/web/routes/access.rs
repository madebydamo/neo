//! Access page (docs/design/access-and-defaults.md); changeable values come from settings.toml, so a click shows before the next evaluation.
use std::sync::Arc;

use rocket::form::Form;
use rocket::http::Status;
use rocket::{get, post, FromForm, State};
use rocket_dyn_templates::{Metadata, Template};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use toml_edit::DocumentMut;

use super::access_geo::{self as geo, GeoView, ReportGeo};
use super::pages::{page_or_partial, ShellSlot};
use crate::commands::web::guides::{option_url, service_url};
use crate::commands::web::nix::errors::eval_error_ui;
use crate::commands::web::nix::sections::humanize;
use crate::commands::web::settings::edit::{apply_edit, Edit, PatchOp};
use crate::commands::web::settings::save::load_settings_doc;
use crate::commands::web::settings::toml_item_to_json;
use crate::commands::web::types::{AppConfig, EvalErrorUi, EvalMark};
use crate::commands::web::util::{service_name_ok, Htmx};
use crate::utils::settings::{bool_at, item_at};

/// (id, label, map icon) in matrix column order.
pub(super) const PLACES: [(&str, &str, &str); 4] = [
    ("local", "Home network", "home"),
    ("tailscale", "Tailscale", "vpn"),
    ("netbird", "NetBird", "vpn"),
    ("web", "Internet", "globe"),
];
/// Must match the `neo.access` defaults in nix/modules/core/access.nix.
const DEFAULT_LOGIN: bool = true;
const DEFAULT_SSO: bool = false;

fn all_places() -> Vec<String> {
    PLACES.iter().map(|(id, ..)| id.to_string()).collect()
}

pub(super) fn place_active(id: &str, places: &ReportPlaces) -> bool {
    match id {
        "tailscale" => places.tailscale,
        "netbird" => places.netbird,
        _ => true,
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct AccessReport {
    #[serde(default)]
    pub apps: Vec<ReportApp>,
    #[serde(default)]
    pub ports: Vec<ReportPort>,
    #[serde(default)]
    pub places: ReportPlaces,
    #[serde(default)]
    pub ssh: ReportSsh,
    #[serde(default, alias = "loginPage")]
    pub login_page: ReportLoginPage,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub undescribed: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportApp {
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub ingress: Vec<String>,
    /// None: fixed by the app.
    #[serde(default, alias = "ingressFrom")]
    pub ingress_from: Option<String>,
    #[serde(default)]
    pub auth: ReportAuth,
    #[serde(default)]
    pub sso: Option<ReportSso>,
    #[serde(default, alias = "ownLogin")]
    pub own_login: Option<String>,
    #[serde(default)]
    pub who: ReportWho,
    #[serde(default)]
    pub geo: Option<ReportGeo>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportAuth {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default, alias = "publicPaths")]
    pub public_paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportSso {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportWho {
    #[serde(default)]
    pub users: Vec<String>,
    #[serde(default)]
    pub groups: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportPort {
    /// None for a port nobody describes.
    #[serde(default)]
    pub id: Option<String>,
    pub protocol: String,
    pub port: u32,
    #[serde(default)]
    pub interface: Option<String>,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub described: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub open: bool,
    /// Docker binds the port to this address only ("" = every address).
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub firewall: Firewall,
}

impl ReportPort {
    pub(super) fn is_wildcard(&self) -> bool {
        matches!(self.address.trim(), "" | "0.0.0.0" | "::" | "[::]")
    }

    pub(super) fn vpn_place(&self) -> Option<&'static str> {
        match self.interface.as_deref() {
            Some("wt0") => Some("netbird"),
            Some(i) if i.starts_with("tailscale") => Some("tailscale"),
            _ => None,
        }
    }
}

/// `firewallState` in nix/modules/core/exposure.nix.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Firewall {
    Allowed,
    Interface,
    Docker,
    Blocked,
    Off,
    #[default]
    #[serde(other)]
    Unknown,
}

impl Firewall {
    pub(super) fn skipped(self) -> bool {
        matches!(self, Firewall::Docker | Firewall::Off)
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportPlaces {
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub tailscale: bool,
    #[serde(default)]
    pub netbird: bool,
    #[serde(default)]
    pub relay: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportSsh {
    #[serde(default)]
    pub ports: Vec<u32>,
    #[serde(default)]
    pub users: Vec<String>,
    #[serde(default)]
    pub keys: Vec<String>,
    /// Keys of other computers: homeserver only, never a decryptor.
    #[serde(default, alias = "machineKeys")]
    pub machine_keys: Vec<String>,
    #[serde(default)]
    pub access: String,
    #[serde(default, alias = "passwordLogin")]
    pub password_login: bool,
    #[serde(default, alias = "consolePassword")]
    pub console_password: bool,
    #[serde(default, alias = "netbirdSsh")]
    pub netbird_ssh: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportLoginPage {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub users: Vec<String>,
    #[serde(default)]
    pub providers: Vec<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default, alias = "oidcApps")]
    pub oidc_apps: Vec<String>,
}

#[derive(Serialize, Default)]
struct Toggle {
    id: String,
    label: String,
    on: bool,
    /// The place is not set up on this server.
    inactive: bool,
    path: String,
    value: String,
    /// Anyone on the internet gets in without a login.
    danger: bool,
    /// Open on purpose: a public website, or the app's own login guards it.
    info: bool,
}

/// Matches rows whose tags contain `id`.
#[derive(Serialize, Default, Debug)]
struct Filter {
    id: &'static str,
    label: &'static str,
    help: &'static str,
    apps: usize,
    ports: usize,
}

const FILTERS: [(&str, &str, &str); 9] = [
    (
        "risk",
        "Problems",
        "Apps whose login was turned off while the internet reaches them, and ports Neo cannot explain",
    ),
    (
        "bucket-public",
        "Public websites",
        "Open to everyone on the internet, on purpose",
    ),
    (
        "bucket-own",
        "App's own login",
        "On the internet; the app asks for its own login instead of the login page",
    ),
    (
        "internet-nologin",
        "Internet without login page",
        "Reachable from the internet and the login page does not guard it",
    ),
    ("internet", "On the internet", "Reachable from the internet"),
    (
        "nologin",
        "No login page",
        "The login page does not guard it (the app may still have its own login)",
    ),
    (
        "openpaths",
        "Open paths",
        "Some addresses of the app skip the login page (share links, phone apps)",
    ),
    (
        "skipsfw",
        "Skips the firewall",
        "Docker publishes the port before the firewall sees it",
    ),
    (
        "changed",
        "Changed for an app",
        "Set for this app instead of following the defaults",
    ),
];

/// Space-separated quick-filter tags, then each of `more` that holds.
pub(super) fn exposure_tags(internet: bool, no_login: bool, more: &[(bool, &str)]) -> String {
    let mut t = Vec::new();
    if internet {
        t.push("internet");
    }
    if no_login {
        t.push("nologin");
    }
    if internet && no_login {
        t.push("internet-nologin");
    }
    t.extend(more.iter().filter(|(on, _)| *on).map(|(_, tag)| *tag));
    t.join(" ")
}

#[derive(Serialize, Default)]
struct Defaults {
    places: Vec<Toggle>,
    login: Toggle,
    sso: Toggle,
    sso_blocked: bool,
    geo: GeoView,
}

#[derive(Serialize, Default)]
struct Setting {
    changed: bool,
    /// The app fixes the value itself.
    fixed: bool,
}

#[derive(Serialize, Default)]
struct AppRow {
    name: String,
    title: String,
    icon: Option<String>,
    url: Option<String>,
    host: Option<String>,
    settings_url: String,
    places: Vec<Toggle>,
    places_state: Setting,
    login: Option<Toggle>,
    login_state: Setting,
    sso: Option<Toggle>,
    sso_state: Setting,
    geo: Option<GeoView>,
    own_login: Option<String>,
    public_paths: usize,
    who: String,
    /// Show "Use defaults".
    any_changed: bool,
    risk: Option<String>,
    public_by_design: bool,
    bucket: &'static str,
    tags: String,
}

#[derive(Serialize, Default)]
struct KeyRow {
    kind: String,
    comment: String,
    tail: String,
    machine: bool,
}

#[derive(Serialize, Default)]
struct Warning {
    level: &'static str,
    text: String,
    link: Option<String>,
    link_label: Option<String>,
}

#[derive(Serialize, Default)]
struct AccessContext {
    defaults: Defaults,
    apps: Vec<AppRow>,
    place_headers: Vec<Toggle>,
    ports: super::access_ports::PortsFlow,
    filters: Vec<Filter>,
    map: super::access_map::AccessMap,
    ssh: ReportSsh,
    ssh_keys: Vec<KeyRow>,
    ssh_keys_url: String,
    ssh_access_label: &'static str,
    ssh_access_url: String,
    console_password_url: String,
    login_page: ReportLoginPage,
    login_page_settings_url: String,
    warnings: Vec<Warning>,
    domain: Option<String>,
    relay: bool,
    save_error: Option<String>,
    assistant: bool,
    geo_dialog: bool,
    #[serde(flatten)]
    eval_error: EvalErrorUi,
    eval: EvalMark,
}

fn path_of(path: &str) -> Vec<&str> {
    path.split('.').collect()
}

fn places_value(v: Option<Value>) -> Option<Vec<String>> {
    let v = v?;
    Some(
        v.as_array()?
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
    )
}

fn places_at(doc: &DocumentMut, path: &str) -> Option<Vec<String>> {
    places_value(toml_item_to_json(item_at(doc, &path_of(path))?))
}

/// Matrix order, so a stored list and a default compare equal.
fn ordered(list: &[String]) -> Vec<String> {
    PLACES
        .iter()
        .filter(|(id, ..)| list.iter().any(|x| x == id))
        .map(|(id, ..)| id.to_string())
        .collect()
}

fn toggled(list: &[String], id: &str) -> Vec<String> {
    let mut l: Vec<String> = list.iter().filter(|x| *x != id).cloned().collect();
    if !list.iter().any(|x| x == id) {
        l.push(id.to_string());
    }
    ordered(&l)
}

struct Effective {
    places: Vec<String>,
    login: bool,
    sso: bool,
    geo: geo::Lists,
}

fn defaults_of(doc: &DocumentMut) -> Effective {
    Effective {
        places: places_at(doc, "access.defaultIngress")
            .map(|l| ordered(&l))
            .unwrap_or_else(all_places),
        login: bool_at(doc, &["access", "defaultLogin"]).unwrap_or(DEFAULT_LOGIN),
        sso: bool_at(doc, &["access", "defaultSso"]).unwrap_or(DEFAULT_SSO),
        geo: geo::defaults_of(doc),
    }
}

fn ssh_access_label(mode: &str) -> &'static str {
    match mode {
        "netbird" => "NetBird only (reopens if down)",
        "tailscale" => "Tailscale only (reopens if down)",
        "both" => "NetBird & Tailscale (reopens if both down)",
        _ => "Everywhere",
    }
}

/// `ssh-ed25519 AAAA… comment` → type, comment and the key's last characters.
fn key_row(key: &str, machine: bool) -> KeyRow {
    let mut parts = key.split_whitespace();
    let kind = parts.next().unwrap_or_default().to_string();
    let blob = parts.next().unwrap_or_default();
    let comment = parts.collect::<Vec<_>>().join(" ");
    KeyRow {
        kind: kind.trim_start_matches("ssh-").to_string(),
        comment,
        tail: crate::utils::text::tail(blob, 10).to_string(),
        machine,
    }
}

fn who_label(app: &ReportApp, login_on: bool, sso_on: bool, lp: &ReportLoginPage) -> String {
    if !login_on && !sso_on {
        return match &app.own_login {
            Some(own) => own.clone(),
            None => "Everyone who can reach it".into(),
        };
    }
    let mut parts = Vec::new();
    let users = &app.who.users;
    if !lp.users.is_empty() {
        if users.len() == lp.users.len() {
            parts.push(if users.len() == 1 {
                "Your 1 user".to_string()
            } else {
                format!("All {} users", users.len())
            });
        } else if users.is_empty() {
            parts.push("No user".into());
        } else {
            parts.push(users.join(", "));
        }
    }
    if !lp.providers.is_empty() {
        if lp.groups.is_empty() {
            parts.push(format!("{} accounts", lp.providers.join(", ")));
        } else if !app.who.groups.is_empty() {
            parts.push(format!("groups {}", app.who.groups.join(", ")));
        }
    }
    if parts.is_empty() {
        "Nobody yet: add users to the login page".into()
    } else {
        parts.join(" · ")
    }
}

/// `make` fills what is not id, label or inactive.
fn place_toggles(places: &ReportPlaces, make: impl Fn(&str) -> Toggle) -> Vec<Toggle> {
    PLACES
        .iter()
        .map(|(id, label, _)| Toggle {
            id: id.to_string(),
            label: label.to_string(),
            inactive: !place_active(id, places),
            ..make(id)
        })
        .collect()
}

fn build(report: &AccessReport, doc: &DocumentMut) -> AccessContext {
    let d = defaults_of(doc);
    let lp = &report.login_page;

    let defaults = Defaults {
        places: place_toggles(&report.places, |id| Toggle {
            on: d.places.iter().any(|x| x == id),
            path: "access.defaultIngress".into(),
            value: json!(toggled(&d.places, id)).to_string(),
            ..Default::default()
        }),
        login: Toggle {
            id: "login".into(),
            label: "Ask for login".into(),
            on: d.login,
            path: "access.defaultLogin".into(),
            value: json!(!d.login).to_string(),
            ..Default::default()
        },
        sso: Toggle {
            id: "sso".into(),
            label: "Sign in with the login page account".into(),
            on: d.sso,
            path: "access.defaultSso".into(),
            value: json!(!d.sso).to_string(),
            ..Default::default()
        },
        sso_blocked: !lp.enabled && !d.sso,
        geo: geo::view(
            "default".into(),
            "access.defaultGeo",
            &d.geo,
            &geo::set_at(doc, "access.defaultGeo"),
            None,
            |_| false,
        ),
    };

    let mut warnings = Vec::new();
    let mut apps: Vec<AppRow> = report
        .apps
        .iter()
        .map(|a| {
            let base = format!("services.{}", a.name);
            let set_places = places_at(doc, &format!("{base}.ingress"));
            let places_fixed = a.ingress_from.is_none();
            let places = match (&set_places, places_fixed) {
                (Some(l), _) => ordered(l),
                (None, false) => d.places.clone(),
                (None, true) => ordered(&a.ingress),
            };
            let set_login = bool_at(doc, &path_of(&format!("{base}.auth.enabled")));
            let login_fixed = a.auth.from.is_none();
            let login_on = a.auth.available
                && set_login.unwrap_or(if login_fixed { a.auth.enabled } else { d.login });
            let set_sso = bool_at(doc, &path_of(&format!("{base}.sso")));
            let sso_on = a.sso.as_ref().is_some_and(|s| {
                set_sso.unwrap_or(if s.from.is_none() { s.enabled } else { d.sso })
            });

            // No login on purpose (a public website): the app has none, or its module fixes it off.
            let public_by_design =
                !a.auth.available || (login_fixed && set_login.is_none() && !login_on);
            let internet = places.iter().any(|p| p == "web");
            let risk =
                if internet && !login_on && !sso_on && a.own_login.is_none() && !public_by_design {
                    Some("Anyone on the internet can open it without logging in.".to_string())
                } else {
                    None
                };
            let title = humanize(&a.name);
            let geo_view = a.geo.as_ref().map(|g| {
                let set = geo::set_at(doc, &format!("{base}.geo"));
                let mut v = geo::view(
                    format!("app-{}", a.name),
                    &format!("{base}.geo"),
                    &geo::app_lists(g, &set, &d.geo),
                    &set,
                    Some(&d.geo),
                    |i| geo::fixed(g, i),
                );
                v.title = Some(title.clone());
                v
            });
            let geo_changed = a.geo.as_ref().is_some_and(|g| {
                let set = geo::set_at(doc, &format!("{base}.geo"));
                (0..geo::FIELDS.len()).any(|i| set[i].is_some() && !geo::fixed(g, i))
            });
            let any_changed = (set_places.is_some() && !places_fixed)
                || (set_login.is_some() && !login_fixed)
                || (set_sso.is_some() && a.sso.as_ref().is_some_and(|s| s.from.is_some()))
                || geo_changed;
            let open_paths = login_on && !a.auth.public_paths.is_empty();
            let tags = exposure_tags(
                internet,
                !login_on,
                &[
                    (open_paths, "openpaths"),
                    (risk.is_some(), "risk"),
                    (any_changed, "changed"),
                ],
            );
            AppRow {
                tags,
                public_by_design,
                bucket: "",
                places: place_toggles(&report.places, |id| Toggle {
                    on: places.iter().any(|x| x == id),
                    path: format!("{base}.ingress"),
                    value: json!(toggled(&places, id)).to_string(),
                    danger: id == "web" && internet && !login_on && !sso_on,
                    ..Default::default()
                }),
                places_state: Setting {
                    changed: set_places.is_some(),
                    fixed: places_fixed,
                },
                login: a.auth.available.then(|| Toggle {
                    id: "login".into(),
                    label: "Login page".into(),
                    on: login_on,
                    path: format!("{base}.auth.enabled"),
                    value: json!(!login_on).to_string(),
                    danger: internet && !login_on && !sso_on,
                    ..Default::default()
                }),
                login_state: Setting {
                    changed: set_login.is_some(),
                    fixed: login_fixed,
                },
                sso: a.sso.as_ref().map(|_| Toggle {
                    id: "sso".into(),
                    label: "Sign in with the login page".into(),
                    on: sso_on,
                    inactive: !lp.enabled,
                    path: format!("{base}.sso"),
                    value: json!(!sso_on).to_string(),
                    danger: false,
                    info: false,
                }),
                sso_state: Setting {
                    changed: set_sso.is_some(),
                    fixed: a.sso.as_ref().is_some_and(|s| s.from.is_none()),
                },
                geo: geo_view,
                any_changed,
                own_login: a.own_login.clone(),
                public_paths: if login_on {
                    a.auth.public_paths.len()
                } else {
                    0
                },
                who: who_label(a, login_on, sso_on, lp),
                host: a.hosts.first().cloned(),
                url: a.url.clone(),
                icon: a.icon.clone(),
                settings_url: format!("{}?focus=ingress", service_url(&a.name)),
                name: a.name.clone(),
                title,
                risk,
            }
        })
        .collect();
    apps.sort_by_key(|a| a.title.to_lowercase());

    let login_needed = apps.iter().any(|a| a.login.as_ref().is_some_and(|t| t.on));
    if login_needed && !lp.enabled {
        warnings.push(Warning {
            level: "error",
            text: "Some apps ask for login, but the login page (tinyauth) is off, so they cannot open.".into(),
            link: Some(service_url("tinyauth")),
            link_label: Some("Login page settings".into()),
        });
    }
    let ports = super::access_ports::build(&report.ports, &report.places);
    let map_apps: Vec<super::access_map::MapApp> = apps
        .iter()
        .map(|a| super::access_map::MapApp {
            name: a.name.clone(),
            title: a.title.clone(),
            icon: a.icon.clone(),
            places: a
                .places
                .iter()
                .filter(|t| t.on)
                .map(|t| t.id.clone())
                .collect(),
            login_on: a.login.as_ref().is_some_and(|t| t.on),
            sso_on: a.sso.as_ref().is_some_and(|t| t.on),
            own_login: a.own_login.is_some(),
            public_by_design: a.public_by_design,
            open_paths: a.public_paths,
        })
        .collect();
    for (a, m) in apps.iter_mut().zip(&map_apps) {
        let bucket = super::access_map::bucket_of(m, &report.places);
        a.tags = format!("{} bucket-{bucket}", a.tags).trim().to_string();
        a.bucket = bucket;
        if bucket == "public" || bucket == "own" {
            // Open on purpose: blue, not red.
            for t in a.places.iter_mut().filter(|t| t.id == "web") {
                t.info = true;
                t.danger = false;
            }
            if let Some(t) = a.login.as_mut() {
                t.info = true;
                t.danger = false;
            }
        }
    }
    let map = super::access_map::build(&map_apps, &report.ports, &report.places, &report.ssh);
    let has = |tags: &str, id: &str| tags.split(' ').any(|t| t == id);
    let filters = FILTERS
        .iter()
        .map(|(id, label, help)| Filter {
            id,
            label,
            help,
            apps: apps.iter().filter(|a| has(&a.tags, id)).count(),
            ports: ports.ports.iter().filter(|p| has(&p.tags, id)).count(),
        })
        .collect();

    AccessContext {
        defaults,
        place_headers: place_toggles(&report.places, |_| Toggle::default()),
        apps,
        ports,
        filters,
        map,
        ssh_keys: report
            .ssh
            .keys
            .iter()
            .map(|k| key_row(k, false))
            .chain(report.ssh.machine_keys.iter().map(|k| key_row(k, true)))
            .collect(),
        ssh: report.ssh.clone(),
        ssh_keys_url: option_url("core.ssh.authorizedKeys"),
        ssh_access_label: ssh_access_label(&report.ssh.access),
        ssh_access_url: option_url("core.ssh.access"),
        console_password_url: option_url("core.hashedLinuxPassword"),
        login_page: lp.clone(),
        login_page_settings_url: option_url("tinyauth.users"),
        warnings,
        domain: report.domain.clone(),
        relay: report.places.relay,
        assistant: crate::commands::web::agent::available(),
        ..Default::default()
    }
}

async fn context(config: &AppConfig, error: Option<String>) -> AccessContext {
    let (r, eval) = config.eval.access().await;
    let mut ctx = match r {
        Ok(report) => match load_settings_doc(&config.settings_path) {
            Ok(doc) => build(&report, &doc),
            Err(e) => AccessContext {
                save_error: Some(format!("Could not read the settings: {}", e.message())),
                ..Default::default()
            },
        },
        Err(e) => {
            eprintln!("web: nix extract_access failed: {e:#}");
            AccessContext {
                eval_error: eval_error_ui("Nix error while building the access overview", &e),
                ..Default::default()
            }
        }
    };
    if error.is_some() {
        ctx.save_error = error;
    }
    ctx.eval = eval;
    ctx
}

#[get("/configuration/access")]
pub async fn configuration_access(
    config: &State<Arc<AppConfig>>,
    htmx: Htmx,
    meta: Metadata<'_>,
) -> Template {
    let mut ctx = context(config, None).await;
    ctx.geo_dialog = htmx.target() != Some("access-page");
    let slot = ShellSlot {
        url: "/configuration/access",
        tab: "settings",
        detail: Some("Access".into()),
    };
    page_or_partial(config, htmx, &meta, "access", ctx, slot).await
}

#[derive(FromForm)]
pub struct AccessSet {
    path: String,
    /// JSON; empty follows the default again. With `op=add` the typed geo entries.
    #[field(default = String::new())]
    value: String,
    /// `follow`: remove the app's places, login, SSO and geo values (path = `services.<app>`). Geo lists: `add` typed entries, `remove` or `toggle` the entry in `value`, `default` to follow the default again.
    #[field(default = String::new())]
    op: String,
}

enum Field {
    Places,
    Bool,
    Geo(usize),
}

fn field_of(path: &str) -> Option<Field> {
    match path {
        "access.defaultIngress" => return Some(Field::Places),
        "access.defaultLogin" | "access.defaultSso" => return Some(Field::Bool),
        _ => {}
    }
    if let Some(f) = path.strip_prefix("access.defaultGeo.") {
        return geo::field_index(f).map(Field::Geo);
    }
    let rest = path.strip_prefix("services.")?;
    let (svc, key) = rest.split_once('.')?;
    if !service_name_ok(svc) {
        return None;
    }
    match key {
        "ingress" => Some(Field::Places),
        "auth.enabled" | "sso" => Some(Field::Bool),
        k => geo::field_index(k.strip_prefix("geo.")?).map(Field::Geo),
    }
}

fn split(path: &str) -> Vec<String> {
    path.split('.').map(str::to_string).collect()
}

fn set_or_unset(path: &str, value: Value, follows: Option<&Value>) -> PatchOp {
    let path = split(path);
    if follows == Some(&value) {
        PatchOp::Unset {
            path,
            secret: false,
        }
    } else {
        PatchOp::Set { path, value }
    }
}

fn geo_ops(
    report: &AccessReport,
    doc: &DocumentMut,
    form: &AccessSet,
    i: usize,
    d: &Effective,
) -> Result<Vec<PatchOp>, String> {
    let kind = geo::FIELDS[i].kind;
    let (current, follows) = match form.path.strip_prefix("services.") {
        None => (d.geo.clone(), Some(Vec::new())),
        Some(rest) => {
            let app = rest
                .split_once('.')
                .map(|(a, _)| a)
                .ok_or("Unknown setting")?;
            let a = report
                .apps
                .iter()
                .find(|x| x.name == app)
                .ok_or("Unknown app")?;
            let g = a.geo.as_ref().ok_or("This app has no geo & IP filter")?;
            let set = geo::set_at(doc, &format!("services.{app}.geo"));
            (
                geo::app_lists(g, &set, &d.geo),
                (!geo::fixed(g, i)).then(|| d.geo[i].clone()),
            )
        }
    };
    let entries = match form.op.as_str() {
        "add" => {
            let mut l = current[i].clone();
            l.extend(geo::parse_entries(kind, &form.value)?);
            l
        }
        "remove" => {
            let gone = geo::canonical(kind, std::slice::from_ref(&form.value));
            current[i]
                .iter()
                .filter(|x| !gone.contains(x))
                .cloned()
                .collect()
        }
        "toggle" => {
            let entry = geo::check(kind, &form.value)?;
            let mut l = current[i].clone();
            if l.contains(&entry) {
                l.retain(|x| *x != entry);
            } else {
                l.push(entry);
            }
            l
        }
        "default" => follows
            .clone()
            .ok_or("This list is chosen by the app itself")?,
        "" => {
            let value: Value = serde_json::from_str(&form.value).map_err(|_| "Invalid value")?;
            places_value(Some(value))
                .ok_or("Expected a list")?
                .iter()
                .map(|x| geo::check(kind, x))
                .collect::<Result<Vec<_>, _>>()?
        }
        _ => return Err("Unknown change".into()),
    };
    let value = geo::canonical(kind, &entries);
    geo::ip_overlap(&current, i, &value)?;
    Ok(vec![set_or_unset(
        &form.path,
        json!(value),
        follows.map(|f| json!(f)).as_ref(),
    )])
}

/// A value equal to what the setting would follow anyway is removed instead.
fn ops_for(
    report: &AccessReport,
    doc: &DocumentMut,
    form: &AccessSet,
) -> Result<Vec<PatchOp>, String> {
    if form.op == "follow" {
        let a = form
            .path
            .strip_prefix("services.")
            .and_then(|app| report.apps.iter().find(|x| x.name == app))
            .ok_or("Unknown app")?;
        let app = &a.name;
        let mut ops = Vec::new();
        if a.ingress_from.is_some() {
            ops.push(format!("services.{app}.ingress"));
        }
        if a.auth.from.is_some() {
            ops.push(format!("services.{app}.auth.enabled"));
        }
        if a.sso.as_ref().is_some_and(|s| s.from.is_some()) {
            ops.push(format!("services.{app}.sso"));
        }
        if let Some(g) = &a.geo {
            for (i, f) in geo::FIELDS.iter().enumerate() {
                if !geo::fixed(g, i) {
                    ops.push(format!("services.{app}.geo.{}", f.id));
                }
            }
        }
        return Ok(ops
            .into_iter()
            .map(|p| PatchOp::Unset {
                path: split(&p),
                secret: false,
            })
            .collect());
    }

    let field = field_of(&form.path).ok_or("This setting cannot be changed here")?;
    let d = defaults_of(doc);
    if let Field::Geo(i) = field {
        return geo_ops(report, doc, form, i, &d);
    }
    if !form.op.is_empty() {
        return Err("Unknown change".into());
    }
    let value: Value = serde_json::from_str(&form.value).map_err(|_| "Invalid value")?;
    let value = match field {
        Field::Places => {
            let list = places_value(Some(value)).ok_or("Expected a list of places")?;
            if list.iter().any(|p| !PLACES.iter().any(|(id, ..)| id == p)) {
                return Err("Unknown place".into());
            }
            json!(ordered(&list))
        }
        Field::Bool | Field::Geo(_) => json!(value.as_bool().ok_or("Expected on or off")?),
    };

    let follows: Option<Value> = match form.path.as_str() {
        "access.defaultIngress" => Some(json!(all_places())),
        "access.defaultLogin" => Some(json!(DEFAULT_LOGIN)),
        "access.defaultSso" => Some(json!(DEFAULT_SSO)),
        p => {
            let (app, key) = p
                .strip_prefix("services.")
                .and_then(|r| r.split_once('.'))
                .ok_or("Unknown setting")?;
            let a = report
                .apps
                .iter()
                .find(|x| x.name == app)
                .ok_or("Unknown app")?;
            match key {
                "ingress" => a.ingress_from.as_ref().map(|_| json!(d.places)),
                "auth.enabled" if a.auth.available => a.auth.from.as_ref().map(|_| json!(d.login)),
                "auth.enabled" => return Err("This app has no login page setting".into()),
                "sso" => match &a.sso {
                    Some(s) => s.from.as_ref().map(|_| json!(d.sso)),
                    None => return Err("This app cannot sign in with the login page".into()),
                },
                _ => return Err("Unknown setting".into()),
            }
        }
    };
    Ok(vec![set_or_unset(&form.path, value, follows.as_ref())])
}

async fn apply(config: &AppConfig, form: &AccessSet) -> Result<(), String> {
    let (r, _) = config.eval.access().await;
    let report = r.map_err(|e| format!("The overview could not be evaluated: {e:#}"))?;
    let doc = load_settings_doc(&config.settings_path).map_err(|e| e.message().to_string())?;
    let ops = ops_for(&report, &doc, form)?;
    if ops.is_empty() {
        return Ok(());
    }
    apply_edit(config, Edit::Patch { ops })
        .await
        .map_err(|e| e.message().to_string())
}

#[post("/access/set", data = "<form>")]
pub async fn access_set(config: &State<Arc<AppConfig>>, form: Form<AccessSet>) -> Template {
    let error = apply(config, &form).await.err();
    Template::render("access", context(config, error).await)
}

fn geo_key(path: &str) -> Option<String> {
    if path.starts_with("access.defaultGeo.") {
        return Some("default".into());
    }
    let (app, key) = path.strip_prefix("services.")?.split_once('.')?;
    key.starts_with("geo.").then(|| format!("app-{app}"))
}

fn into_geo(ctx: AccessContext, key: &str) -> Result<GeoView, String> {
    let fallback = ctx
        .save_error
        .clone()
        .unwrap_or_else(|| "This app has no geo & IP filter.".into());
    std::iter::once(ctx.defaults.geo)
        .chain(ctx.apps.into_iter().filter_map(|a| a.geo))
        .find(|g| g.key == key && !g.fields.is_empty())
        .ok_or(fallback)
}

#[get("/access/geo?<key>")]
pub async fn access_geo(config: &State<Arc<AppConfig>>, key: &str) -> Template {
    let ctx = if service_name_ok(key.strip_prefix("app-").unwrap_or(key)) {
        into_geo(context(config, None).await, key)
    } else {
        Err("Unknown app".into())
    };
    Template::render(
        "access_geo",
        match ctx {
            Ok(geo) => json!({ "geo": geo }),
            Err(error) => json!({ "error": error }),
        },
    )
}

#[post("/access/geo/set", data = "<form>")]
pub async fn access_geo_set(
    config: &State<Arc<AppConfig>>,
    form: Form<AccessSet>,
) -> Result<Template, Status> {
    let key = geo_key(&form.path).ok_or(Status::BadRequest)?;
    let error = apply(config, &form).await.err();
    let mut geo = into_geo(context(config, None).await, &key).map_err(|_| Status::NotFound)?;
    let field = geo
        .fields
        .iter_mut()
        .find(|f| f.path == form.path)
        .ok_or(Status::NotFound)?;
    field.error = error;
    let field = serde_json::to_value(&*field).map_err(|_| Status::InternalServerError)?;
    Ok(Template::render(
        "access_geo_write",
        json!({ "geo": geo, "field": field }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> AccessReport {
        AccessReport {
            apps: vec![
                ReportApp {
                    name: "immich".into(),
                    ingress: all_places(),
                    ingress_from: Some("access.defaultIngress".into()),
                    auth: ReportAuth {
                        available: true,
                        enabled: true,
                        from: Some("access.defaultLogin".into()),
                        ..Default::default()
                    },
                    geo: Some(geo_report(&[])),
                    ..Default::default()
                },
                ReportApp {
                    name: "gitea".into(),
                    ingress: vec!["local".into()],
                    ingress_from: None,
                    auth: ReportAuth {
                        available: true,
                        enabled: false,
                        from: None,
                        ..Default::default()
                    },
                    own_login: Some("Gitea accounts".into()),
                    geo: Some(geo_report(&[("countryWhitelist", &["CH"])])),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn geo_report(fixed: &[(&str, &[&str])]) -> ReportGeo {
        geo::FIELDS
            .iter()
            .map(|f| {
                let own = fixed.iter().find(|(id, _)| *id == f.id);
                (
                    f.id.to_string(),
                    geo::ReportGeoField {
                        value: own
                            .map(|(_, v)| v.iter().map(|x| x.to_string()).collect())
                            .unwrap_or_default(),
                        from: own.is_none().then(|| format!("access.defaultGeo.{}", f.id)),
                    },
                )
            })
            .collect()
    }

    fn form(path: &str, value: &str) -> AccessSet {
        AccessSet {
            path: path.into(),
            value: value.into(),
            op: String::new(),
        }
    }

    #[test]
    fn same_as_default_unsets_and_other_values_set() {
        let doc: DocumentMut = "[access]\ndefaultIngress = [\"local\", \"netbird\"]\n"
            .parse()
            .unwrap();
        let ops = ops_for(
            &report(),
            &doc,
            &form("services.immich.ingress", r#"["netbird","local"]"#),
        )
        .unwrap();
        assert!(
            matches!(&ops[0], PatchOp::Unset { path, .. } if path.join(".") == "services.immich.ingress")
        );
        let ops = ops_for(
            &report(),
            &doc,
            &form("services.immich.ingress", r#"["local"]"#),
        )
        .unwrap();
        assert!(matches!(&ops[0], PatchOp::Set { value, .. } if value == &json!(["local"])));
        // A fixed value never unsets: there is no default to follow.
        let ops = ops_for(
            &report(),
            &doc,
            &form("services.gitea.ingress", r#"["local"]"#),
        )
        .unwrap();
        assert!(matches!(&ops[0], PatchOp::Set { .. }));
    }

    #[test]
    fn refuses_other_paths_and_bad_values() {
        let doc = DocumentMut::new();
        assert!(ops_for(&report(), &doc, &form("core.ssh.authorizedKeys", "[]")).is_err());
        assert!(ops_for(
            &report(),
            &doc,
            &form("services.immich.ingress", r#"["moon"]"#)
        )
        .is_err());
        assert!(ops_for(
            &report(),
            &doc,
            &form("services.immich.auth.enabled", "\"yes\"")
        )
        .is_err());
        assert!(ops_for(&report(), &doc, &form("services.immich.sso", "true")).is_err());
    }

    #[test]
    fn effective_values_follow_settings_before_the_evaluation() {
        let doc: DocumentMut = "[access]\ndefaultIngress = [\"local\"]\ndefaultLogin = false\n"
            .parse()
            .unwrap();
        let ctx = build(&report(), &doc);
        let immich = ctx.apps.iter().find(|a| a.name == "immich").unwrap();
        let on: Vec<_> = immich
            .places
            .iter()
            .filter(|p| p.on)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(on, ["local"]);
        assert!(!immich.login.as_ref().unwrap().on);
        assert!(!immich.places_state.changed);
        // Gitea fixes its places and login: it keeps them.
        let gitea = ctx.apps.iter().find(|a| a.name == "gitea").unwrap();
        assert!(gitea.places_state.fixed);
        assert_eq!(gitea.who, "Gitea accounts");
    }

    #[test]
    fn internet_without_any_login_is_a_warning() {
        let doc: DocumentMut = "[access]\ndefaultLogin = false\n".parse().unwrap();
        let ctx = build(&report(), &doc);
        assert!(ctx
            .apps
            .iter()
            .find(|a| a.name == "immich")
            .unwrap()
            .risk
            .is_some());
        // The verdict above the map says it (no second warning).
        assert!(!ctx.map.ok);
        assert!(ctx.apps.iter().any(|a| a.tags.contains("bucket-open")));
    }

    /// The report's camelCase keys are only read; the template uses snake_case.
    #[test]
    fn page_renders_logins_and_port_flow() {
        let hb = crate::commands::web::util::test_templates::handlebars();
        let mut r = report();
        r.ssh = serde_json::from_value(json!({
            "consolePassword": true, "passwordLogin": false, "netbirdSsh": true,
            "access": "netbird",
            "ports": [22], "users": ["admin"], "keys": []
        }))
        .unwrap();
        r.login_page.oidc_apps = vec!["vaultwarden".into()];
        for (port, iface, fw) in [
            (22, None, Firewall::Allowed),
            (9980, None, Firewall::Docker),
            (9982, Some("ve-streamproxy"), Firewall::Interface),
            (8080, None, Firewall::Blocked),
        ] {
            r.ports.push(ReportPort {
                protocol: "tcp".into(),
                port,
                interface: iface.map(str::to_string),
                described: true,
                label: format!("Port {port}"),
                login: "x".into(),
                firewall: fw,
                ..Default::default()
            });
        }
        let ctx = build(&r, &DocumentMut::new());
        let html = hb.render("access", &ctx).unwrap();
        assert!(html.contains("Allow SSH from</dt><dd>NetBird only (reopens if down)"));
        assert!(html.contains("Console password</dt><dd>Set"));
        assert!(html.contains("NetBird SSH</dt><dd>On"));
        assert!(html.contains("vaultwarden"));
        assert!(html.contains("Skips the firewall"));
        assert!(html.contains("Blocked by the firewall"));
        assert!(html.contains("/configuration/core/core?focus"));
    }

    #[test]
    fn firewall_states_parse_and_keep_their_names() {
        let p: ReportPort =
            serde_json::from_value(json!({"protocol": "tcp", "port": 1, "firewall": "docker"}))
                .unwrap();
        assert_eq!(p.firewall, Firewall::Docker);
        let p: ReportPort =
            serde_json::from_value(json!({"protocol": "tcp", "port": 1, "firewall": "later"}))
                .unwrap();
        assert_eq!(p.firewall, Firewall::Unknown);
        let p: ReportPort = serde_json::from_value(json!({"protocol": "tcp", "port": 1})).unwrap();
        assert_eq!(p.firewall, Firewall::Unknown);
        assert_eq!(json!(Firewall::Interface), json!("interface"));
    }

    #[test]
    fn key_tail_is_the_last_ten_chars() {
        assert_eq!(
            key_row("ssh-ed25519 AAAAC3Nza1234567890 me@x", false).tail,
            "1234567890"
        );
        assert_eq!(key_row("ssh-ed25519 short", false).tail, "short");
    }

    #[test]
    fn follow_removes_only_inherited_values() {
        let doc = DocumentMut::new();
        let f = AccessSet {
            path: "services.gitea".into(),
            value: String::new(),
            op: "follow".into(),
        };
        let ops = ops_for(&report(), &doc, &f).unwrap();
        let paths: Vec<String> = ops
            .iter()
            .map(|o| match o {
                PatchOp::Unset { path, .. } => path.join("."),
                PatchOp::Set { .. } => panic!("follow only unsets"),
            })
            .collect();
        assert_eq!(
            paths,
            [
                "services.gitea.geo.countryBlacklist",
                "services.gitea.geo.continentBlacklist",
                "services.gitea.geo.ipWhitelist",
                "services.gitea.geo.ipBlacklist",
            ]
        );
        let f = AccessSet {
            path: "services.immich".into(),
            value: String::new(),
            op: "follow".into(),
        };
        assert_eq!(ops_for(&report(), &doc, &f).unwrap().len(), 7);
    }

    fn geo_op(op: &str, path: &str, value: &str) -> AccessSet {
        AccessSet {
            path: path.into(),
            value: value.into(),
            op: op.into(),
        }
    }

    fn add(path: &str, text: &str) -> AccessSet {
        geo_op("add", path, text)
    }

    fn set_value(ops: &[PatchOp]) -> Option<&Value> {
        match ops.first()? {
            PatchOp::Set { value, .. } => Some(value),
            PatchOp::Unset { .. } => None,
        }
    }

    #[test]
    fn geo_paths_are_the_five_lists() {
        assert!(matches!(
            field_of("access.defaultGeo.countryWhitelist"),
            Some(Field::Geo(0))
        ));
        assert!(matches!(
            field_of("services.immich.geo.ipBlacklist"),
            Some(Field::Geo(4))
        ));
        assert!(field_of("access.defaultGeo.cityBlacklist").is_none());
        assert!(field_of("services.immich.geo").is_none());
        assert!(field_of("services.bad/name.geo.ipBlacklist").is_none());
    }

    #[test]
    fn geo_adds_to_what_the_field_shows_and_unsets_what_equals_the_default() {
        let doc: DocumentMut = "[access.defaultGeo]\ncountryBlacklist = [\"RU\"]\n"
            .parse()
            .unwrap();
        let ops = ops_for(
            &report(),
            &doc,
            &add("services.immich.geo.countryBlacklist", "cn, kp"),
        )
        .unwrap();
        assert_eq!(set_value(&ops), Some(&json!(["CN", "KP", "RU"])));
        let ops = ops_for(
            &report(),
            &doc,
            &form("services.immich.geo.countryBlacklist", r#"["ru"]"#),
        )
        .unwrap();
        assert!(matches!(&ops[0], PatchOp::Unset { .. }));
        let ops = ops_for(
            &report(),
            &doc,
            &form("access.defaultGeo.countryBlacklist", "[]"),
        )
        .unwrap();
        assert!(
            matches!(&ops[0], PatchOp::Unset { path, .. } if path.join(".") == "access.defaultGeo.countryBlacklist")
        );
        let ops = ops_for(
            &report(),
            &doc,
            &add("access.defaultGeo.continentBlacklist", "as"),
        )
        .unwrap();
        assert_eq!(set_value(&ops), Some(&json!(["AS"])));
        let ops = ops_for(
            &report(),
            &doc,
            &form("services.gitea.geo.countryWhitelist", "[]"),
        )
        .unwrap();
        assert_eq!(set_value(&ops), Some(&json!([])));
        let ops = ops_for(
            &report(),
            &doc,
            &add("services.gitea.geo.countryWhitelist", "DE"),
        )
        .unwrap();
        assert_eq!(set_value(&ops), Some(&json!(["CH", "DE"])));
    }

    #[test]
    fn geo_remove_toggle_and_default_work_on_what_the_field_shows() {
        let doc: DocumentMut = "[access.defaultGeo]\ncountryBlacklist = [\"RU\"]\n\
            continentBlacklist = [\"AS\"]\n\
            [services.immich.geo]\ncountryBlacklist = [\"CN\", \"KP\", \"RU\"]\n"
            .parse()
            .unwrap();
        let r = report();
        let ops = |f: AccessSet| ops_for(&r, &doc, &f).unwrap();
        assert_eq!(
            set_value(&ops(geo_op(
                "remove",
                "services.immich.geo.countryBlacklist",
                "kp"
            ))),
            Some(&json!(["CN", "RU"]))
        );
        assert!(matches!(
            &ops(geo_op(
                "default",
                "services.immich.geo.countryBlacklist",
                ""
            ))[0],
            PatchOp::Unset { .. }
        ));
        assert_eq!(
            set_value(&ops(geo_op(
                "toggle",
                "services.immich.geo.continentBlacklist",
                "EU"
            ))),
            Some(&json!(["AS", "EU"]))
        );
        assert_eq!(
            set_value(&ops(geo_op(
                "toggle",
                "services.immich.geo.continentBlacklist",
                "AS"
            ))),
            Some(&json!([]))
        );
        assert!(matches!(
            &ops(geo_op(
                "toggle",
                "access.defaultGeo.continentBlacklist",
                "AS"
            ))[0],
            PatchOp::Unset { .. }
        ));
        let err = |f: AccessSet| ops_for(&r, &doc, &f).unwrap_err();
        assert!(err(geo_op(
            "toggle",
            "access.defaultGeo.continentBlacklist",
            "XX"
        ))
        .contains("continent"));
        assert!(
            err(geo_op("default", "services.gitea.geo.countryWhitelist", ""))
                .contains("chosen by the app")
        );
        assert!(
            err(geo_op("swap", "services.immich.geo.countryBlacklist", ""))
                .contains("Unknown change")
        );
    }

    #[test]
    fn geo_refuses_bad_entries_with_a_readable_reason() {
        let doc: DocumentMut = "[access.defaultGeo]\nipBlacklist = [\"198.51.100.0/24\"]\n"
            .parse()
            .unwrap();
        let r = report();
        let err = |f: AccessSet| ops_for(&r, &doc, &f).unwrap_err();
        assert!(
            err(add("access.defaultGeo.countryWhitelist", "Switzerland"))
                .contains("two-letter country code")
        );
        assert!(err(add("access.defaultGeo.continentBlacklist", "XX")).contains("continent"));
        assert!(err(add("access.defaultGeo.ipWhitelist", "10.0.0.0/40")).contains("IP address"));
        assert!(err(add("access.defaultGeo.ipWhitelist", "198.51.100.0/24"))
            .contains("Always block IPs"));
        assert!(
            err(add("services.immich.geo.ipWhitelist", "198.51.100.0/24"))
                .contains("Always block IPs")
        );
        assert!(
            err(form("access.defaultGeo.countryWhitelist", r#"["CHE"]"#)).contains("two-letter")
        );
        assert!(err(add("services.nobody.geo.ipWhitelist", "1.2.3.4")).contains("Unknown app"));
        assert!(err(add("services.immich.ingress", "local")).contains("Unknown change"));
    }

    #[test]
    fn geo_shows_the_default_until_the_app_sets_its_own() {
        let doc: DocumentMut = "[access.defaultGeo]\ncountryWhitelist = [\"CH\", \"DE\"]\n\
            [services.immich.geo]\nipBlacklist = [\"198.51.100.7\"]\n"
            .parse()
            .unwrap();
        let ctx = build(&report(), &doc);
        let geo = |name: &str| {
            ctx.apps
                .iter()
                .find(|a| a.name == name)
                .unwrap()
                .geo
                .as_ref()
                .unwrap()
        };
        assert_eq!(ctx.defaults.geo.summary, "Only CH, DE");
        assert_eq!(geo("immich").summary, "Only CH, DE · 1 IP rule");
        assert!(geo("immich").changed);
        let immich = ctx.apps.iter().find(|a| a.name == "immich").unwrap();
        assert!(immich.any_changed && immich.tags.contains("changed"));
        assert_eq!(geo("gitea").summary, "Only CH");
        assert!(!geo("gitea").changed);
    }

    #[test]
    fn page_renders_one_shared_geo_dialog_and_the_openers() {
        let hb = crate::commands::web::util::test_templates::handlebars();
        let doc: DocumentMut = "[access.defaultGeo]\ncountryBlacklist = [\"RU\"]\n"
            .parse()
            .unwrap();
        let mut ctx = build(&report(), &doc);
        let html = hb.render("access", &ctx).unwrap();
        assert!(html.contains("Visitors by country and IP"));
        assert!(html.contains("Blocks RU"));
        assert!(html.contains(r#"id="geo-open-default" data-neo-geo-open="default""#));
        assert!(html.contains(r#"id="geo-open-app-immich""#));
        assert!(html.contains(r#"data-neo-geo-open="app-gitea""#));
        assert!(!html.contains("<dialog"));
        ctx.geo_dialog = true;
        let html = hb.render("access", &ctx).unwrap();
        assert_eq!(html.matches("<dialog").count(), 1);
        assert!(html.contains(r#"<dialog id="access-geo-dialog""#));
        assert!(html.contains(r#"id="access-geo-body""#));
    }

    #[test]
    fn geo_dialog_renders_one_card_per_list() {
        let hb = crate::commands::web::util::test_templates::handlebars();
        let doc: DocumentMut = "[access.defaultGeo]\ncountryBlacklist = [\"RU\"]\n"
            .parse()
            .unwrap();
        let immich = into_geo(build(&report(), &doc), "app-immich").unwrap();
        let html = hb.render("access_geo", &json!({ "geo": immich })).unwrap();
        assert!(html.contains("Geo &amp; IP filter for Immich"));
        assert!(html.contains("the default for all apps: Blocks RU."));
        assert_eq!(html.matches("data-neo-geo-card").count(), 5);
        assert!(html.contains(r#"data-neo-geo-path="services.immich.geo.continentBlacklist""#));
        assert!(html.contains(r#"hx-sync="closest dialog:queue all""#));
        assert!(html.contains(r#"data-neo-geo-op="toggle" data-neo-geo-value="AS""#));
        assert!(html.contains(r#"data-neo-geo-op="remove" data-neo-geo-value="RU""#));
        assert!(html.contains(r#"id="geo-app-immich-ipWhitelist-input""#));
        assert!(html.contains(r#"id="geo-sum-app-immich""#));
        let gitea = into_geo(build(&report(), &doc), "app-gitea").unwrap();
        let html = hb.render("access_geo", &json!({ "geo": gitea })).unwrap();
        assert!(html.contains("set by app"));
        let html = hb
            .render("access_geo", &json!({ "error": "Unknown app" }))
            .unwrap();
        assert!(html.contains("Unknown app") && !html.contains("data-neo-geo-card"));
        assert!(into_geo(build(&report(), &doc), "app-nobody").is_err());
    }

    #[test]
    fn a_geo_write_returns_its_list_and_the_parts_that_follow_it() {
        let hb = crate::commands::web::util::test_templates::handlebars();
        let doc: DocumentMut = "[services.immich.geo]\ncountryWhitelist = [\"CH\"]\n"
            .parse()
            .unwrap();
        let mut geo = into_geo(build(&report(), &doc), "app-immich").unwrap();
        geo.fields[0].error = Some("not a two-letter country code".into());
        let field = serde_json::to_value(&geo.fields[0]).unwrap();
        let html = hb
            .render("access_geo_write", &json!({ "geo": geo, "field": field }))
            .unwrap();
        assert!(html.starts_with(r#"<div id="geo-app-immich-countryWhitelist""#));
        assert!(html.contains("Use default"));
        assert!(html.contains(
            r#"<p id="geo-app-immich-countryWhitelist-err" class="text-[11px] text-error" data-neo-geo-error role="alert" hx-swap-oob="true" >not a two-letter"#
        ));
        assert!(html.contains(r#"<p id="geo-note-app-immich""#));
        assert!(html.contains(r#"<span id="geo-sum-app-immich""#));
        assert!(html.contains(r#"<div id="geo-open-app-immich" class="flex items-center gap-1 min-w-0" hx-swap-oob="true">"#));
        assert_eq!(html.matches("hx-swap-oob").count(), 4);
        assert!(!html.contains("data-neo-geo-card"));
        assert_eq!(
            geo_key("access.defaultGeo.ipWhitelist").as_deref(),
            Some("default")
        );
        assert_eq!(
            geo_key("services.immich.geo.ipWhitelist").as_deref(),
            Some("app-immich")
        );
        assert_eq!(geo_key("services.immich.ingress"), None);
    }
}
