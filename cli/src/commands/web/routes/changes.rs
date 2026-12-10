use std::path::Path;
use std::sync::Arc;

use rocket::response::content::RawHtml;
use rocket::serde::json::Json;
use rocket::{get, post, Responder, State};

use crate::commands::update::flake_input_name_ok;
use crate::commands::web::action_bar::action_bar_dynamic_element;
use crate::commands::web::diff::flake_lock::{locked_inputs, LockedInput};
use crate::commands::web::diff::{render_changes, RenderOptions};
use crate::commands::web::git::{collect_changes, lock_updates, settings_semantic, DiffRange};
use crate::commands::web::locks::{system_lock_attr, try_lock, Blocked, LockMode};
use crate::commands::web::settings::discard_pending_changes;
use crate::commands::web::trigger::{
    trigger_activation_with_options, trigger_update, trigger_update_with_options,
    UpdateTriggerOptions,
};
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
    let lk_sh = system_lock_attr(LockMode::Shared);
    format!(
        r##"<div class="mt-4 flex flex-nowrap items-center justify-end gap-2" data-dialog-actions>
  <button type="button" hx-post="/changes/revert"{lk_sh} hx-target="#changes-body" hx-swap="innerHTML" class="btn btn-sm btn-ghost" hx-confirm="Discard all pending changes and go back to the last applied settings?">Discard changes</button>
  <button type="button" hx-post="/changes/apply"{lk} hx-target="#changes-body" hx-swap="innerHTML" hx-confirm="Build and activate your current settings?&#10;&#10;This can take several minutes." class="btn btn-sm btn-primary">Activate now</button>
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
#[post("/changes/revert")]
pub async fn revert_settings(config: &State<Arc<AppConfig>>) -> Result<RawHtml<String>, Blocked> {
    let _lock = try_lock(
        &LockSpec::system_shared(),
        OpInfo::new("settings", "Discarding changes"),
    )?;
    let cfg = Arc::clone(config.inner());
    let discarded = proc::blocking_try(move || discard_pending_changes(&cfg)).await;
    Ok(RawHtml(match discarded {
        Ok(()) => alert_html(
            AlertKind::Success,
            "Pending changes discarded — back to the last committed configuration.",
        ),
        Err(e) => alert_html(AlertKind::Error, &format!("Discard failed: {e}")),
    }))
}

#[post("/changes/apply?<skip_cert_check>")]
pub async fn apply_settings(skip_cert_check: Option<bool>) -> Result<RawHtml<String>, Blocked> {
    let skip = skip_cert_check.unwrap_or(false);
    proc::blocking(move || trigger_activation_with_options(skip))
        .await
        .map_err(Blocked)?
}

#[derive(serde::Serialize)]
pub struct FlakeInputsResponse {
    pub inputs: Vec<LockedInput>,
}

/// Current direct root inputs from `flake.lock` for the web Update dialog.
#[get("/flake/inputs")]
pub async fn flake_inputs(config: &State<Arc<AppConfig>>) -> Json<FlakeInputsResponse> {
    let lock_path = config.config_dir().join("flake.lock");
    let inputs = proc::blocking(move || {
        std::fs::read_to_string(&lock_path)
            .map(|raw| locked_inputs(&raw))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    Json(FlakeInputsResponse { inputs })
}

#[derive(serde::Deserialize)]
pub struct FlakeUpdateRequest {
    #[serde(default)]
    pub inputs: Vec<String>,
    /// True when updating all inputs (all checked, or no lockfile yet).
    #[serde(default)]
    pub all_inputs: bool,
    #[serde(default)]
    pub activate: bool,
}

#[derive(Responder)]
pub enum FlakeUpdateResponse {
    Ok(RawHtml<String>),
    Blocked(Blocked),
    #[response(status = 400)]
    BadRequest(String),
}

fn parse_update_request(req: FlakeUpdateRequest) -> Result<UpdateTriggerOptions, String> {
    if req.all_inputs {
        return Ok(UpdateTriggerOptions {
            inputs: Vec::new(),
            activate: req.activate,
        });
    }
    if req.inputs.is_empty() {
        return Err("Select at least one flake input to update.".to_string());
    }
    let mut inputs = Vec::with_capacity(req.inputs.len());
    for raw in req.inputs {
        let name = raw.trim();
        if !flake_input_name_ok(name) {
            return Err(format!("Invalid flake input name: {raw}"));
        }
        if !inputs.iter().any(|existing| existing == name) {
            inputs.push(name.to_string());
        }
    }
    Ok(UpdateTriggerOptions {
        inputs,
        activate: req.activate,
    })
}

#[post("/flake/update", format = "json", data = "<req>")]
pub async fn flake_update_json(req: Json<FlakeUpdateRequest>) -> FlakeUpdateResponse {
    let opts = match parse_update_request(req.into_inner()) {
        Ok(opts) => opts,
        Err(msg) => return FlakeUpdateResponse::BadRequest(msg),
    };
    match proc::blocking(move || trigger_update_with_options(&opts)).await {
        Ok(Ok(html)) => FlakeUpdateResponse::Ok(html),
        Ok(Err(blocked)) => FlakeUpdateResponse::Blocked(blocked),
        Err(msg) => FlakeUpdateResponse::Blocked(Blocked(msg)),
    }
}

#[post("/flake/update", rank = 2)]
pub async fn flake_update() -> Result<RawHtml<String>, Blocked> {
    proc::blocking(trigger_update).await.map_err(Blocked)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_update_request_handles_all_subset_and_invalid() {
        let all = parse_update_request(FlakeUpdateRequest {
            inputs: vec!["neo".into()],
            all_inputs: true,
            activate: true,
        })
        .unwrap();
        assert!(all.inputs.is_empty());
        assert!(all.activate);

        let sub = parse_update_request(FlakeUpdateRequest {
            inputs: vec!["neo".into(), "plugin-a".into(), "neo".into()],
            all_inputs: false,
            activate: false,
        })
        .unwrap();
        assert_eq!(sub.inputs, vec!["neo", "plugin-a"]);
        assert!(!sub.activate);

        assert!(parse_update_request(FlakeUpdateRequest {
            inputs: vec![],
            all_inputs: false,
            activate: false,
        })
        .is_err());

        assert!(parse_update_request(FlakeUpdateRequest {
            inputs: vec!["--flag".into()],
            all_inputs: false,
            activate: false,
        })
        .is_err());
    }
}
