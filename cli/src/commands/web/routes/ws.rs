use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rocket::{get, State};
use rocket_ws::{Channel, Message, WebSocket};

use crate::commands::web::action_bar::action_bar_oob_async;
use crate::commands::web::locks::locks_element;
use crate::commands::web::types::AppConfig;
use crate::commands::web::units::{
    extract_unit_state_from_oob, is_pull_in_flight, query_unit_states,
    unit_controls_oob_fragment_with_state, unit_state_key,
};
use crate::commands::web::util::unit_name_valid;
use crate::utils::ops::OpStatus;

#[derive(Clone, Copy, Debug, PartialEq)]
enum WatchOp {
    Watch,
    Unwatch,
    /// Drop the previous interest, watch only these.
    Replace,
}

#[derive(Default)]
struct UnitWatch {
    watched: HashSet<String>,
    /// unit -> (state key, pull in flight) last pushed.
    last: HashMap<String, (String, bool)>,
}

impl UnitWatch {
    fn apply(&mut self, op: WatchOp, units: Vec<String>) {
        match op {
            WatchOp::Replace => {
                self.watched = units.into_iter().collect();
                self.last.clear();
            }
            WatchOp::Watch => self.watched.extend(units),
            WatchOp::Unwatch => {
                for u in &units {
                    self.watched.remove(u);
                    self.last.remove(u);
                }
            }
        }
    }

    /// Uncached `systemctl show`: the pane wants ~500ms freshness.
    async fn changed_fragments(&mut self, config: &AppConfig) -> Vec<String> {
        let mut units: Vec<String> = self.watched.iter().cloned().collect();
        units.sort();
        let mut states: Vec<_> = query_unit_states(&units).await.into_iter().collect();
        states.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::new();
        for (u, st) in states {
            let now = (unit_state_key(&st), is_pull_in_flight(config, &u));
            if self.last.get(&u) != Some(&now) {
                out.push(unit_controls_oob_fragment_with_state(&u, &st, now.1));
                self.last.insert(u, now);
            }
        }
        out
    }

    /// Keep `last` coherent with a broadcast fragment so the poller does not re-send it.
    fn note_broadcast(&mut self, config: &AppConfig, fragment: &str) {
        if let Some((unit, state)) = extract_unit_state_from_oob(fragment) {
            if self.watched.contains(&unit) {
                let pulling = is_pull_in_flight(config, &unit);
                self.last.insert(unit, (state, pulling));
            }
        }
    }
}

/// `{"op":"watch"|"unwatch"|"watch_replace","units":[…]}`; anything else is ignored
/// (htmx may send form-shaped JSON).
fn parse_ws_unit_command(text: &str) -> Option<(WatchOp, Vec<String>)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let op = match v.get("op")?.as_str()? {
        "watch" => WatchOp::Watch,
        "unwatch" => WatchOp::Unwatch,
        "watch_replace" => WatchOp::Replace,
        _ => return None,
    };
    let units = v
        .get("units")?
        .as_array()?
        .iter()
        .filter_map(|u| u.as_str().map(|s| s.to_string()))
        .filter(|u| unit_name_valid(u))
        .collect::<Vec<_>>();
    Some((op, units))
}

/// Broadcast OOB fragments, plus a ~500ms poll of the units this socket watches.
#[get("/ws/status")]
pub async fn ws_status(ws: WebSocket, config: &State<Arc<AppConfig>>) -> Channel<'static> {
    let config = Arc::clone(config);
    let mut rx = config.unit_updates.subscribe();
    let initial_bar = action_bar_oob_async(&config).await;
    ws.channel(move |mut stream| {
        Box::pin(async move {
            use rocket::futures::{SinkExt, StreamExt};

            if stream.send(Message::Text(initial_bar)).await.is_err() {
                return Ok(());
            }
            // Lock holders too: changes made while this client was away are not re-sent.
            if stream
                .send(Message::Text(locks_element(true).await))
                .await
                .is_err()
            {
                return Ok(());
            }

            let mut watch = UnitWatch::default();
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // First poll after 500ms: watch messages answer with a snapshot themselves.
            tick.tick().await;

            loop {
                let fragments = tokio::select! {
                    client_msg = stream.next() => {
                        match client_msg {
                            Some(Ok(Message::Text(text))) => {
                                let Some((op, units)) = parse_ws_unit_command(&text) else {
                                    continue;
                                };
                                watch.apply(op, units);
                                watch.changed_fragments(&config).await
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            Some(Ok(_)) => continue,
                        }
                    }
                    _ = tick.tick(), if !watch.watched.is_empty() => {
                        watch.changed_fragments(&config).await
                    }
                    update = rx.recv() => {
                        match update {
                            Ok(fragment) => {
                                watch.note_broadcast(&config, &fragment);
                                vec![fragment]
                            }
                            // Lagged: drop missed messages, keep the socket alive and
                            // resend the state they may have carried.
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                vec![action_bar_oob_async(&config).await, locks_element(true).await]
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                };
                for frag in fragments {
                    if stream.send(Message::Text(frag)).await.is_err() {
                        return Ok(());
                    }
                }
            }
            Ok(())
        })
    })
}

/// JSON messages of [`crate::commands::web::ops::monitor`]. `offset` resumes the log after
/// a reconnect: neo-web restarts during a switch while the op keeps writing to disk.
#[get("/ws/op/<id>?<offset>")]
pub fn ws_op(ws: WebSocket, id: &str, offset: Option<u64>) -> Channel<'static> {
    use crate::commands::web::ops::monitor::{read_state_message, LogCursor};
    use crate::commands::web::ops::store::log_path;
    use crate::commands::web::util::op_id_ok;

    let id = id.to_string();
    ws.channel(move |mut stream| {
        Box::pin(async move {
            use rocket::futures::{SinkExt, StreamExt};

            async fn send<S>(stream: &mut S, v: &serde_json::Value) -> bool
            where
                S: rocket::futures::Sink<Message> + Unpin,
            {
                stream.send(Message::Text(v.to_string())).await.is_ok()
            }

            if !op_id_ok(&id) {
                let _ = send(
                    &mut stream,
                    &serde_json::json!({"t": "error", "message": "invalid operation id"}),
                )
                .await;
                return Ok(());
            }

            let log = log_path(&id);
            let mut cursor = LogCursor::new(offset.unwrap_or(0));
            let mut last_raw = String::new();
            // Ticks seen since the op went terminal: give the writer a moment to flush
            // trailing log lines before the final drain.
            let mut terminal_ticks = 0u32;
            let mut since_ping = 0u32;
            let mut tick = tokio::time::interval(Duration::from_millis(200));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            loop {
                tokio::select! {
                    client_msg = stream.next() => {
                        match client_msg {
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            Some(Ok(_)) => {}
                        }
                    }
                    _ = tick.tick() => {
                        let terminal = match read_state_message(&id) {
                            Some((raw, msg)) => {
                                let done = msg["status"] != OpStatus::InProgress.as_str();
                                if raw != last_raw {
                                    last_raw = raw;
                                    if !send(&mut stream, &msg).await {
                                        break;
                                    }
                                }
                                done
                            }
                            None => {
                                if last_raw.is_empty() {
                                    let _ = send(&mut stream, &serde_json::json!({
                                        "t": "state", "id": id, "status": "missing",
                                    })).await;
                                }
                                true
                            }
                        };
                        if terminal {
                            terminal_ticks += 1;
                        }
                        let flush = terminal_ticks >= 3;
                        for m in cursor.read(&log, flush) {
                            if !send(&mut stream, &m).await {
                                return Ok(());
                            }
                        }
                        if flush {
                            let _ = send(&mut stream, &serde_json::json!({"t": "end"})).await;
                            break;
                        }
                        // Keep idle proxies (SWAG) from timing out long silent builds.
                        since_ping += 1;
                        if since_ping >= 100 {
                            since_ping = 0;
                            if !send(&mut stream, &serde_json::json!({"t": "ping"})).await {
                                break;
                            }
                        }
                    }
                }
            }
            Ok(())
        })
    })
}
