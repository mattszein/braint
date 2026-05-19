//! Lifecycle mutation handler — done, cancel, block, unblock.

use crate::server::state::DaemonState;
use braint_core::VerbInvocation;
use braint_proto::{
    ERR_NOT_FOUND, ERR_PARSE, ERR_STORAGE, ERR_VALIDATION, EntryChange, EntryId, EntryKind,
    IngestResponse, JsonRpcError, PrincipalTag,
};

/// Map a lifecycle verb name to the new status string value.
fn verb_to_status(verb: &str) -> Option<&'static str> {
    match verb {
        "done" => Some("done"),
        "cancel" => Some("cancelled"),
        "block" => Some("blocked"),
        "unblock" => Some("open"),
        _ => None,
    }
}

/// Handle a lifecycle mutation verb (done, cancel, block, unblock).
///
/// Parses the first body token as an entry UUID, validates the entry is a Todo,
/// rewrites its `status:` principal tag, and publishes an `Updated` notification.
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

    let id = parse_entry_id(&invocation.body)
        .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("expected entry ID: {e}")))?;

    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    if entry.kind != EntryKind::Todo {
        return Err(JsonRpcError::new(
            ERR_VALIDATION,
            format!(
                "{} only applies to lifecycle-bearing entries (got: {:?})",
                invocation.verb, entry.kind
            ),
        ));
    }

    // Replace any existing status: tag — idempotent by design.
    entry
        .tags
        .principal
        .retain(|t| !matches!(t, PrincipalTag::Status(_)));
    entry
        .tags
        .principal
        .push(PrincipalTag::Status(new_status.to_string()));

    let hlc = state.clock.now();
    entry.last_modified_at = hlc;
    entry.last_modified_on_device = state.device_id;

    let entry_id = entry.id;
    let kind = entry.kind;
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
        body,
    })
}

fn parse_entry_id(body: &str) -> Result<EntryId, String> {
    let token = body.split_whitespace().next().ok_or("empty body")?;
    let uuid = uuid::Uuid::parse_str(token).map_err(|e| e.to_string())?;
    Ok(EntryId(uuid))
}
