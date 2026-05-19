//! CLI handler for `tasks list`.

use crate::output::OutputMode;
use braint_client::Client;
use braint_proto::{
    EntryFilter, EntryKind, ListRequest, ListResponse, METHOD_LIST, PrincipalTag, ProjectId,
};

pub async fn list(
    project: Option<&str>,
    status: Option<&str>,
    today: bool,
    socket: &str,
    mode: &OutputMode,
) -> crate::error::Result<()> {
    let mut filter = EntryFilter {
        kind: Some(EntryKind::Todo),
        ..Default::default()
    };

    if let Some(p) = project {
        filter.project = Some(ProjectId(p.to_string()));
    }

    if let Some(s) = status {
        filter
            .principal_match
            .push(PrincipalTag::Status(s.to_string()));
    }

    if today {
        filter
            .principal_match
            .push(PrincipalTag::When("today".to_string()));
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
        let status = entry
            .tags
            .principal
            .iter()
            .find_map(|t| {
                if let PrincipalTag::Status(s) = t {
                    Some(s.as_str())
                } else {
                    None
                }
            })
            .unwrap_or("open");

        let proj = entry
            .project
            .as_ref()
            .map(|p| format!(" [{}]", p))
            .unwrap_or_default();

        let id_short = entry.id.to_string();
        let id_short = &id_short[..8];

        match mode {
            OutputMode::Human => {
                println!("[{status}] {id_short}{proj} {}", entry.body);
            }
            OutputMode::Ndjson => {
                crate::output::print_json(entry);
            }
        }
    }

    Ok(())
}
