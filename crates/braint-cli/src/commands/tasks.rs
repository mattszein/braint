//! CLI handler for `tasks list`.

use crate::output::OutputMode;
use braint_api::Client;
use braint_proto::{EntryFilter, EntryKind, ListRequest, ListResponse, METHOD_LIST, TaskStatus};
use std::str::FromStr;

pub async fn list(
    project: Option<&str>,
    status: Option<&str>,
    today: bool,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let mut filter = EntryFilter {
        kind: Some(EntryKind::Task),
        ..Default::default()
    };

    if let Some(p) = project {
        filter.project = Some(p.to_string());
    }

    if let Some(s) = status {
        let parsed = TaskStatus::from_str(s)
            .map_err(|_| crate::error::CliError::Daemon(format!("unknown task status: '{s}'")))?;
        filter.status = Some(parsed);
    }

    if today {
        filter.tags.push("when:today".to_string());
    }

    let client = Client::connect(socket)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let req = ListRequest {
        filter,
        limit: Some(200),
    };
    let resp: ListResponse = client
        .send(METHOD_LIST, &req)
        .await
        .map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    for entry in &resp.entries {
        let status = entry.status.unwrap_or(TaskStatus::Open).as_str();
        let proj = entry
            .first_project()
            .map(|p| format!(" [{p}]"))
            .unwrap_or_default();
        let id_short = entry.id.short();

        match mode {
            OutputMode::Human => {
                println!("[{status}] {id_short}{proj} {}", entry.title);
            }
            OutputMode::Ndjson => {
                crate::output::print_json(entry);
            }
        }
    }

    Ok(())
}
