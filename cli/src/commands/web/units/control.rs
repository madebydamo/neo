//! Systemd unit control: start/stop/restart and the control row fragments.
use std::sync::Arc;
use std::time::Duration;

use rocket::request::FromParam;
use tokio::process::Command;

use super::super::locks::{lock_attr, LockMode, Scope};
use super::super::types::AppConfig;
use super::super::util::{escape_attr, escape_html, proc, status_slot_oob, unit_name_valid};
use super::status::{query_unit_status, UnitStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitAction {
    Start,
    Stop,
    Restart,
}

impl UnitAction {
    pub fn as_str(self) -> &'static str {
        match self {
            UnitAction::Start => "start",
            UnitAction::Stop => "stop",
            UnitAction::Restart => "restart",
        }
    }
}

impl<'a> FromParam<'a> for UnitAction {
    type Error = &'a str;

    fn from_param(param: &'a str) -> Result<Self, Self::Error> {
        match param {
            "start" => Ok(UnitAction::Start),
            "stop" => Ok(UnitAction::Stop),
            "restart" => Ok(UnitAction::Restart),
            _ => Err(param),
        }
    }
}

pub fn is_pull_in_flight(config: &AppConfig, unit: &str) -> bool {
    config.pulls_in_flight.contains(unit)
}

/// `sudo -n systemctl <action> <unit> [--no-block] --no-ask-password`.
fn systemctl_cmd(action: UnitAction, unit: &str, no_block: bool) -> Command {
    let mut cmd = proc::sudo();
    cmd.args(["systemctl", action.as_str(), unit]);
    if no_block {
        cmd.arg("--no-block");
    }
    cmd.arg("--no-ask-password");
    cmd
}

/// Waits for the job. Stopping a unit that is not loaded is fine.
pub async fn systemctl(action: UnitAction, unit: &str) -> Result<(), String> {
    let what = format!("systemctl {} {unit}", action.as_str());
    let out = systemctl_cmd(action, unit, false)
        .output()
        .await
        .map_err(|e| format!("{what}: {e}"))?;
    if action == UnitAction::Stop && String::from_utf8_lossy(&out.stderr).contains("not loaded") {
        return Ok(());
    }
    proc::check(out, &what).map(|_| ())
}

/// Queue the job without waiting for it.
pub async fn perform_unit_action(action: UnitAction, unit: &str) -> Result<(), String> {
    if !unit_name_valid(unit) {
        return Err(format!("invalid unit name: {unit}"));
    }
    let what = format!("systemctl {} {unit}", action.as_str());
    proc::run_ok(&mut systemctl_cmd(action, unit, true), &what)
        .await
        .map(|_| ())
}

const UPDATE_OUT_CLASSES: &str =
    "update-out update-out-inline text-[10px] max-w-full truncate empty:hidden";

pub fn update_out_oob(unit: &str, inner: &str, title: &str) -> String {
    status_slot_oob("update-out", unit, UPDATE_OUT_CLASSES, inner, title)
}

const ICON_START: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="currentColor" class="w-4 h-4" aria-hidden="true"><path d="M6.3 3.9A1 1 0 004.8 4.8v10.4a1 1 0 001.5.9l8.6-5.2a1 1 0 000-1.8L6.3 3.9z"/></svg>"#;
const ICON_STOP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="currentColor" class="w-4 h-4" aria-hidden="true"><rect x="5" y="5" width="10" height="10" rx="1.5"/></svg>"#;
const ICON_RESTART: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="w-4 h-4" aria-hidden="true"><path d="M19.5 12a7.5 7.5 0 11-2.2-5.3M19.5 4.5v4h-4"/></svg>"#;
const ICON_PULL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="w-4 h-4" aria-hidden="true"><path d="M12 4v11M7.5 10.5L12 15l4.5-4.5M5 19.5h14"/></svg>"#;
const ICON_LOGS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="w-4 h-4" aria-hidden="true"><path d="M4.5 6.5l4 4-4 4M11 17.5h8.5"/></svg>"#;

const BTN: &str = "btn btn-ghost btn-sm btn-square";

/// Fixed slots `[state] [start|stop] [restart] [pull|·] [logs]` so every row lines up;
/// buttons stay stable while a `--no-block` job settles.
fn render_unit_controls_content_with_state(unit: &str, st: &UnitStatus, pulling: bool) -> String {
    let is_container = unit.starts_with("docker-");

    let u = escape_html(unit);
    let lk = lock_attr(&[(Scope::unit(unit), LockMode::Exclusive)]);

    let mut inner = format!(
        r#"<span class="neo-unit-state" title="{title}: {detail}"><span class="neo-unit-dot" data-state="{dot}" aria-hidden="true"></span><span class="truncate">{label}</span></span>"#,
        title = escape_attr(unit),
        detail = escape_attr(&st.detail()),
        dot = st.health().dot(),
        label = escape_html(&st.label()),
    );

    let primary = match st.active.as_str() {
        "inactive" | "failed" => format!(
            r##"<button type="button" class="{BTN} text-success" hx-post="/unit/start/{u}"{lk} hx-swap="none" title="Start (systemctl start)" aria-label="Start {u}">{ICON_START}</button>"##
        ),
        _ => format!(
            r##"<button type="button" class="{BTN} text-error" hx-post="/unit/stop/{u}"{lk} hx-swap="none" title="Stop (systemctl stop)" aria-label="Stop {u}">{ICON_STOP}</button>"##
        ),
    };
    inner.push_str(&primary);
    inner.push_str(&format!(
        r##"<button type="button" class="{BTN}" hx-post="/unit/restart/{u}"{lk} hx-swap="none" title="Restart (systemctl restart)" aria-label="Restart {u}">{ICON_RESTART}</button>"##
    ));

    if !is_container {
        inner.push_str(r#"<span class="neo-unit-slot" aria-hidden="true"></span>"#);
    } else if pulling {
        inner.push_str(&format!(
            r#"<button type="button" class="{BTN} btn-disabled" disabled title="docker pull in progress"><span class="loading loading-spinner loading-xs"></span></button>"#
        ));
    } else {
        inner.push_str(&format!(
            r##"<button type="button" class="{BTN}" hx-post="/container/update/{u}"{lk} hx-swap="none" hx-disabled-elt="this" title="Pull the image and restart (docker pull + restart)" aria-label="Update image of {u}">{ICON_PULL}</button>"##
        ));
    }

    inner.push_str(&format!(
        r#"<button type="button" class="{BTN}" data-neo-unit-logs="{u_attr}" title="Live logs" aria-label="Logs of {u}">{ICON_LOGS}</button>"#,
        u_attr = escape_attr(unit),
    ));

    inner
}

pub async fn unit_controls_oob_fragment(unit: &str, config: &AppConfig) -> String {
    let st = query_unit_status(unit).await;
    let pulling = is_pull_in_flight(config, unit);
    unit_controls_oob_fragment_with_state(unit, &st, pulling)
}

/// `data-active-state` / `data-health` are read by unit_watch.js.
pub fn unit_controls_oob_fragment_with_state(unit: &str, st: &UnitStatus, pulling: bool) -> String {
    format!(
        r#"<div id="unit-controls-{}" class="unit-controls" data-active-state="{}" data-health="{}" hx-swap-oob="true">{}</div>"#,
        escape_html(unit),
        escape_attr(&st.active),
        st.health().as_str(),
        render_unit_controls_content_with_state(unit, st, pulling)
    )
}

pub async fn broadcast_unit_update(unit: &str, config: &AppConfig) {
    config.broadcast(unit_controls_oob_fragment(unit, config).await);
}

/// ActiveState lags a non-blocking systemctl job: push a short burst of refreshes.
pub fn schedule_unit_refresh_burst(unit: String, config: Arc<AppConfig>) {
    if !unit_name_valid(&unit) {
        return;
    }
    tokio::spawn(async move {
        for delay_ms in [150_u64, 400, 900, 1800, 3500] {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            broadcast_unit_update(&unit, &config).await;
        }
    });
}

/// Push each unit's controls now and again while it settles.
pub async fn refresh_units(units: &[String], config: &Arc<AppConfig>) {
    for u in units {
        broadcast_unit_update(u, config).await;
        schedule_unit_refresh_burst(u.clone(), Arc::clone(config));
    }
}

fn state_key(active: &str, health: &str) -> String {
    format!("{active}|{health}")
}

/// WS watcher change key: ActiveState alone misses `running` → `exited` (a setup finishing).
pub fn unit_state_key(st: &UnitStatus) -> String {
    state_key(&st.active, st.health().as_str())
}

fn attr_value<'a>(fragment: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(r#"{name}=""#);
    let start = fragment.find(&marker)? + marker.len();
    let end = fragment[start..].find('"')? + start;
    Some(&fragment[start..end])
}

/// The unit and its [`unit_state_key`] from a controls OOB fragment.
pub fn extract_unit_state_from_oob(fragment: &str) -> Option<(String, String)> {
    let unit = attr_value(fragment, "id")?
        .strip_prefix("unit-controls-")?
        .to_string();
    let active = attr_value(fragment, "data-active-state")?;
    let health = attr_value(fragment, "data-health").unwrap_or("");
    unit_name_valid(&unit).then(|| (unit, state_key(active, health)))
}

/// (systemd unit name, bare docker container name).
pub fn normalize_container_unit(container: &str) -> (String, String) {
    match container.strip_prefix("docker-") {
        Some(bare) => (container.to_string(), bare.to_string()),
        None => (format!("docker-{container}"), container.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(cmd: &Command) -> Vec<String> {
        let std = cmd.as_std();
        std::iter::once(std.get_program())
            .chain(std.get_args())
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn systemctl_command_lines() {
        let sudo = crate::utils::bins::sudo();
        assert_eq!(
            argv(&systemctl_cmd(UnitAction::Stop, "docker-x.service", false)),
            [
                &sudo,
                "-n",
                "systemctl",
                "stop",
                "docker-x.service",
                "--no-ask-password"
            ]
        );
        assert_eq!(
            argv(&systemctl_cmd(
                UnitAction::Restart,
                "docker-x.service",
                true
            )),
            [
                &sudo,
                "-n",
                "systemctl",
                "restart",
                "docker-x.service",
                "--no-block",
                "--no-ask-password"
            ]
        );
    }
}
