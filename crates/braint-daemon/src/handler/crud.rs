//! CRUD mutation handler — view, update, delete, tag, untag.

use crate::server::state::DaemonState;
use braint_core::VerbInvocation;
use braint_proto::{
    ERR_NOT_FOUND, ERR_PARSE, ERR_STORAGE, EntryChange, EntryId, EntryKind, IngestResponse,
    JsonRpcError, PrincipalTag,
};

pub async fn handle(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    match invocation.verb.as_str() {
        "view" => handle_view(state, invocation).await,
        "update" => handle_update(state, invocation).await,
        "delete" => handle_delete(state, invocation).await,
        "tag" => handle_tag(state, invocation).await,
        "untag" => handle_untag(state, invocation).await,
        "retype" => handle_retype(state, invocation).await,
        _ => Err(JsonRpcError::new(
            ERR_PARSE,
            format!("unknown crud verb: {}", invocation.verb),
        )),
    }
}

/// Parse an entry ID from the first token of `body` (for verbs without `--`).
fn id_from_body(body: &str) -> Result<EntryId, JsonRpcError> {
    let tok = body
        .split_whitespace()
        .next()
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "expected entry ID"))?;
    parse_id(tok)
}

/// Parse an entry ID from `positional[0]` (for `update`, which requires `--`).
fn id_from_positional(positional: &[String]) -> Result<EntryId, JsonRpcError> {
    let tok = positional.first().ok_or_else(|| {
        JsonRpcError::new(
            ERR_PARSE,
            "expected entry ID before `--` (e.g. `update <id> -- new body`)",
        )
    })?;
    parse_id(tok)
}

fn parse_id(s: &str) -> Result<EntryId, JsonRpcError> {
    let uuid = uuid::Uuid::parse_str(s)
        .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("invalid entry ID '{s}': {e}")))?;
    Ok(EntryId(uuid))
}

fn parse_kind(s: &str) -> Result<EntryKind, JsonRpcError> {
    match s {
        "idea" => Ok(EntryKind::Idea),
        "todo" => Ok(EntryKind::Todo),
        "note" => Ok(EntryKind::Note),
        "capture" => Ok(EntryKind::Capture),
        _ => Err(JsonRpcError::new(
            ERR_PARSE,
            format!("unknown kind: '{s}' (valid: idea todo note capture)"),
        )),
    }
}

async fn handle_view(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_body(&invocation.body)?;
    let entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;
    Ok(IngestResponse::Committed {
        entry_id: entry.id,
        kind: entry.kind,
        body: entry.body,
    })
}

async fn handle_update(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    // With `--` separator: id from positional, new body from invocation.body.
    // Without separator: id from body first token, body unchanged (kind-only update).
    let (id, new_body) = if invocation.positional.is_empty() {
        let id = id_from_body(&invocation.body)?;
        (id, None)
    } else {
        let id = id_from_positional(&invocation.positional)?;
        let body = if invocation.body.is_empty() {
            None
        } else {
            Some(invocation.body.clone())
        };
        (id, body)
    };

    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    if let Some(body) = new_body {
        entry.body = body;
    }

    if let Some(new_kind) = invocation.tags.principal.iter().find_map(|t| {
        if let PrincipalTag::Kind(k) = t {
            Some(k.as_str())
        } else {
            None
        }
    }) {
        entry.kind = parse_kind(new_kind)?;
    }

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

async fn handle_retype(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let mut parts = invocation.body.split_whitespace();
    let id_str = parts
        .next()
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "retype: expected entry ID"))?;
    let kind_str = parts.next().ok_or_else(|| {
        JsonRpcError::new(ERR_PARSE, "retype: expected kind (idea todo note capture)")
    })?;

    let id = parse_id(id_str)?;
    let new_kind = parse_kind(kind_str)?;

    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    entry.kind = new_kind;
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

async fn handle_delete(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_body(&invocation.body)?;
    let entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    let entry_id = entry.id;
    let kind = entry.kind;
    let body = entry.body.clone();

    state
        .storage
        .lock()
        .await
        .delete(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;
    state.commit_change(EntryChange::Deleted, &entry).await;

    Ok(IngestResponse::Committed {
        entry_id,
        kind,
        body,
    })
}

async fn handle_tag(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_body(&invocation.body)?;
    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    // For principal tags: remove existing same-prefix tag, then append.
    for new_tag in &invocation.tags.principal {
        let prefix = new_tag.prefix();
        entry.tags.principal.retain(|t| t.prefix() != prefix);
        entry.tags.principal.push(new_tag.clone());
    }
    // For free tags: deduplicate by value.
    for new_free in &invocation.tags.free {
        if !entry.tags.free.contains(new_free) {
            entry.tags.free.push(new_free.clone());
        }
    }
    // Apply project assignment if provided.
    if invocation.project.is_some() {
        entry.project = invocation.project;
    }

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

async fn handle_untag(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_body(&invocation.body)?;
    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    // Clear project if requested.
    if invocation.project.is_some() {
        entry.project = None;
    }
    // Remove principal tags matching invocation.tags.principal (exact prefix:value match).
    for remove_tag in &invocation.tags.principal {
        entry
            .tags
            .principal
            .retain(|t| !(t.prefix() == remove_tag.prefix() && t.value() == remove_tag.value()));
    }
    // Remove free tags matching invocation.tags.free (exact value match).
    for remove_free in &invocation.tags.free {
        entry.tags.free.retain(|f| f != remove_free);
    }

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
