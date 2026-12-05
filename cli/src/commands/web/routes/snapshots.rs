//! ZFS snapshot routes: per-service appdata (option pane) and all Neo data (versioning tab).
use std::sync::Arc;

use rocket::form::Form;
use rocket::request::FromParam;
use rocket::response::content::RawHtml;
use rocket::{get, post, FromForm, State};

use crate::commands::web::locks::{try_lock, try_system_change, Blocked};
use crate::commands::web::power::hold_until_down;
use crate::commands::web::types::AppConfig;
use crate::commands::web::units::{
    begin_clear_appdata, pane_lock_spec, service_units, trusted_appdata, ServiceJob,
};
use crate::commands::web::util::{escape_html, status_err, status_ok, status_pulling, ServiceName};
use crate::commands::web::zfs::service as service_zfs;
use crate::commands::web::zfs::service::{
    locate_appdata, manual_snapshot_name, render_service_snapshots, run_restore, snapshot_out_oob,
};
use crate::commands::web::zfs::{create_snapshot, data, snapshot_name_ok, SnapAction};
use crate::utils::locks::{LockGuard, LockSpec, OpInfo};

/// `delete`, `pin` or `unpin` in a row action's URL.
pub struct SnapVerb(SnapAction);

impl<'a> FromParam<'a> for SnapVerb {
    type Error = &'a str;

    fn from_param(param: &'a str) -> Result<Self, Self::Error> {
        match param {
            "delete" => Ok(SnapVerb(SnapAction::Delete)),
            "pin" => Ok(SnapVerb(SnapAction::Pin)),
            "unpin" => Ok(SnapVerb(SnapAction::Unpin)),
            _ => Err(param),
        }
    }
}

fn out_err(service: &str, msg: &str) -> RawHtml<String> {
    let (inner, title) = status_err(msg);
    RawHtml(snapshot_out_oob(service, &inner, &title))
}

/// The re-rendered card (OOB) plus the status slot.
async fn card_with_status(
    service: &str,
    appdata: &str,
    units: &[String],
    config: &AppConfig,
    (inner, title): (String, String),
) -> RawHtml<String> {
    let busy = config.clear_appdata_in_flight.contains(service);
    let card = render_service_snapshots(service, appdata, units, busy, true).await;
    RawHtml(format!(
        "{card}{}",
        snapshot_out_oob(service, &inner, &title)
    ))
}

#[get("/service/<service>/snapshots")]
pub async fn service_snapshots(
    service: ServiceName<'_>,
    config: &State<Arc<AppConfig>>,
) -> RawHtml<String> {
    let service = service.as_str();
    match trusted_appdata(config, service).await {
        Ok((pane, appdata)) => {
            let busy = config.clear_appdata_in_flight.contains(service);
            let units = service_units(&pane);
            RawHtml(render_service_snapshots(service, &appdata, &units, busy, false).await)
        }
        Err(e) => RawHtml(format!(
            r#"<div id="snapshots-{}" class="text-[10px] text-error mb-2">{}</div>"#,
            escape_html(service),
            escape_html(&e)
        )),
    }
}

#[post("/service/<service>/snapshots/create")]
pub async fn service_snapshot_create(
    service: ServiceName<'_>,
    config: &State<Arc<AppConfig>>,
) -> Result<RawHtml<String>, Blocked> {
    let service = service.as_str();
    let (pane, appdata) = match trusted_appdata(config, service).await {
        Ok(v) => v,
        Err(e) => return Ok(out_err(service, &e)),
    };
    let Some(loc) = locate_appdata(&appdata) else {
        return Ok(out_err(service, "appdata is not on a ZFS dataset"));
    };
    // Shared: never a snapshot of half-restored / half-cleared data.
    let _lock = try_lock(
        &LockSpec::service_shared(service),
        OpInfo::new("snapshot", format!("Snapshot of {service}")),
    )?;
    Ok(
        match create_snapshot(&loc.mount.dataset, &manual_snapshot_name(service)).await {
            Ok(full) => {
                let status = status_ok(&format!("created {full}"));
                card_with_status(service, &appdata, &service_units(&pane), config, status).await
            }
            Err(e) => out_err(service, &e),
        },
    )
}

/// `apps`: also return the app to the image versions it ran then.
#[post("/service/<service>/snapshots/restore?<snap>&<apps>")]
pub async fn service_snapshot_restore(
    service: ServiceName<'_>,
    snap: &str,
    apps: Option<bool>,
    config: &State<Arc<AppConfig>>,
) -> Result<RawHtml<String>, Blocked> {
    let service = service.as_str();
    if !snapshot_name_ok(snap) {
        return Ok(out_err(service, "invalid snapshot name"));
    }
    let (pane, appdata) = match trusted_appdata(config, service).await {
        Ok(v) => v,
        Err(e) => return Ok(out_err(service, &e)),
    };
    // Exclusive on the service and all its units, system shared: no unit control,
    // pull, clear, other restore, activation, update or generation switch meanwhile.
    let lock = try_lock(
        &pane_lock_spec(service, &pane),
        OpInfo::new("restore", format!("Snapshot restore of {service}")),
    )?;
    begin_clear_appdata(config, service);

    let job = ServiceJob::new(service, appdata.clone(), &pane);
    let card = render_service_snapshots(service, &appdata, &job.units, true, true).await;
    let (inner, title) = status_pulling("starting restore…");
    let out = snapshot_out_oob(service, &inner, &title);
    let html = config.broadcast_all(&[&card, &out]);

    tokio::spawn(run_restore(
        job,
        snap.to_string(),
        apps.unwrap_or(false),
        lock,
        Arc::clone(config),
    ));
    Ok(html)
}

/// Empty clears the comment.
#[derive(FromForm)]
pub struct CommentForm {
    comment: String,
}

async fn service_manage(
    service: &str,
    snap: &str,
    action: SnapAction,
    config: &State<Arc<AppConfig>>,
) -> RawHtml<String> {
    if !snapshot_name_ok(snap) {
        return out_err(service, "invalid snapshot name");
    }
    let (pane, appdata) = match trusted_appdata(config, service).await {
        Ok(v) => v,
        Err(e) => return out_err(service, &e),
    };
    // Shared, like create: refused while a restore or clear holds the service.
    let _lock = match try_lock(
        &LockSpec::service_shared(service),
        OpInfo::new("snapshot", format!("Snapshot change of {service}")),
    ) {
        Ok(l) => l,
        Err(Blocked(msg)) => return out_err(service, &msg),
    };
    let status = match service_zfs::manage(&appdata, snap, action).await {
        Ok(msg) => status_ok(&msg),
        Err(e) => status_err(&e),
    };
    card_with_status(service, &appdata, &service_units(&pane), config, status).await
}

// Ranked after the static create / restore / comment routes.
#[post("/service/<service>/snapshots/<verb>?<snap>", rank = 2)]
pub async fn service_snapshot_verb(
    service: ServiceName<'_>,
    verb: SnapVerb,
    snap: &str,
    config: &State<Arc<AppConfig>>,
) -> RawHtml<String> {
    service_manage(service.as_str(), snap, verb.0, config).await
}

#[get("/service/<service>/snapshots/comment?<snap>")]
pub async fn service_snapshot_comment_form(
    service: ServiceName<'_>,
    snap: &str,
    config: &State<Arc<AppConfig>>,
) -> RawHtml<String> {
    let service = service.as_str();
    if !snapshot_name_ok(snap) {
        return RawHtml(String::new());
    }
    match trusted_appdata(config, service).await {
        Ok((_, appdata)) => RawHtml(service_zfs::comment_editor(service, &appdata, snap).await),
        Err(_) => RawHtml(String::new()),
    }
}

#[post("/service/<service>/snapshots/comment?<snap>", data = "<form>")]
pub async fn service_snapshot_comment(
    service: ServiceName<'_>,
    snap: &str,
    form: Form<CommentForm>,
    config: &State<Arc<AppConfig>>,
) -> RawHtml<String> {
    let service = service.as_str();
    let comment = form.into_inner().comment;
    service_manage(service, snap, SnapAction::Comment(comment), config).await
}

#[get("/versioning/zfs")]
pub async fn versioning_zfs() -> RawHtml<String> {
    RawHtml(data::render_card(None).await)
}

/// System shared: a data restore waiting for its reboot (system exclusive) refuses
/// these, shown on the card they target.
async fn try_data_lock(label: &str) -> Result<LockGuard, RawHtml<String>> {
    match try_lock(&LockSpec::system_shared(), OpInfo::new("snapshot", label)) {
        Ok(lock) => Ok(lock),
        Err(Blocked(msg)) => Err(RawHtml(data::blocked_card(&msg).await)),
    }
}

#[post("/versioning/zfs/snapshot")]
pub async fn versioning_zfs_snapshot() -> RawHtml<String> {
    let _lock = match try_data_lock("Data snapshot").await {
        Ok(l) => l,
        Err(card) => return card,
    };
    RawHtml(data::snapshot_now().await)
}

/// Data restore = reboot: nothing else may be running. Kept until the reboot.
fn data_restore_lock() -> Result<LockGuard, Blocked> {
    try_system_change(OpInfo::new("data-restore", "Data restore (reboot)"))
}

async fn hold_until_reboot(lock: LockGuard) {
    if data::restore_scheduled().await {
        hold_until_down(lock);
    }
}

#[post("/versioning/zfs/restore?<ds>&<snap>&<gen>")]
pub async fn versioning_zfs_restore(
    ds: &str,
    snap: &str,
    gen: Option<u64>,
) -> Result<RawHtml<String>, Blocked> {
    let lock = data_restore_lock()?;
    let html = data::restore(ds, snap, gen).await;
    hold_until_reboot(lock).await;
    Ok(RawHtml(html))
}

#[post("/versioning/zfs/reboot")]
pub async fn versioning_zfs_reboot() -> Result<RawHtml<String>, Blocked> {
    let lock = data_restore_lock()?;
    let html = data::reboot_now().await;
    hold_until_reboot(lock).await;
    Ok(RawHtml(html))
}

#[post("/versioning/zfs/cancel")]
pub async fn versioning_zfs_cancel() -> RawHtml<String> {
    let _lock = match try_data_lock("Cancel data restore").await {
        Ok(l) => l,
        Err(card) => return card,
    };
    RawHtml(data::cancel().await)
}

#[post("/versioning/zfs/dismiss")]
pub async fn versioning_zfs_dismiss() -> RawHtml<String> {
    let _lock = match try_data_lock("Dismiss restore result").await {
        Ok(l) => l,
        Err(card) => return card,
    };
    RawHtml(data::dismiss().await)
}

#[post("/versioning/zfs/apps")]
pub async fn versioning_zfs_apps() -> RawHtml<String> {
    let _lock = match try_data_lock("Return apps to earlier versions").await {
        Ok(l) => l,
        Err(card) => return card,
    };
    RawHtml(data::return_apps().await)
}

async fn data_manage(ds: &str, snap: &str, action: SnapAction) -> String {
    let _lock = match try_data_lock("Data snapshot change").await {
        Ok(l) => l,
        Err(card) => return card.0,
    };
    data::manage(ds, snap, action).await
}

// Ranked after the static snapshot / restore / … routes.
#[post("/versioning/zfs/<verb>?<ds>&<snap>", rank = 2)]
pub async fn versioning_zfs_verb(verb: SnapVerb, ds: &str, snap: &str) -> RawHtml<String> {
    RawHtml(data_manage(ds, snap, verb.0).await)
}

#[get("/versioning/zfs/comment?<ds>&<snap>")]
pub async fn versioning_zfs_comment_form(ds: &str, snap: &str) -> RawHtml<String> {
    RawHtml(data::comment_editor(ds, snap).await)
}

#[post("/versioning/zfs/comment?<ds>&<snap>", data = "<form>")]
pub async fn versioning_zfs_comment(
    ds: &str,
    snap: &str,
    form: Form<CommentForm>,
) -> RawHtml<String> {
    let comment = form.into_inner().comment;
    RawHtml(data_manage(ds, snap, SnapAction::Comment(comment)).await)
}
