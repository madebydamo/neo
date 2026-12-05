//! Nix store verify + repair job; restarts the repls afterwards.
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::commands::web::locks::{try_system_change, Blocked};
use crate::commands::web::ops::store::{append_log, log_path, running_ops, write_state};
use crate::commands::web::types::AppConfig;
use crate::commands::web::util::proc;
use crate::utils::bins;
use crate::utils::command::get_timestamp;
use crate::utils::locks::OpInfo;
use crate::utils::ops::OpStatus;
use crate::utils::ops::{OperationKind, OPERATIONS_DIR};

/// Returns the operation id; a repair already running is returned instead of a new one.
pub fn start_store_verify_repair(config: Arc<AppConfig>) -> Result<String, Blocked> {
    if let [Some(existing)] = running_ops([OperationKind::Repair]) {
        return Ok(existing);
    }
    let ts = get_timestamp();
    let id = format!("repair_{ts}");
    let lock = try_system_change(OpInfo::new("repair", "Nix store repair").with_op_id(&id))?;
    if let Err(e) = fs::create_dir_all(OPERATIONS_DIR) {
        eprintln!("web: create {OPERATIONS_DIR}: {e}");
    }
    write_state(&id, OpStatus::InProgress, "starting", None);
    if let Err(e) = fs::write(
        log_path(&id),
        format!("{id} store verify/repair triggered via web at {ts}\n"),
    ) {
        eprintln!("web: write repair log: {e}");
    }

    let id_for_task = id.clone();
    tokio::spawn(async move {
        let _lock = lock;
        run_store_verify_repair(config, id_for_task).await;
    });
    Ok(id)
}

fn pump<R: AsyncRead + Unpin + Send + 'static>(
    reader: Option<R>,
    log: PathBuf,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Some(r) = reader {
            let mut lines = BufReader::new(r).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                append_log(&log, &line);
            }
        }
    })
}

async fn run_store_verify_repair(config: Arc<AppConfig>, id: String) {
    write_state(&id, OpStatus::InProgress, "nix-store-verify-repair", None);
    let log_file = log_path(&id);

    // sudo -n, not --no-ask-password (a systemctl flag). No --check-contents: a full
    // rehash is very slow, and existence + repair covers missing store paths.
    let mut child = match proc::sudo()
        .args([&bins::nix_store(&bins::nix()), "--verify", "--repair"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("failed to spawn store repair: {e}");
            append_log(&log_file, &msg);
            write_state(&id, OpStatus::Failed, "spawn", Some(&msg));
            return;
        }
    };

    let out_task = pump(child.stdout.take(), log_file.clone());
    let err_task = pump(child.stderr.take(), log_file.clone());
    let status = child.wait().await;
    let _ = out_task.await;
    let _ = err_task.await;

    match status {
        Ok(st) if st.success() => {
            append_log(&log_file, "nix-store --verify --repair completed OK");
            write_state(&id, OpStatus::InProgress, "refresh-repl", None);
            match config.eval.restart_and_wait("nix store repair").await {
                Ok(()) => append_log(
                    &log_file,
                    "nix repl restarted and evaluated after store repair",
                ),
                Err(e) => {
                    append_log(&log_file, &format!("evaluation after repair failed: {e}"));
                    write_state(
                        &id,
                        OpStatus::Failed,
                        "refresh-repl",
                        Some(&format!("store repair OK but evaluation failed: {e}")),
                    );
                    return;
                }
            }
            write_state(&id, OpStatus::Success, "complete", None);
            append_log(&log_file, "repair job complete");
        }
        Ok(st) => {
            let msg = format!("nix-store repair exited with status {st}");
            append_log(&log_file, &msg);
            write_state(&id, OpStatus::Failed, "nix-store-verify-repair", Some(&msg));
        }
        Err(e) => {
            let msg = format!("wait on nix-store failed: {e}");
            append_log(&log_file, &msg);
            write_state(&id, OpStatus::Failed, "nix-store-verify-repair", Some(&msg));
        }
    }
}
