//! Clear service appdata: stop units → rm -rf → start what was running.
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::Duration;

use super::super::locks::{lock_attr, LockMode, Scope};
use super::super::types::{AppConfig, OptionPaneContext};
use super::super::util::{
    escape_attr, escape_html, proc, status_err, status_ok, status_pulling, status_slot_oob,
};
use super::control::refresh_units;
use super::quiesce::quiesce;
use crate::utils::locks::{LockGuard, LockSpec};

/// Disables the service's data buttons; the operation lock keeps two such jobs apart.
pub fn begin_clear_appdata(config: &AppConfig, service: &str) {
    config.clear_appdata_in_flight.begin(service);
}

const CLEAR_APPDATA_OUT_CLASSES: &str =
    "clear-appdata-out text-xs flex-shrink-0 max-w-full truncate";

pub fn clear_appdata_out_oob(service: &str, inner: &str, title: &str) -> String {
    status_slot_oob(
        "clear-appdata-out",
        service,
        CLEAR_APPDATA_OUT_CLASSES,
        inner,
        title,
    )
}

pub fn clear_appdata_btn_oob(service: &str, appdata: &str, busy: bool) -> String {
    let svc = escape_html(service);
    let path = escape_attr(appdata);
    if busy {
        return format!(
            r#"<button id="clear-appdata-btn-{svc}" class="btn btn-error btn-outline btn-sm btn-disabled shrink-0" disabled title="{path}" hx-swap-oob="true"><span class="loading loading-spinner loading-xs"></span> Clearing…</button>"#
        );
    }
    let confirm = escape_attr(&format!(
        "Stop all related units, permanently delete {appdata} and all contents, then restart only units that were running? This cannot be undone."
    ));
    let lk = lock_attr(&[
        (Scope::System, LockMode::Shared),
        (Scope::service(service), LockMode::Exclusive),
    ]);
    format!(
        r##"<button id="clear-appdata-btn-{svc}" class="btn btn-error btn-outline btn-sm shrink-0" title="Delete {path}" hx-post="/service/{svc}/clear-appdata"{lk} hx-swap="none" hx-confirm="{confirm}" hx-disabled-elt="this" hx-swap-oob="true">Clear appdata</button>"##
    )
}

pub fn pane_lock_spec(service: &str, pane: &OptionPaneContext) -> LockSpec {
    LockSpec::service_data(
        service,
        pane.units
            .iter()
            .map(|u| u.name.as_str())
            .chain(pane.group_unit.as_deref()),
    )
}

/// The pane and its appdata path, both from trusted flake evaluation (never the client).
pub async fn trusted_appdata(
    config: &AppConfig,
    service: &str,
) -> Result<(OptionPaneContext, String), String> {
    let pane = config.eval.pane(false, service).await;
    if let Some(err) = pane.eval_error.error.as_ref() {
        return Err(format!("eval failed: {err}"));
    }
    let appdata = match pane.appdata.as_ref() {
        Some(p) if !p.is_empty() => p.clone(),
        _ => return Err("no appdata path declared for this service".to_string()),
    };
    if !is_safe_appdata_path(&appdata, pane.appdata_root.as_deref()) {
        return Err(format!("refusing unsafe appdata path: {appdata}"));
    }
    Ok((pane, appdata))
}

/// Defense in depth: the path comes from trusted evaluation. At least three normal
/// components (which excludes /, /var/lib, /var/neo, …), never the AppData volume or a parent of it.
fn is_safe_appdata_path(path: &str, appdata_root: Option<&str>) -> bool {
    if path.is_empty() || path.contains('\0') || !path.starts_with('/') {
        return false;
    }
    let p = Path::new(path);
    if p.components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let depth = p
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    let path = path.trim_end_matches('/');
    depth >= 3
        && appdata_root.is_none_or(|root| {
            let root = root.trim_end_matches('/');
            root != path && !root.starts_with(&format!("{path}/"))
        })
}

async fn rm_rf_path(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Ok(());
    }
    proc::run_ok(proc::sudo().args(["rm", "-rf", "--", path]), "rm -rf")
        .await
        .map(|_| ())
}

/// A background job on one service's appdata (clear, snapshot restore): the
/// trusted path and the units it takes down, from the evaluated pane.
pub struct ServiceJob {
    pub service: String,
    pub appdata: String,
    pub units: Vec<String>,
    pub group_unit: Option<String>,
}

impl ServiceJob {
    pub fn new(service: &str, appdata: String, pane: &OptionPaneContext) -> Self {
        ServiceJob {
            service: service.to_string(),
            appdata,
            units: service_units(pane),
            group_unit: pane.group_unit.clone(),
        }
    }
}

pub fn service_units(pane: &OptionPaneContext) -> Vec<String> {
    pane.units.iter().map(|u| u.name.clone()).collect()
}

/// Holds and releases `lock`.
pub async fn run_clear_appdata(job: ServiceJob, mut lock: LockGuard, config: Arc<AppConfig>) {
    let result = clear_inner(&job, &mut lock, &config).await;
    drop(lock);
    let (inner, title) = match result {
        Ok(()) => status_ok("appdata cleared"),
        Err(e) => status_err(&e),
    };
    config.broadcast(clear_appdata_out_oob(&job.service, &inner, &title));
    config.broadcast(clear_appdata_btn_oob(&job.service, &job.appdata, false));
    config.clear_appdata_in_flight.end(&job.service);
    refresh_units(&job.units, &config).await;
}

async fn clear_inner(
    job: &ServiceJob,
    lock: &mut LockGuard,
    config: &Arc<AppConfig>,
) -> Result<(), String> {
    let push = |msg: &str| {
        let (inner, title) = status_pulling(msg);
        config.broadcast(clear_appdata_out_oob(&job.service, &inner, &title));
    };

    push("stopping units…");
    let quiesced = quiesce(
        &job.units,
        job.group_unit.as_deref(),
        Duration::from_secs(90),
        lock,
        config,
    )
    .await?;

    push("removing appdata…");
    let removed = rm_rf_path(&job.appdata).await;
    if removed.is_ok() && quiesced.will_start() {
        push("starting units…");
    }
    // Also after a failed delete, so previously-running services are not left down.
    quiesced.restart(lock, config).await;
    removed
}

#[cfg(test)]
mod tests {
    use super::is_safe_appdata_path;

    #[test]
    fn appdata_path_under_volume() {
        let root = "/var/neo/DATA/AppData";
        assert!(is_safe_appdata_path(
            "/var/neo/DATA/AppData/vaultwarden",
            Some(root)
        ));
        assert!(!is_safe_appdata_path(root, Some(root)));
        assert!(!is_safe_appdata_path(
            "/var/neo/DATA/AppData/../etc",
            Some(root)
        ));
        assert!(!is_safe_appdata_path("/", Some(root)));
        assert!(!is_safe_appdata_path("/var/lib", Some(root)));
        assert!(!is_safe_appdata_path("/var/neo", Some(root)));
        assert!(is_safe_appdata_path("/var/lib/example", Some(root)));
        assert!(!is_safe_appdata_path("/var/neo/DATA/AppData/", Some(root)));
        assert!(!is_safe_appdata_path("/var/neo/DATA", Some(root)));
        assert!(!is_safe_appdata_path(root, Some("/var/neo/DATA/AppData/")));
        assert!(is_safe_appdata_path("/var/neo/DATA/AppDataX", Some(root)));
    }

    #[test]
    fn appdata_path_outside_volume_deep() {
        assert!(is_safe_appdata_path("/var/lib/example", None));
        assert!(!is_safe_appdata_path("/var/lib", None));
        assert!(!is_safe_appdata_path("var/lib/example", None));
    }
}
