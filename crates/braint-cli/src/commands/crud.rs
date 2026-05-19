//! CLI handlers for CRUD verbs: view, update, delete, tag, untag.

use crate::output::OutputMode;
use braint_client::Client;
use braint_proto::{IngestRequest, IngestResponse, METHOD_INGEST, Source};

async fn send(verb_text: &str, socket: &str, mode: &OutputMode) -> crate::error::Result<()> {
    let client = Client::connect(socket)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
    let req = IngestRequest {
        text: verb_text.to_string(),
        source: Source::Cli,
    };
    let resp: IngestResponse = client
        .send(METHOD_INGEST, &req)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;
    match resp {
        IngestResponse::Committed { entry_id, .. } => {
            crate::output::print_id("ok", &entry_id.to_string(), mode);
            Ok(())
        }
        IngestResponse::Pending { pending_id, .. } => {
            crate::output::print_id("pending", &pending_id.to_string(), mode);
            Ok(())
        }
    }
}

pub async fn view(entry_id: &str, socket: &str, mode: &OutputMode) -> crate::error::Result<()> {
    send(&format!("view {entry_id}"), socket, mode).await
}

pub async fn update(
    entry_id: &str,
    body: &str,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    send(&format!("update {entry_id} -- {body}"), socket, mode).await
}

pub async fn delete(entry_id: &str, socket: &str, mode: &OutputMode) -> crate::error::Result<()> {
    send(&format!("delete {entry_id}"), socket, mode).await
}

pub async fn tag(
    entry_id: &str,
    tags: &[String],
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let tags_str = tags.join(" ");
    send(&format!("tag {entry_id} {tags_str}"), socket, mode).await
}

pub async fn untag(
    entry_id: &str,
    tags: &[String],
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let tags_str = tags.join(" ");
    send(&format!("untag {entry_id} {tags_str}"), socket, mode).await
}

pub async fn retype(
    entry_id: &str,
    kind: &str,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    send(&format!("retype {entry_id} {kind}"), socket, mode).await
}
