//! Container image pull + restart background job.
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, BufReader as AsyncBufReader};
use tokio::process::Command as AsyncCommand;

use super::super::types::AppConfig;
use super::super::util::{proc, status_err, status_ok, status_pulling};
use super::control::{
    broadcast_unit_update, perform_unit_action, schedule_unit_refresh_burst, update_out_oob,
    UnitAction,
};
use crate::utils::bins;

fn push_status(unit: &str, (inner, title): (String, String), config: &AppConfig) {
    config.broadcast(update_out_oob(unit, &inner, &title));
}

async fn finish_pull(unit: &str, status: (String, String), config: &AppConfig) {
    push_status(unit, status, config);
    config.pulls_in_flight.end(unit);
    broadcast_unit_update(unit, config).await;
}

fn last_progress_line(buf: &str) -> Option<&str> {
    buf.split(['\r', '\n'])
        .map(str::trim)
        .rfind(|s| !s.is_empty())
}

/// Drop all but the last `keep` bytes, cut at a char boundary.
fn keep_tail(acc: &mut String, keep: usize) {
    let mut cut = acc.len().saturating_sub(keep);
    while !acc.is_char_boundary(cut) {
        cut += 1;
    }
    acc.drain(..cut);
}

/// At most 80 chars: longer lines keep 77 and an ellipsis.
fn shorten(line: String) -> String {
    if line.chars().count() > 80 {
        format!("{}…", line.chars().take(77).collect::<String>())
    } else {
        line
    }
}

fn spawn_pull_pipe_reader(
    pipe: impl tokio::io::AsyncRead + Unpin + Send + 'static,
    tx: tokio::sync::mpsc::Sender<String>,
) {
    tokio::spawn(async move {
        let mut reader = AsyncBufReader::new(pipe);
        let mut buf = [0u8; 512];
        let mut acc = String::new();
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if acc.len() > 4096 {
                        keep_tail(&mut acc, 2048);
                    }
                    if let Some(line) = last_progress_line(&acc) {
                        let _ = tx.try_send(line.to_string());
                    }
                }
            }
        }
    });
}

async fn inspect_image(docker: &str, cname: &str) -> Result<String, String> {
    let out = proc::run_ok(
        AsyncCommand::new(docker).args(["inspect", "--format", "{{.Config.Image}}", cname]),
        "inspect",
    )
    .await?;
    let img = out.trim();
    if img.is_empty() {
        return Err("no image from inspect".to_string());
    }
    Ok(img.to_string())
}

/// `docker pull`, streaming progress to the unit's status slot.
async fn pull_image(
    docker: &str,
    img: &str,
    unit: &str,
    config: &Arc<AppConfig>,
) -> Result<(), String> {
    let mut child = AsyncCommand::new(docker)
        .args(["pull", img])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("pull spawn: {e}"))?;

    let (line_tx, line_rx) = tokio::sync::mpsc::channel::<String>(16);
    if let Some(pipe) = child.stdout.take() {
        spawn_pull_pipe_reader(pipe, line_tx.clone());
    }
    if let Some(pipe) = child.stderr.take() {
        spawn_pull_pipe_reader(pipe, line_tx);
    }
    let progress_task = tokio::spawn(report_pull_progress(
        line_rx,
        unit.to_string(),
        img.to_string(),
        Arc::clone(config),
    ));

    let status = child.wait().await;
    let _ = progress_task.await;
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("pull exit {}", s.code().unwrap_or(-1))),
        Err(e) => Err(format!("pull wait: {e}")),
    }
}

/// Throttled progress lines, with a heartbeat so a quiet pull still shows the UI is alive.
async fn report_pull_progress(
    mut lines: tokio::sync::mpsc::Receiver<String>,
    unit: String,
    img: String,
    config: Arc<AppConfig>,
) {
    let started = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            msg = lines.recv() => {
                let Some(line) = msg else { break };
                let line = shorten(line);
                if last_emit.elapsed() >= Duration::from_millis(350) {
                    push_status(&unit, status_pulling(&line), &config);
                    last_emit = Instant::now();
                }
            }
            _ = ticker.tick() => {
                if last_emit.elapsed() >= Duration::from_secs(2) {
                    let secs = started.elapsed().as_secs();
                    push_status(&unit, status_pulling(&format!("pulling {img} ({secs}s)")), &config);
                    last_emit = Instant::now();
                }
            }
        }
    }
}

/// docker inspect → pull → systemctl restart.
pub async fn run_container_pull(unit: String, cname: String, config: Arc<AppConfig>) {
    let push = |msg: &str| push_status(&unit, status_pulling(msg), &config);
    let docker = bins::docker();
    let pulled = async {
        let img = inspect_image(&docker, &cname).await?;
        push(&format!("pulling {img}"));
        pull_image(&docker, &img, &unit, &config).await?;
        push("restarting…");
        perform_unit_action(UnitAction::Restart, &unit)
            .await
            .map_err(|e| format!("pulled {img}, restart failed: {e}"))?;
        Ok::<_, String>(img)
    }
    .await;
    match pulled {
        Ok(img) => {
            finish_pull(&unit, status_ok(&format!("updated {img}")), &config).await;
            schedule_unit_refresh_burst(unit, config);
        }
        Err(e) => finish_pull(&unit, status_err(&e), &config).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_never_split_a_char() {
        let mut acc = "é".repeat(3000);
        keep_tail(&mut acc, 2047);
        assert!(acc.len() <= 2047 && acc.chars().all(|c| c == 'é'));
        let long = "ü".repeat(100);
        assert_eq!(shorten(long).chars().count(), 78);
        assert_eq!(shorten("short".into()), "short");
    }
}
