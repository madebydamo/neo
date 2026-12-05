use std::path::Path;
use std::sync::Arc;

use rocket::response::content::RawHtml;
use rocket::{get, post, State};

use crate::commands::web::action_bar::action_bar_dynamic_element;
use crate::commands::web::diff::{render_changes, RenderOptions};
use crate::commands::web::git::{collect_changes, lock_updates, settings_semantic, DiffRange};
use crate::commands::web::locks::{system_lock_attr, try_lock, Blocked, LockMode};
use crate::commands::web::settings::discard_pending_changes;
use crate::commands::web::trigger::{trigger_activation, trigger_update};
use crate::commands::web::types::AppConfig;
use crate::commands::web::util::{alert_html, proc, AlertKind};
use crate::utils::locks::{LockSpec, OpInfo};

#[get("/changes/action-bar")]
pub async fn changes_action_bar(config: &State<Arc<AppConfig>>) -> RawHtml<String> {
    let cfg = Arc::clone(config);
    RawHtml(
        proc::blocking(move || action_bar_dynamic_element(&cfg, false))
            .await
            .unwrap_or_default(),
    )
}

const ALL_APPLIED: &str = r#"<div class="flex flex-col items-center text-center gap-2 py-8"><span class="w-10 h-10 rounded-full bg-success/15 text-success flex items-center justify-center"><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" class="w-5 h-5" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg></span><div class="font-semibold text-sm">Everything is applied</div><div class="text-xs text-base-content/60">No pending changes in the working tree.</div></div>"#;

fn changes_actions_row() -> String {
    let lk = system_lock_attr(LockMode::Exclusive);
    format!(
        r##"<div class="mt-4 flex flex-nowrap items-center justify-end gap-2" data-dialog-actions>
  <button type="button" hx-post="/changes/revert" hx-target="#changes-body" hx-swap="innerHTML" class="btn btn-sm btn-ghost" hx-confirm="Discard all uncommitted changes and return to the last committed configuration?">Discard changes</button>
  <button type="button" hx-post="/changes/apply"{lk} hx-target="#changes-body" hx-swap="innerHTML" hx-confirm="Run full activation (write-flake + nixos-rebuild)? This can take several minutes." class="btn btn-sm btn-primary">Activate now</button>
</div>"##
    )
}

/// Pending changes against the last activation (`HEAD`), untracked files included.
#[get("/changes/summary")]
pub async fn changes_summary(config: &State<Arc<AppConfig>>) -> RawHtml<String> {
    let dir = config.config_dir();
    match proc::blocking(move || summary_html(&dir)).await {
        Ok(html) => html,
        Err(e) => RawHtml(alert_html(AlertKind::Error, &e)),
    }
}

fn summary_html(dir: &Path) -> RawHtml<String> {
    let set = match collect_changes(dir, DiffRange::Worktree) {
        Ok(set) => set,
        Err(e) => {
            return RawHtml(format!(
                "{}{}",
                alert_html(
                    AlertKind::Error,
                    &format!("Could not read pending changes: {e:#}")
                ),
                changes_actions_row()
            ))
        }
    };
    if set.is_empty() {
        return RawHtml(ALL_APPLIED.to_string());
    }
    let semantic = settings_semantic(dir, &set, DiffRange::Worktree);
    let inputs = lock_updates(dir, &set, DiffRange::Worktree);
    let html = render_changes(
        &set,
        &RenderOptions {
            subtitle: Some(
                "Saved but not yet activated. Activate to apply, or discard to return to the last applied state.",
            ),
            semantic: semantic.as_ref(),
            inputs: &inputs,
        },
    );
    RawHtml(format!("{html}{}", changes_actions_row()))
}

/// Not while an activation / update commits or rewrites the config repo.
async fn discard_response(config: &Arc<AppConfig>) -> Result<RawHtml<String>, Blocked> {
    let _lock = try_lock(
        &LockSpec::system_shared(),
        OpInfo::new("settings", "Discarding changes"),
    )?;
    let cfg = Arc::clone(config);
    let discarded = proc::blocking_try(move || discard_pending_changes(&cfg)).await;
    Ok(RawHtml(match discarded {
        Ok(()) => alert_html(
            AlertKind::Success,
            "Pending changes discarded — back to the last committed configuration.",
        ),
        Err(e) => alert_html(AlertKind::Error, &format!("Discard failed: {e}")),
    }))
}

#[post("/changes/revert")]
pub async fn revert_settings(config: &State<Arc<AppConfig>>) -> Result<RawHtml<String>, Blocked> {
    discard_response(config).await
}

#[post("/actions/reset")]
pub async fn actions_reset(config: &State<Arc<AppConfig>>) -> Result<RawHtml<String>, Blocked> {
    discard_response(config).await
}

#[post("/changes/apply")]
pub async fn apply_settings() -> Result<RawHtml<String>, Blocked> {
    proc::blocking(trigger_activation).await.map_err(Blocked)?
}

#[post("/actions/activate")]
pub async fn actions_activate() -> Result<RawHtml<String>, Blocked> {
    apply_settings().await
}

#[post("/flake/update")]
pub async fn flake_update() -> Result<RawHtml<String>, Blocked> {
    proc::blocking(trigger_update).await.map_err(Blocked)?
}
