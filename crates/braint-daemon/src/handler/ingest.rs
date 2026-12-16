//! Ingest handler — parse verb and commit immediately for all sources.

use crate::server::state::DaemonState;
use braint_core::parse_verb;
use braint_proto::{
    ERR_PARSE, ERR_STORAGE, EntryChange, EntryId, EntryKind, IngestRequest, IngestResponse,
    JsonRpcError, PluginVerbRequest, PluginVerbResponse, TaskStatus,
};

fn is_legacy_lifecycle_verb(verb: &str) -> bool {
    matches!(verb, "done" | "cancel" | "block" | "unblock")
}

fn is_legacy_crud_verb(verb: &str) -> bool {
    matches!(
        verb,
        "view" | "update" | "delete" | "tag" | "untag" | "retype"
    )
}

/// Handle an ingest request: parse the verb, route to plugin or built-in handler.
pub async fn handle(
    state: &DaemonState,
    req: IngestRequest,
) -> Result<IngestResponse, JsonRpcError> {
    let invocation = parse_verb(&req.text)
        .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("parse error: {e}")))?;

    // If a plugin owns this verb, route there.
    if state.plugins.owns_verb(&invocation.verb) {
        let plugin_body = if !invocation.title.is_empty() {
            invocation.title.clone()
        } else {
            invocation.positional.join(" ")
        };

        // For `takes_entry_id` verbs, parse the first token as a UUID and fetch the entry.
        let current_entry = if state.plugins.verb_takes_entry_id(&invocation.verb) {
            let entry_id = parse_entry_id_from_body(&plugin_body)
                .map_err(|e| JsonRpcError::new(ERR_PARSE, format!("expected entry ID: {e}")))?;
            state
                .storage
                .lock()
                .await
                .get(entry_id)
                .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        } else {
            None
        };

        let plugin_req = PluginVerbRequest {
            verb: invocation.verb.clone(),
            body: plugin_body,
            tags: invocation.add_tags.clone(),
            current_entry,
        };

        let plugin_resp = state
            .plugins
            .route_verb(&invocation.verb, plugin_req)
            .await
            .map_err(|e| JsonRpcError::new(-32000, format!("plugin error: {e}")))?;

        return handle_plugin_response(state, plugin_resp).await;
    }

    // Lifecycle verb: done, cancel, block, unblock.
    if is_legacy_lifecycle_verb(&invocation.verb) {
        return super::mutate::handle(state, invocation).await;
    }

    // CRUD verb: view, update, delete, tag, untag, retype.
    if is_legacy_crud_verb(&invocation.verb) {
        return super::crud::handle(state, invocation).await;
    }

    // Built-in creation verb: kind must be Some (or legacy "capture" alias).
    let kind = invocation
        .kind
        .or_else(|| (invocation.verb == "capture").then_some(EntryKind::Idea))
        .ok_or_else(|| {
            JsonRpcError::new(ERR_PARSE, format!("unknown verb: {}", invocation.verb))
        })?;

    let hlc = state.clock.now();
    let status = if kind == EntryKind::Task {
        Some(invocation.status.unwrap_or(TaskStatus::Open))
    } else {
        None
    };

    let entry = braint_proto::Entry {
        id: EntryId::generate(),
        kind,
        title: invocation.title,
        body: invocation.body,
        status,
        created_hlc: hlc,
        updated_hlc: hlc,
        deleted_at: None,
        tags: invocation.add_tags,
    };

    let id: EntryId = entry.id;
    let kind = entry.kind;
    let title = entry.title.clone();
    let body = entry.body.clone();

    state
        .storage
        .lock()
        .await
        .save(&entry)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;

    state.commit_change(EntryChange::Created, &entry).await;

    Ok(IngestResponse::Committed {
        entry_id: id,
        kind,
        title,
        body,
    })
}

/// Parse the first whitespace-separated token of `body` as a UUID [`EntryId`].
fn parse_entry_id_from_body(body: &str) -> Result<braint_proto::EntryId, String> {
    let first_token = body.split_whitespace().next().ok_or("empty body")?;
    let uuid = uuid::Uuid::parse_str(first_token).map_err(|e| e.to_string())?;
    Ok(braint_proto::EntryId(uuid))
}

/// Persist a [`PluginVerbResponse`] to storage and notify subscribers.
async fn handle_plugin_response(
    state: &DaemonState,
    resp: PluginVerbResponse,
) -> Result<IngestResponse, JsonRpcError> {
    match resp {
        PluginVerbResponse::Create { entry } => {
            let id = entry.id;
            let kind = entry.kind;
            let title = entry.title.clone();
            let body = entry.body.clone();
            state
                .storage
                .lock()
                .await
                .save(&entry)
                .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;
            state.commit_change(EntryChange::Created, &entry).await;
            Ok(IngestResponse::Committed {
                entry_id: id,
                kind,
                title,
                body,
            })
        }
        PluginVerbResponse::Update { entry } => {
            let id = entry.id;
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
                entry_id: id,
                kind,
                title,
                body,
            })
        }
        PluginVerbResponse::Noop => Ok(IngestResponse::Committed {
            entry_id: EntryId(uuid::Uuid::nil()),
            kind: EntryKind::Idea,
            title: String::new(),
            body: String::new(),
        }),
    }
}
