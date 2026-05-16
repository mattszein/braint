//! CLI handlers for lifecycle mutation verbs: done, block, and tasks cancel.

use crate::output::OutputMode;
use braint_client::Client;
use braint_proto::{IngestRequest, IngestResponse, METHOD_INGEST, Source};

/// Send a lifecycle verb + entry_id through the ingest path.
pub async fn run(
    verb: &str,
    entry_id: &str,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let text = format!("{verb} {entry_id}");

    let client = Client::connect(socket)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let req = IngestRequest {
        text,
        source: Source::Cli,
    };
    let resp: IngestResponse = client
        .send(METHOD_INGEST, &req)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    match resp {
        IngestResponse::Committed { entry_id, .. } => {
            crate::output::print_id(verb, &entry_id.to_string(), mode);
            Ok(())
        }
        IngestResponse::Pending { pending_id, .. } => {
            crate::output::print_id("pending", &pending_id.to_string(), mode);
            Ok(())
        }
    }
}
