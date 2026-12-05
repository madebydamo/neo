//! Host restart / shutdown from the web UI.
use std::time::Duration;

use super::util::{escape_html, proc};
use crate::utils::bins;
use crate::utils::generation::{switch_system_generation, GenerationMode};
use crate::utils::locks::LockGuard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Reboot,
    Poweroff,
}

impl PowerAction {
    fn verb(self) -> &'static str {
        match self {
            PowerAction::Reboot => "reboot",
            PowerAction::Poweroff => "poweroff",
        }
    }
}

/// Keep `lock` until the host goes down, so nothing new starts in the delay.
pub fn hold_until_down(lock: LockGuard) {
    tokio::spawn(async move {
        let _lock = lock;
        tokio::time::sleep(Duration::from_secs(300)).await;
    });
}

/// Schedule `action`, keep `lock` until the host is down and return the notice.
pub fn go_down(action: PowerAction, lock: LockGuard, msg: &str) -> String {
    schedule(action);
    hold_until_down(lock);
    going_down_html(action, msg)
}

pub fn restart_required_html(status: &crate::commands::activate::RestartStatus) -> String {
    if !status.required {
        return String::new();
    }
    let items: String = status
        .reasons
        .iter()
        .map(|r| format!("<li>{}</li>", escape_html(&r.text)))
        .collect();
    format!(
        r#"<div class="alert alert-warning text-sm mt-3" role="status"><div><div class="font-semibold">Restart needed</div><div class="text-xs">The last update takes full effect after a restart of the server:</div><ul class="list-disc ml-4 text-xs mt-1">{items}</ul></div></div>"#
    )
}

pub async fn set_boot_generation(n: u64) -> Result<(), String> {
    let sudo = bins::sudo();
    proc::blocking(move || switch_system_generation(n, GenerationMode::Boot, &sudo))
        .await?
        .map_err(|e| format!("{e:#}"))
}

/// Run `systemctl <action>` shortly after answering, so the response reaches the browser.
pub fn schedule(action: PowerAction) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let what = format!("systemctl {}", action.verb());
        let mut cmd = proc::sudo();
        cmd.args(["systemctl", action.verb(), "--no-ask-password"]);
        if let Err(e) = proc::run_ok(&mut cmd, &what).await {
            eprintln!("web: {e}");
        }
    });
}

/// Changes on every boot, so the browser can tell the restarted host from the one going down.
pub fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn await_boot_alert(msg: &str) -> String {
    format!(
        r#"<div role="alert" class="alert alert-warning text-sm"><span class="loading loading-spinner loading-sm"></span><span data-neo-await-boot-msg>{}</span><span data-neo-await-boot-elapsed class="ml-auto tabular-nums opacity-70"></span></div>"#,
        escape_html(msg)
    )
}

/// `<div{attrs}>` that `static/reboot_watch.js` reloads once a different boot answers
/// (`/system/boot-id`); it updates the `data-neo-await-boot-*` parts of the alert.
pub fn await_boot_div(attrs: &str, msg: &str, after: &str) -> String {
    format!(
        r#"<div data-neo-await-boot="{}"{attrs}>{}{after}</div>"#,
        escape_html(&boot_id()),
        await_boot_alert(msg)
    )
}

fn going_down_html(action: PowerAction, msg: &str) -> String {
    match action {
        PowerAction::Reboot => await_boot_div(
            "",
            msg,
            r#"<p class="text-xs opacity-70 mt-2">This page reloads once the server is back.</p>"#,
        ),
        PowerAction::Poweroff => format!(
            r#"<div>{}<p class="text-xs opacity-70 mt-2">The server stays off until it is powered on again (physically or via its management interface).</p></div>"#,
            await_boot_alert(msg)
        ),
    }
}
