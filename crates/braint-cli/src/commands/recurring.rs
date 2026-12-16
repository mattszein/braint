//! Recurring task management CLI commands.

use crate::error::{CliError, Result};
use crate::output::OutputMode;
use braint_client::Client;
use braint_proto::{EntryFilter, EntryKind, ListRequest, ListResponse, METHOD_LIST, PrincipalTag};

/// List recurring task templates (tasks with a `recurring:*` tag).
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
        .filter(|e| {
            e.tags
                .principal
                .iter()
                .any(|t| matches!(t, PrincipalTag::Recurring(_)))
        })
        .collect();

    if recurring.is_empty() {
        println!("no recurring tasks");
        return Ok(());
    }

    println!("recurring tasks ({}):", recurring.len());
    for entry in recurring {
        let id_short = entry.id.to_string();
        let id_short = &id_short[..8];
        let schedule = entry
            .tags
            .principal
            .iter()
            .find_map(|t| {
                if let PrincipalTag::Recurring(s) = t {
                    Some(s.as_str())
                } else {
                    None
                }
            })
            .unwrap_or("?");
        println!("  [{id_short}] recurring:{schedule}  {}", entry.body);
    }
    Ok(())
}
