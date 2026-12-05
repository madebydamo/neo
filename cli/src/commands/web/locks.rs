//! Operation locks in the web UI; model and rules in docs/design/operation-locks.md.
use std::io::Cursor;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rocket::http::{ContentType, Header, Status};
use rocket::response::{Responder, Response};
use rocket::Request;
use serde_json::json;

use super::types::AppConfig;
use super::util::{escape_attr, proc};
use crate::utils::locks::{Holder, LockError, LockGuard, LockManager, LockSpec, OpInfo};

pub use crate::utils::locks::{LockMode, Scope};

pub fn manager() -> &'static LockManager {
    static M: OnceLock<LockManager> = OnceLock::new();
    M.get_or_init(LockManager::system)
}

/// 409 Conflict with a plain-text reason (shown as a toast by `static/locks.js`).
#[derive(Debug, Clone)]
pub struct Blocked(pub String);

impl From<LockError> for Blocked {
    fn from(e: LockError) -> Self {
        Blocked(e.to_string())
    }
}

impl<'r> Responder<'r, 'static> for Blocked {
    fn respond_to(self, _: &'r Request<'_>) -> rocket::response::Result<'static> {
        Response::build()
            .status(Status::Conflict)
            .header(ContentType::Plain)
            .header(Header::new("X-Neo-Blocked", "1"))
            .sized_body(self.0.len(), Cursor::new(self.0))
            .ok()
    }
}

pub fn try_lock(spec: &LockSpec, info: OpInfo) -> Result<LockGuard, Blocked> {
    manager().try_acquire(spec, &info).map_err(Blocked::from)
}

/// Taken and released at once: for ops another process runs, which then takes the lock itself.
pub fn probe(spec: &LockSpec, info: OpInfo) -> Result<(), Blocked> {
    try_lock(spec, info).map(drop)
}

pub fn try_system_change(info: OpInfo) -> Result<LockGuard, Blocked> {
    try_lock(&LockSpec::system_change(), info)
}

pub fn probe_system_change(kind: &str, label: &str) -> Result<(), Blocked> {
    probe(&LockSpec::system_change(), OpInfo::new(kind, label))
}

pub fn lock_attr(scopes: &[(Scope, LockMode)]) -> String {
    let v: Vec<String> = scopes
        .iter()
        .map(|(s, m)| match m {
            LockMode::Exclusive => s.key(),
            LockMode::Shared => format!("{}:sh", s.key()),
        })
        .collect();
    format!(r#" data-neo-lock="{}""#, escape_attr(&v.join(" ")))
}

pub fn system_lock_attr(mode: LockMode) -> String {
    lock_attr(&[(Scope::System, mode)])
}

fn holders_json(holders: &[Holder]) -> String {
    let v: Vec<serde_json::Value> = holders
        .iter()
        .map(|h| {
            json!({
                "scopes": h.scopes,
                "kind": h.kind,
                "label": h.label,
                "opId": h.op_id,
                "message": h.message(),
            })
        })
        .collect();
    serde_json::Value::Array(v).to_string()
}

fn element(json: &str, oob: bool) -> String {
    let oob_attr = if oob { r#" hx-swap-oob="true""# } else { "" };
    format!(
        r#"<div id="neo-locks" hidden data-locks="{}"{oob_attr}></div>"#,
        escape_attr(json)
    )
}

async fn holders() -> Vec<Holder> {
    proc::blocking(|| manager().holders())
        .await
        .unwrap_or_default()
}

/// `#neo-locks`. Sent OOB on every `/ws/status` (re)connect: the watcher pushes only
/// changes, so a client that was away would keep stale holders.
pub async fn locks_element(oob: bool) -> String {
    element(&holders_json(&holders().await), oob)
}

/// Push `#neo-locks` on change; reading holders also cleans up those of dead processes.
pub fn start_lock_watcher(config: Arc<AppConfig>) {
    tokio::spawn(async move {
        let mut last = String::new();
        loop {
            let json = holders_json(&holders().await);
            if json != last {
                config.broadcast(element(&json, true));
                last = json;
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_attr_modes() {
        let a = lock_attr(&[
            (Scope::System, LockMode::Shared),
            (Scope::service("calino"), LockMode::Exclusive),
        ]);
        assert_eq!(a, r#" data-neo-lock="system:sh service/calino""#);
    }

    #[test]
    fn element_escapes_json() {
        let e = element(r#"[{"label":"a<b"}]"#, true);
        assert!(e.contains("&quot;label&quot;"));
        assert!(e.contains("a&lt;b"));
        assert!(e.contains(r#"hx-swap-oob="true""#));
    }
}
