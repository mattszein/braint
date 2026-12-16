//! Review handler — list done tasks filtered by time window.

use crate::error::{CliError, Result};
use crate::output::OutputMode;
use braint_client::Client;
use braint_proto::{EntryFilter, EntryKind, ListRequest, ListResponse, METHOD_LIST, PrincipalTag};

fn since_ms(window: &str) -> Result<u64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let delta: u64 = match window {
        "day" => 86_400_000,
        "week" => 604_800_000,
        "month" => 2_592_000_000,
        "quarter" => 7_862_400_000,
        "year" => 31_536_000_000,
        _ => {
            return Err(CliError::Daemon(format!(
                "unknown window: '{window}' (valid: day week month quarter year)"
            )));
        }
    };
    Ok(now.saturating_sub(delta))
}

pub async fn run(window: &str, socket: &str, mode: &OutputMode) -> Result<()> {
    let threshold = since_ms(window)?;

    let client = Client::connect(socket)
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let resp: ListResponse = client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Task),
                    principal_match: vec![PrincipalTag::Status("done".to_string())],
                    since_ms: Some(threshold),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let _ = mode;
    println!("done tasks in the last {window}: {}", resp.entries.len());
    for entry in &resp.entries {
        let id_short = entry.id.to_string();
        let id_short = &id_short[..8];
        println!("  [{id_short}] {}", entry.body);
    }
    Ok(())
}
