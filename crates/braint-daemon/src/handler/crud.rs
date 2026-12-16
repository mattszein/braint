//! Transitional 0.1 CRUD mutation handler — view, update, delete, tag, untag, retype.

use crate::server::state::DaemonState;
use braint_core::VerbInvocation;
use braint_proto::{
    ERR_NOT_FOUND, ERR_PARSE, ERR_STORAGE, EntryChange, EntryId, EntryKind, IngestResponse,
    JsonRpcError,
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

fn id_from_positional(positional: &[String]) -> Result<EntryId, JsonRpcError> {
    let tok = positional
        .first()
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "expected entry ID"))?;
    parse_id(tok)
}

fn parse_id(s: &str) -> Result<EntryId, JsonRpcError> {
    let uuid = uuid::Uuid::parse_str(s)
        .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("invalid entry ID '{s}': {e}")))?;
    Ok(EntryId(uuid))
}

fn parse_kind(s: &str) -> Result<EntryKind, JsonRpcError> {
    match s {
        "idea" | "capture" => Ok(EntryKind::Idea),
        "task" | "todo" => Ok(EntryKind::Task),
        "note" => Ok(EntryKind::Note),
        _ => Err(JsonRpcError::new(
            ERR_PARSE,
            format!("unknown kind: '{s}' (valid: idea task note)"),
        )),
    }
}

async fn handle_view(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_positional(&invocation.positional)?;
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
        title: entry.title,
        body: entry.body,
    })
}

async fn handle_update(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_positional(&invocation.positional)?;
    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    if !invocation.title.is_empty() {
        entry.title = invocation.title.clone();
        entry.body = invocation.body.clone();
    }

    if let Some(kind_tag) = invocation
        .add_tags
        .iter()
        .find_map(|t| t.strip_prefix("kind:"))
    {
        entry.kind = parse_kind(kind_tag)?;
    }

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

async fn handle_retype(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id_str = invocation
        .positional
        .first()
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "retype: expected entry ID"))?;
    let kind_str = invocation
        .positional
        .get(1)
        .ok_or_else(|| JsonRpcError::new(ERR_PARSE, "retype: expected kind (idea task note)"))?;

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

async fn handle_delete(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_positional(&invocation.positional)?;
    let entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    let entry_id = entry.id;
    let kind = entry.kind;
    let title = entry.title.clone();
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
        title,
        body,
    })
}

async fn handle_tag(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_positional(&invocation.positional)?;
    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    if let Some(status) = invocation.status {
        entry.status = Some(status);
    }

    for tag in &invocation.add_tags {
        if let Some((prefix, _)) = tag.split_once(':')
            && prefix != "project"
        {
            let prefix_colon = format!("{prefix}:");
            entry.tags.retain(|t| !t.starts_with(&prefix_colon));
        }
        if !entry.tags.contains(tag) {
            entry.tags.push(tag.clone());
        }
    }

    for rem in &invocation.remove_tags {
        entry.tags.retain(|t| t != rem);
    }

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

async fn handle_untag(
    state: &DaemonState,
    invocation: VerbInvocation,
) -> Result<IngestResponse, JsonRpcError> {
    let id = id_from_positional(&invocation.positional)?;
    let mut entry = state
        .storage
        .lock()
        .await
        .get(id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {id}")))?;

    for remove_tag in &invocation.add_tags {
        entry.tags.retain(|t| t != remove_tag);
    }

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
