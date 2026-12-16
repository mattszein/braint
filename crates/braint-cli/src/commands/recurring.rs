//! Recurring task management CLI commands.

use crate::error::{CliError, Result};
use crate::output::OutputMode;
use braint_api::Client;
use braint_proto::{EntryFilter, EntryKind, ListRequest, ListResponse, METHOD_LIST};

/// List recurring task templates (tasks with a `repeat:*` or `recurring:*` tag).
pub async fn list(socket: &str, mode: &OutputMode) -> Result<()> {
    let client = Client::connect(socket)
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let resp: ListResponse = client
        .send(
            METHOD_LIST,
            &ListRequest {
                filter: EntryFilter {
                    kind: Some(EntryKind::Task),
                    ..Default::default()
                },
                limit: None,
            },
        )
        .await
        .map_err(|e| CliError::Daemon(e.to_string()))?;

    let _ = mode;
    let recurring: Vec<_> = resp
        .entries
        .iter()
        .filter(|e| e.tag_value("repeat").is_some() || e.tag_value("recurring").is_some())
        .collect();

    if recurring.is_empty() {
        println!("no recurring tasks");
        return Ok(());
    }

    println!("recurring tasks ({}):", recurring.len());
    for entry in recurring {
        let id_short = entry.id.short();
        let schedule = entry
            .tag_value("repeat")
            .or_else(|| entry.tag_value("recurring"))
            .unwrap_or("?");
        println!("  [{id_short}] repeat:{schedule}  {}", entry.title);
    }
    Ok(())
}
