//! Restore of all Neo data (versioning tab). The swap runs at the next boot in the
//! initrd (`nix/modules/disko/zfs-restore.sh`): every service, the config repo and
//! this web UI live on that dataset. The web UI sets `neo:restore` on the pool and reboots.
use super::super::locks::{system_lock_attr, LockMode};
use super::super::power::{self, PowerAction};
use super::super::util::{escape_attr, escape_html};
use super::apps;
use super::render::{self, ManageCtx, BTN_SECONDARY};
use super::{
    create_snapshot, dataset_name_ok, find_snapshot, format_epoch_utc, get_property,
    inherit_property, list_filesystems, list_snapshots, now_epoch, now_ts, set_property,
    snapshot_action, snapshot_ref, SnapAction, Snapshot,
};
use crate::utils::generation::{
    current_generation_number, running_generation_number, GenerationTimeline,
};

const PROP_RESTORE: &str = "neo:restore";
const PROP_RESULT: &str = "neo:restore-result";
/// When the restored snapshot was taken: the banner after the restore offers to
/// return the apps to the versions that ran then (the image ledger is not part of the data).
const PROP_APPS_AT: &str = "neo:restore-apps-at";
const CARD_ID: &str = "versioning-zfs";
const MAX_ROWS: usize = 60;

/// Pool and data dataset, set on neo-web by the disko module when the initrd hook exists.
fn restore_target() -> Option<(String, String)> {
    let pool = std::env::var("NEO_ZFS_RESTORE_POOL").ok()?;
    let ds = std::env::var("NEO_ZFS_RESTORE_DATASET").ok()?;
    if pool.is_empty() || !dataset_name_ok(&pool) || !dataset_name_ok(&ds) {
        return None;
    }
    if !ds.starts_with(&format!("{pool}/")) {
        return None;
    }
    Some((pool, ds))
}

/// `<ds>.prev-YYYYMMDD-HHMMSS`: the state a restore replaced.
fn prev_suffix<'a>(live: &str, name: &'a str) -> Option<&'a str> {
    let ts = name.strip_prefix(live)?.strip_prefix(".prev-")?;
    let ok = ts.len() == 15
        && ts.as_bytes()[8] == b'-'
        && ts
            .char_indices()
            .all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() });
    ok.then_some(ts)
}

/// 20260928-101500 → 2026-09-28 10:15 UTC
fn ts_display(ts: &str) -> String {
    if ts.len() == 15 {
        format!(
            "{}-{}-{} {}:{} UTC",
            &ts[0..4],
            &ts[4..6],
            &ts[6..8],
            &ts[9..11],
            &ts[11..13]
        )
    } else {
        ts.to_string()
    }
}

struct Banner {
    tone: &'static str,
    html: String,
}

fn pending_banner(p: &str) -> Banner {
    let target = p
        .split('|')
        .nth(1)
        .and_then(|m| m.split('=').nth(1))
        .unwrap_or(p);
    Banner {
        tone: "alert-warning",
        html: format!(
            r##"<span>Restore to <span class="font-mono">{}</span> runs at the next boot.</span>
<span class="flex gap-1 ml-auto"><button type="button" class="btn btn-xs btn-error" hx-post="/versioning/zfs/reboot"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML" hx-confirm="Reboot the server now and restore all Neo data?">Reboot now</button>
<button type="button" class="btn btn-xs" hx-post="/versioning/zfs/cancel"{lk_sh} hx-target="#{CARD_ID}" hx-swap="outerHTML">Cancel</button></span>"##,
            escape_html(target),
            lk = system_lock_attr(LockMode::Exclusive),
            lk_sh = system_lock_attr(LockMode::Shared),
        ),
    }
}

fn result_banner(r: &str, apps_at: Option<i64>) -> Banner {
    let mut parts = r.splitn(3, '|');
    let status = parts.next().unwrap_or("");
    let ts = parts.next().unwrap_or("");
    let detail = parts.next().unwrap_or("");
    let (tone, head) = if status == "ok" {
        ("alert-success", "Last restore succeeded")
    } else {
        ("alert-error", "Last restore failed")
    };
    let apps_btn = apps_at
        .filter(|_| status == "ok")
        .map(|at| {
            let picks = apps::versions_at(&apps::ledger(), at, None);
            if picks.is_empty() {
                return String::new();
            }
            let when = format_epoch_utc(at);
            let names = apps::names(&picks);
            let confirm = format!(
                "Return {n} app(s) ({names}) to the versions they ran on {when}?\n\n\
                 • Their containers restart; versions no longer on disk are downloaded again.\n\
                 • Settings are not changed: the next automatic update moves them forward again.",
                n = picks.len(),
            );
            format!(
                r##"<button type="button" class="btn btn-xs btn-primary" hx-post="/versioning/zfs/apps"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML" hx-disabled-elt="this" hx-confirm="{c}" title="{t}">Return apps to the versions from {w}</button>"##,
                lk = system_lock_attr(LockMode::Shared),
                c = escape_attr(&confirm),
                t = escape_attr(&names),
                w = escape_html(&when),
            )
        })
        .unwrap_or_default();
    Banner {
        tone,
        html: format!(
            r##"<span>{head} ({when}): <span class="font-mono">{detail}</span></span>
<span class="flex gap-1 ml-auto">{apps_btn}<button type="button" class="btn btn-xs btn-ghost" hx-post="/versioning/zfs/dismiss"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML">Dismiss</button></span>"##,
            when = escape_html(&ts_display(ts)),
            detail = escape_html(detail),
            lk = system_lock_attr(LockMode::Shared),
        ),
    }
}

async fn pool_prop(pool: &str, prop: &str) -> Option<String> {
    get_property(pool, prop).await.ok().flatten()
}

async fn apps_at(pool: &str) -> Option<i64> {
    pool_prop(pool, PROP_APPS_AT)
        .await
        .and_then(|v| v.trim().parse::<i64>().ok())
}

pub async fn render_card(notice: Option<(&'static str, String)>) -> String {
    let Some((pool, live)) = restore_target() else {
        return format!(r#"<div id="{CARD_ID}" class="hidden"></div>"#);
    };

    let mut banners: Vec<Banner> = Vec::new();
    if let Some((tone, msg)) = notice {
        banners.push(Banner { tone, html: msg });
    }
    let pending = pool_prop(&pool, PROP_RESTORE).await;
    banners.extend(pending.as_deref().map(pending_banner));
    if let Some(r) = pool_prop(&pool, PROP_RESULT).await {
        banners.push(result_banner(&r, apps_at(&pool).await));
    }

    let (timeline, running_gen, boot_gen) = tokio::task::spawn_blocking(move || {
        (
            GenerationTimeline::load(),
            running_generation_number(),
            current_generation_number(),
        )
    })
    .await
    .unwrap_or_default();
    let mut html = format!(
        r##"<div id="{CARD_ID}" class="space-y-3">
<div class="flex flex-wrap items-center gap-2">
  <p class="text-xs sm:text-sm text-base-content/60 min-w-0 flex-1">Snapshots of all Neo data — every service's app data and the configuration — on <span class="font-mono">{live}</span>.</p>
  <span class="flex gap-1.5">
    <button type="button" class="{BTN_SECONDARY}" hx-get="/versioning/zfs" hx-target="#{CARD_ID}" hx-swap="outerHTML">Refresh</button>
    <button type="button" class="btn btn-sm btn-primary" hx-post="/versioning/zfs/snapshot"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML" hx-disabled-elt="this" title="zfs snapshot {live}@neo-data-…">Snapshot now</button>
  </span>
</div>
{how}"##,
        live = escape_html(&live),
        lk = system_lock_attr(LockMode::Shared),
        how = render::how_it_works(&[
            "The server <b>reboots</b> and swaps the data during boot; services are down until it is back.",
            &format!("<b>Files only:</b> the NixOS system is not part of the snapshot and boots its default generation{}. Activate afterwards to rebuild from the restored settings, or pick <i>Restore + boot gen</i> to also boot the generation that was running back then.", boot_gen.map(|g| format!(" ({g})")).unwrap_or_default()),
            "The replaced data is kept as <i>Before restore</i> below, so a restore can be undone.",
        ]),
    );

    if let (Some(run), Some(boot)) = (running_gen, boot_gen) {
        if run != boot {
            banners.push(Banner {
                tone: "alert-info",
                html: format!("<span>Running system generation {run}; the next boot starts generation {boot}.</span>"),
            });
        }
    }

    for b in &banners {
        html.push_str(&format!(
            r#"<div role="alert" class="alert alert-soft {} py-2 px-3 text-xs flex flex-wrap gap-2 items-center">{}</div>"#,
            b.tone, b.html
        ));
    }

    let ctx = RowCtx {
        live: &live,
        timeline: &timeline,
        running_gen,
        boot_gen,
        now: now_epoch(),
        busy: pending.is_some(),
    };
    html.push_str(&snapshot_tables(&pool, &ctx).await);
    html.push_str("</div>");
    html
}

/// The live dataset, then the states earlier restores replaced, newest first.
async fn snapshot_tables(pool: &str, ctx: &RowCtx<'_>) -> String {
    let live = ctx.live;
    let mut html = match list_snapshots(live, false).await {
        Err(e) => render::list_error(&e),
        Ok(list) => snapshot_table("Current data", live, &list, ctx),
    };
    let mut prevs: Vec<(String, String)> = list_filesystems(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|d| Some((prev_suffix(live, &d)?.to_string(), d)))
        .collect();
    prevs.sort_by(|a, b| b.cmp(a));
    for (ts, ds) in prevs {
        if let Ok(list) = list_snapshots(&ds, false).await {
            let title = format!("Before restore at {}", ts_display(&ts));
            html.push_str(&snapshot_table(&title, &ds, &list, ctx));
        }
    }
    html
}

struct RowCtx<'a> {
    live: &'a str,
    timeline: &'a GenerationTimeline,
    running_gen: Option<u64>,
    /// What a reboot starts without `+ boot gen`.
    boot_gen: Option<u64>,
    now: i64,
    busy: bool,
}

fn snapshot_table(title: &str, ds: &str, list: &[Snapshot], ctx: &RowCtx) -> String {
    let rows: Vec<String> = list
        .iter()
        .rev()
        .take(MAX_ROWS)
        .map(|s| data_row(s, ctx))
        .collect();
    render::snapshot_list(title, ds, ds == ctx.live, list.len(), &rows, MAX_ROWS)
}

fn data_row(s: &Snapshot, ctx: &RowCtx) -> String {
    let when = format_epoch_utc(s.creation);
    let gen = ctx.timeline.at(s.creation);

    let base_warning = format!(
        "RESTORE ALL NEO DATA to {full} ({when})?\n\n\
         • The server REBOOTS NOW. The swap happens during boot; every service is down until the boot finishes.\n\
         • {live} (appdata of ALL services, the configuration repo, …) is replaced: everything written after {when} is gone from the live data.\n\
         • The current state is kept as {live}.prev-… and listed here, so you can switch back.",
        full = s.full,
        live = ctx.live,
    );

    let query = render::snap_query(Some(&s.dataset), &s.name);
    let q = escape_attr(&query);
    let mut actions = String::new();
    if ctx.busy {
        actions.push_str(r#"<button type="button" class="btn btn-sm btn-disabled" disabled title="A restore is already scheduled">Restore</button>"#);
    } else {
        let data_only = format!(
            "{base_warning}\n• FILES ONLY: the system boots its default generation {cur}. Run Activate afterwards if the restored settings should be applied.",
            cur = ctx
                .boot_gen
                .map(|g| g.to_string())
                .unwrap_or_else(|| "(current)".into()),
        );
        actions.push_str(&format!(
            r##"<button type="button" class="{BTN_SECONDARY}" hx-post="/versioning/zfs/restore?{q}"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML" hx-disabled-elt="this" hx-confirm="{c}" title="Restore data only; boot the default system generation">Restore</button>"##,
            c = escape_attr(&data_only),
            lk = system_lock_attr(LockMode::Exclusive),
        ));
        if let Some(g) = gen.filter(|g| Some(*g) != ctx.boot_gen) {
            let with_gen = format!(
                "{base_warning}\n• The boot default is set to system generation {g} (running when the snapshot was taken) before the reboot."
            );
            actions.push_str(&format!(
                r##"<button type="button" class="{BTN_SECONDARY}" hx-post="/versioning/zfs/restore?{q}&gen={g}"{lk} hx-target="#{CARD_ID}" hx-swap="outerHTML" hx-disabled-elt="this" hx-confirm="{c}" title="Restore data and boot system generation {g}">Restore + boot gen {g}</button>"##,
                c = escape_attr(&with_gen),
                lk = system_lock_attr(LockMode::Exclusive),
            ));
        }
    }

    let gen_cell = match gen {
        // No system profile (dev VM, non-NixOS): nothing to match against.
        _ if ctx.timeline.is_empty() => String::new(),
        Some(g) if Some(g) == ctx.running_gen => {
            format!(" · generation {g} <span class=\"opacity-60\">(running)</span>")
        }
        Some(g) => format!(" · generation {g}"),
        None => r#" · <span title="The system running at that time has no surviving generation">generation ?</span>"#.to_string(),
    };

    actions.push_str(&render::manage_actions(s, &query, &manage_ctx(ctx.busy)));
    render::snapshot_row(s, ctx.now, &gen_cell, &actions, false)
}

fn manage_ctx(busy: bool) -> ManageCtx<'static> {
    ManageCtx {
        base: "/versioning/zfs",
        hx: MANAGE_HX,
        busy,
    }
}

const MANAGE_HX: &str = r##"hx-target="#versioning-zfs" hx-swap="outerHTML""##;

/// Only snapshots of the Neo data dataset and of the states earlier restores
/// replaced (`<ds>.prev-…`) can be managed from the versioning tab.
fn managed_dataset(live: &str, ds: &str) -> bool {
    ds == live || prev_suffix(live, ds).is_some()
}

pub async fn blocked_card(msg: &str) -> String {
    render_card(err_notice(msg)).await
}

pub async fn manage(ds: &str, snap: &str, action: SnapAction) -> String {
    let Some((_, live)) = restore_target() else {
        return render_card(err_notice(
            "ZFS data snapshots are not available on this machine",
        ))
        .await;
    };
    if !managed_dataset(&live, ds) {
        return render_card(err_notice("snapshot is not of the Neo data dataset")).await;
    }
    let notice = match snapshot_action(ds, snap, action).await {
        Ok(msg) => ok_notice(&msg),
        Err(e) => err_notice(&e),
    };
    render_card(notice).await
}

/// Empty when not found.
pub async fn comment_editor(ds: &str, snap: &str) -> String {
    let Some((_, live)) = restore_target() else {
        return String::new();
    };
    if !managed_dataset(&live, ds) || snapshot_ref(ds, snap).is_err() {
        return String::new();
    }
    match find_snapshot(ds, snap).await {
        Ok(Some(s)) => {
            render::comment_form(&s, &render::snap_query(Some(ds), snap), &manage_ctx(false))
        }
        _ => String::new(),
    }
}

fn ok_notice(msg: &str) -> Option<(&'static str, String)> {
    Some(("alert-success", escape_html(msg)))
}

fn err_notice(msg: &str) -> Option<(&'static str, String)> {
    Some(("alert-error", escape_html(msg)))
}

pub async fn snapshot_now() -> String {
    let Some((_, live)) = restore_target() else {
        return render_card(None).await;
    };
    let name = format!("neo-data-{}", now_ts());
    let notice = match create_snapshot(&live, &name).await {
        Ok(full) => ok_notice(&format!("created {full}")),
        Err(e) => err_notice(&e),
    };
    render_card(notice).await
}

pub async fn cancel() -> String {
    let notice = match restore_target() {
        Some((pool, _)) => match inherit_property(&pool, PROP_RESTORE).await {
            Ok(()) => {
                let _ = inherit_property(&pool, PROP_APPS_AT).await;
                ok_notice("scheduled restore cancelled")
            }
            Err(e) => err_notice(&e),
        },
        None => None,
    };
    render_card(notice).await
}

pub async fn dismiss() -> String {
    if let Some((pool, _)) = restore_target() {
        let _ = inherit_property(&pool, PROP_RESULT).await;
        let _ = inherit_property(&pool, PROP_APPS_AT).await;
    }
    render_card(None).await
}

/// Every app back to the version that ran when the restored snapshot was taken.
pub async fn return_apps() -> String {
    let Some((pool, _)) = restore_target() else {
        return render_card(None).await;
    };
    let Some(at) = apps_at(&pool).await else {
        return render_card(err_notice("no restore to match app versions to")).await;
    };
    let notice = match apps::rollback(at, None, true).await {
        Ok(_) => {
            let _ = inherit_property(&pool, PROP_APPS_AT).await;
            ok_notice(&format!(
                "apps returned to the versions from {}; the next automatic update moves them forward again",
                format_epoch_utc(at)
            ))
        }
        Err(e) => err_notice(&format!("returning apps failed: {e}")),
    };
    render_card(notice).await
}

pub async fn restore_scheduled() -> bool {
    match restore_target() {
        Some((pool, _)) => pool_prop(&pool, PROP_RESTORE).await.is_some(),
        None => false,
    }
}

fn rebooting_card(msg: &str) -> String {
    power::await_boot_div(
        &format!(
            r#" id="{CARD_ID}" class="rounded-box border border-base-300 bg-base-100 p-4 space-y-2""#
        ),
        msg,
        r#"<p class="text-xs opacity-70">This page reloads once the server is back. Check the result banner in this tab afterwards.</p>"#,
    )
}

pub async fn reboot_now() -> String {
    let Some((pool, _)) = restore_target() else {
        return render_card(None).await;
    };
    if pool_prop(&pool, PROP_RESTORE).await.is_none() {
        return render_card(err_notice("no restore is scheduled")).await;
    }
    power::schedule(PowerAction::Reboot);
    rebooting_card("Rebooting to restore Neo data…")
}

/// Optionally switch the boot generation, schedule the swap, reboot.
pub async fn restore(ds: &str, snap: &str, gen: Option<u64>) -> String {
    let Some((pool, live)) = restore_target() else {
        return render_card(err_notice("data restore is not available on this machine")).await;
    };
    if snapshot_ref(ds, snap).is_err() {
        return render_card(err_notice("invalid snapshot")).await;
    }
    if !managed_dataset(&live, ds) {
        return render_card(err_notice("snapshot is not of the Neo data dataset")).await;
    }
    if pool_prop(&pool, PROP_RESTORE).await.is_some() {
        return render_card(err_notice("a restore is already scheduled")).await;
    }
    let taken = match find_snapshot(ds, snap).await {
        Ok(Some(s)) => s.creation,
        Ok(None) => return render_card(err_notice(&format!("{ds}@{snap} not found"))).await,
        Err(e) => return render_card(err_notice(&e)).await,
    };

    if let Some(n) = gen {
        if let Err(e) = power::set_boot_generation(n).await {
            return render_card(err_notice(&format!(
                "setting boot generation {n} failed, nothing scheduled: {e}"
            )))
            .await;
        }
    }

    let value = format!("{}|{}={}@{}", now_ts(), live, ds, snap);
    if let Err(e) = set_property(&pool, PROP_RESTORE, &value).await {
        return render_card(err_notice(&format!("scheduling failed: {e}"))).await;
    }
    // A stale result would read like the outcome of this restore.
    let _ = inherit_property(&pool, PROP_RESULT).await;
    let _ = set_property(&pool, PROP_APPS_AT, &taken.to_string()).await;

    power::schedule(PowerAction::Reboot);
    let gen_msg = gen
        .map(|g| format!(" and booting generation {g}"))
        .unwrap_or_default();
    rebooting_card(&format!(
        "Rebooting to restore Neo data to {ds}@{snap}{gen_msg}…"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prev_dataset_names() {
        assert_eq!(
            prev_suffix("zroot/neo", "zroot/neo.prev-20260928-101500"),
            Some("20260928-101500")
        );
        assert_eq!(prev_suffix("zroot/neo", "zroot/neo"), None);
        assert_eq!(prev_suffix("zroot/neo", "zroot/neo.prev-2026"), None);
        assert_eq!(
            prev_suffix("zroot/neo", "zroot/neox.prev-20260928-101500"),
            None
        );
    }

    #[test]
    fn managed_datasets() {
        assert!(managed_dataset("zroot/neo", "zroot/neo"));
        assert!(managed_dataset(
            "zroot/neo",
            "zroot/neo.prev-20260928-101500"
        ));
        assert!(!managed_dataset("zroot/neo", "zroot"));
        assert!(!managed_dataset("zroot/neo", "zroot/root"));
        assert!(!managed_dataset("zroot/neo", "zroot/neo/child"));
        assert!(!managed_dataset("zroot/neo", "zroot/neo.prev-x"));
    }

    #[test]
    fn ts_format() {
        assert_eq!(ts_display("20260928-101500"), "2026-09-28 10:15 UTC");
    }
}
