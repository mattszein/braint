use crate::output::OutputMode;
use braint_api::Client;
use braint_proto::{IngestRequest, IngestResponse, METHOD_INGEST, Source};

pub async fn run(
    verb_prefix: &str,
    text: &str,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let full_text = if verb_prefix.is_empty() {
        text.to_string()
    } else {
        format!("{verb_prefix} {text}")
    };

    let client = Client::connect(socket)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let req = IngestRequest {
        text: full_text,
        source: Source::Cli,
    };
    let resp: IngestResponse = client
        .send(METHOD_INGEST, &req)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let IngestResponse::Committed { entry_id, .. } = resp;
    crate::output::print_id("committed", &entry_id.to_string(), mode);
    Ok(())
}
