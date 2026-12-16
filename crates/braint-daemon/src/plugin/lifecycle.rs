//! Plugin lifecycle — spawn, read/write tasks, and manifest fetching.

use braint_proto::{JsonRpcResponse, plugin::PluginManifest};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

/// Fetch and validate the plugin manifest by running `binary --manifest`.
///
/// Returns an error if the process exits non-zero or if the output is not valid JSON.
pub async fn fetch_manifest(binary: &PathBuf) -> Result<PluginManifest, crate::error::DaemonError> {
    let output = Command::new(binary).arg("--manifest").output().await?;
    if !output.status.success() {
        return Err(crate::error::DaemonError::PluginManifestError(format!(
            "{}: --manifest exited with {}",
            binary.display(),
            output.status
        )));
    }
    let manifest: PluginManifest = serde_json::from_slice(&output.stdout).map_err(|e| {
        crate::error::DaemonError::PluginManifestError(format!("{}: {e}", binary.display()))
    })?;
    Ok(manifest)
}

/// Spawn a plugin binary, wire up async NDJSON reader/writer tasks, and return a [`PluginHandle`].
pub async fn spawn_plugin(
    binary: &PathBuf,
    manifest: PluginManifest,
) -> Result<super::handle::PluginHandle, crate::error::DaemonError> {
    let mut child: Child = Command::new(binary)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;

    let stdin = child.stdin.take().expect("stdin should be piped");
    let stdout = child.stdout.take().expect("stdout should be piped");
    let stderr = child.stderr.take().expect("stderr should be piped");

    let child = Arc::new(Mutex::new(child));
    let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<JsonRpcResponse<Value>>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let (frame_tx, mut frame_rx) = mpsc::channel::<Vec<u8>>(256);

    // Writer task: take serialized JSON payloads from channel and write as NDJSON lines to plugin stdin.
    let mut writer = BufWriter::new(stdin);
    tokio::spawn(async move {
        while let Some(payload) = frame_rx.recv().await {
            if writer.write_all(&payload).await.is_err()
                || writer.write_all(b"\n").await.is_err()
                || writer.flush().await.is_err()
            {
                break;
            }
        }
    });

    // Reader task: read NDJSON response lines from plugin stdout, dispatch to pending channels.
    let pending_clone = pending.clone();
    let plugin_name = manifest.name.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(resp) = serde_json::from_str::<JsonRpcResponse<Value>>(&line) {
                let id = resp.id;
                if let Some(tx) = pending_clone.lock().await.remove(&id) {
                    let _ = tx.send(resp);
                }
            }
        }
        tracing::error!(plugin = %plugin_name, "plugin stdout closed");
    });

    // Stderr logger task: forward plugin stderr lines to tracing.
    let plugin_name2 = manifest.name.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!(plugin = %plugin_name2, "{}", line);
        }
    });

    Ok(super::handle::PluginHandle {
        manifest,
        frame_tx,
        pending,
        child,
    })
}
