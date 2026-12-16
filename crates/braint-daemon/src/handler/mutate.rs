//! Lifecycle mutation handler — done, cancel, block, unblock.

use crate::server::state::DaemonState;
use braint_core::VerbInvocation;
use braint_proto::{
    ERR_NOT_FOUND, ERR_PARSE, ERR_STORAGE, ERR_VALIDATION, EntryChange, EntryId, EntryKind,
    IngestResponse, JsonRpcError, TaskStatus,
};

fn verb_to_status(verb: &str) -> Option<TaskStatus> {
    match verb {
        "done" => Some(TaskStatus::Done),
        "cancel" => Some(TaskStatus::Cancelled),
        "block" => Some(TaskStatus::Blocked),
        "unblock" => Some(TaskStatus::Open),
        _ => None,
    }
}

/// Handle a lifecycle mutation verb (`done`, `cancel`, `block`, `unblock`).
pub async fn handle(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let new_status = verb_to_status(&invocation.verb).ok_or_else(|| {
        JsonRpcError::new(
            ERR_PARSE,
            format!("not a lifecycle verb: {}", invocation.verb),
        )
    })?;

    let token = invocation
        .positional
        .first()
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "expected entry ID: empty body"))?;
    let uuid = uuid::Uuid::parse_str(token)
        .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("expected entry ID: {e}")))?;
    let id = EntryId(uuid);

    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    if entry.kind != EntryKind::Task {
        return Err(JsonRpcError::new(
            ERR_VALIDATION,
            format!(
                "{} only applies to lifecycle-bearing entries (got: {:?})",
                invocation.verb, entry.kind
            ),
        ));
    }

    entry.status = Some(new_status);
    entry.updated_hlc = state.clock.now();

    let entry_id = entry.id;
    let kind = entry.kind;
    let title = entry.title.clone();
    let body = entry.body.clone();

    state
        .storage
        .lock()
        .await
        .update(&entry)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;

    state.commit_change(EntryChange::Updated, &entry).await;

    Ok(IngestResponse::Committed {
        entry_id,
        kind,
        title,
        body,
    })
}
