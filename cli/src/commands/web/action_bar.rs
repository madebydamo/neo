use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::git::is_worktree_dirty;
use super::locks::{system_lock_attr, LockMode};
use super::ops::kind::id_timestamp;
use super::ops::store::{gc_old_ops, running_ops};
use super::types::AppConfig;
use super::util::{escape_attr, op_id_ok, proc};
use crate::utils::ops::OperationKind;

/// First match wins.
const SHOWN_OPS: [(OperationKind, &str, &str); 3] = [
    (OperationKind::Activation, "Activating…", "btn-warning"),
    (OperationKind::Update, "Updating…", "btn-info"),
    (OperationKind::Repair, "Repairing store…", "btn-warning"),
];

const EVAL_PENDING: &str = r#"<span class="neo-eval-pending inline-flex items-center gap-1.5 px-1.5 text-xs text-base-content/50" title="Checking your latest change in the background. Pages already show the saved values."><span class="loading loading-ring loading-xs"></span><span class="hidden xl:inline">Checking…</span></span>"#;

const DIRTY_BUTTON: &str = r#"<button class="btn btn-sm btn-soft btn-warning gap-1.5" title="Saved changes not yet activated — review" data-neo-changes-open="/changes/summary" data-neo-changes-title="Pending changes"><span class="neo-unit-dot" data-state="partial" aria-hidden="true"></span>Changes<span class="hidden lg:inline">pending</span></button>"#;

const UP_TO_DATE: &str = r#"<span class="hidden sm:inline-flex items-center gap-1.5 px-2 text-xs text-base-content/55" title="Configuration matches the last activation"><span class="neo-unit-dot" data-state="ok" aria-hidden="true"></span>Up to date</span>"#;

fn reset_button() -> String {
    let lk = system_lock_attr(LockMode::Shared);
    format!(
        r##"<button hx-post="/changes/revert"{lk} hx-target="#changes-body" hx-swap="innerHTML" hx-confirm="Discard all pending changes and go back to the last applied settings?" hx-on::after-request="NeoOpMonitor.changesAfterRequest(event, 'Discard changes')" class="btn btn-sm btn-ghost btn-square" title="Discard pending changes" aria-label="Discard pending changes"><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" class="w-4 h-4" aria-hidden="true"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 010 11H11"/></svg></button>"##
    )
}

#[derive(PartialEq)]
struct BarState {
    busy: bool,
    pending: bool,
    ops: [Option<String>; 3],
    dirty: bool,
}

impl BarState {
    fn read(config: &AppConfig) -> Self {
        Self {
            busy: config.eval_busy.load(Ordering::Relaxed),
            pending: config.eval_pending.load(Ordering::Relaxed),
            ops: running_ops(SHOWN_OPS.map(|(k, _, _)| k)),
            dirty: is_worktree_dirty(&config.config_dir()),
        }
    }

    fn render(&self, oob: bool) -> String {
        let running = SHOWN_OPS
            .iter()
            .zip(&self.ops)
            .find_map(|(&(kind, label, class), id)| {
                id.as_deref()
                    .map(|id| progress_button(kind, label, id, class))
            });
        let status = match running {
            Some(button) => button,
            None if self.dirty => DIRTY_BUTTON.to_string(),
            None => UP_TO_DATE.to_string(),
        };
        let reset = if self.dirty {
            reset_button()
        } else {
            String::new()
        };
        let (busy, pending) = (self.busy, self.pending);
        let oob_attr = if oob { r#" hx-swap-oob="true""# } else { "" };
        let eval_note = if pending && !busy { EVAL_PENDING } else { "" };
        format!(
            r#"<div id="action-bar-dynamic" class="flex items-center gap-1" data-eval-busy="{busy}" data-eval-pending="{pending}"{oob_attr}>{eval_note}{status}{reset}</div>"#
        )
    }
}

fn progress_button(kind: OperationKind, kind_label: &str, id: &str, btn_class: &str) -> String {
    let title = kind.title();
    let spinner = r#"<span class="loading loading-spinner loading-xs"></span>"#;
    if !op_id_ok(id) {
        return format!(
            r#"<button class="btn btn-sm btn-soft {btn_class} gap-1.5" title="{title} in progress">{spinner}<span class="hidden sm:inline">{kind_label}</span></button>"#,
        );
    }
    format!(
        r#"<button class="btn btn-sm btn-soft {btn_class} gap-1.5" title="{title} in progress — view output" data-neo-changes-open="/op/monitor/{id}" data-neo-changes-title="{title}" data-neo-changes-time="{ts}">{spinner}<span class="hidden sm:inline">{kind_label}</span></button>"#,
        id = escape_attr(id),
        ts = escape_attr(id_timestamp(id)),
    )
}

/// `#action-bar-dynamic`; reads git, so call it off the async workers.
pub fn action_bar_dynamic_element(config: &AppConfig, oob: bool) -> String {
    BarState::read(config).render(oob)
}

pub async fn action_bar_oob_async(config: &Arc<AppConfig>) -> String {
    let cfg = Arc::clone(config);
    proc::blocking(move || action_bar_dynamic_element(&cfg, true))
        .await
        .unwrap_or_default()
}

pub fn start_action_bar_watcher(config: Arc<AppConfig>) {
    tokio::spawn(async move {
        let mut last: Option<BarState> = None;
        loop {
            let cfg = Arc::clone(&config);
            let state = proc::blocking(move || {
                gc_old_ops();
                BarState::read(&cfg)
            })
            .await;
            if let Ok(state) = state {
                if last.as_ref() != Some(&state) {
                    config.broadcast(state.render(true));
                    last = Some(state);
                }
            }
            tokio::time::sleep(Duration::from_millis(750)).await;
        }
    });
}
