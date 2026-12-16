//! Shared Document Service used by `/api/v1/documents/*` HTTP routes and `/mcp` tools.

use crate::docs::{extract_title_and_summary, infer_mime_type, sanitize_uri};
use crate::server::{error::ApiError, state::DaemonState};
use base64::Engine as _;
use braint_core::normalize_tag;
use braint_proto::{
    DeleteDocumentResponse, DocumentRef, DocumentRefId, EntityId, Hlc, LinkDirection,
    ListDocumentsQuery, SaveDocumentRequest, SearchQuery, WsEvent,
};
use std::collections::HashSet;

fn normalize_project_folder(raw: &str) -> Result<String, ApiError> {
    let norm = normalize_tag(&format!("project:{raw}"))
        .and_then(|t| t.strip_prefix("project:").map(str::to_string))
        .ok_or_else(|| ApiError::bad_request(format!("invalid project name '{raw}'")))?;
    Ok(norm)
}

/// Decode base64 bytes, store via resolved `DocumentProvider`, persist `DocumentRef` + `search_fts`
/// + `sync_ops`, optionally link to an entry, and broadcast `WsEvent`s.
pub async fn save_document(
    state: &DaemonState,
    actor: &str,
    req: SaveDocumentRequest,
) -> Result<DocumentRef, ApiError> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(req.content_base64.trim())
        .map_err(|e| ApiError::bad_request(format!("invalid content_base64: {e}")))?;

    let mut clean_uri = sanitize_uri(&req.uri).map_err(|e| ApiError::bad_request(e.to_string()))?;
    if let Some(ref proj) = req.project {
        let norm_proj = normalize_project_folder(proj)?;
        let prefix = format!("{norm_proj}/");
        if !clean_uri.starts_with(&prefix) {
            clean_uri = format!("{prefix}{clean_uri}");
        }
    }

    let mime = req
        .mime_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| infer_mime_type(&clean_uri));

    let provider = state
        .docs
        .resolve_provider(req.provider.as_deref(), &clean_uri, &mime)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    let meta = provider
        .put(&clean_uri, &bytes, &mime)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let (auto_title, auto_summary) = extract_title_and_summary(&meta.uri, &mime, &bytes);
    let title = req
        .title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or(auto_title);
    let summary = req
        .summary
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(auto_summary);

    let existing_id = state
        .storage
        .get_doc_ref_by_provider_uri(provider.id(), &meta.uri)?
        .map(|d| d.id);
    let doc_id = existing_id.unwrap_or_else(DocumentRefId::generate);

    let saved = state
        .storage
        .upsert_doc_ref(
            actor,
            DocumentRef {
                id: doc_id,
                provider: provider.id().to_string(),
                uri: meta.uri,
                title,
                mime_type: mime,
                content_hash: meta.content_hash,
                summary,
                updated_hlc: Hlc::ZERO,
                deleted_at: None,
            },
        )
        .await?;

    state.publish(WsEvent::DocRefUpserted { doc: saved.clone() });
    state.publish_latest_activity();

    if let Some(entry_id) = req.link_entry_id {
        if state.storage.get_entry(entry_id)?.is_none() {
            return Err(ApiError::not_found(format!("entry '{entry_id}' not found")));
        }
        let link = state
            .storage
            .add_link(
                actor,
                EntityId::from(entry_id),
                EntityId::from(saved.id),
                LinkDirection::RelatesTo,
            )
            .await?;
        state.publish(WsEvent::LinkAdded { link });
        state.publish_latest_activity();
    }

    Ok(saved)
}

/// Resolve a `DocumentRef` by UUID or hex prefix and load its bytes from its [`DocumentProvider`].
pub async fn read_document(
    state: &DaemonState,
    id_or_prefix: &str,
) -> Result<(DocumentRef, Vec<u8>), ApiError> {
    let id = state.resolve_doc_ref_id(id_or_prefix)?;
    let doc = state
        .storage
        .get_doc_ref(id)?
        .ok_or_else(|| ApiError::not_found(format!("document '{id_or_prefix}' not found")))?;

    let provider = state
        .docs
        .get_provider(&doc.provider)
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let bytes = provider.get(&doc.uri).await.map_err(|e| match e {
        crate::DaemonError::Storage(se) => ApiError::from(se),
        other => ApiError::internal(other.to_string()),
    })?;

    Ok((doc, bytes))
}

/// List active documents with optional provider, FTS5 query, and project filter.
pub fn list_documents(
    state: &DaemonState,
    query: &ListDocumentsQuery,
) -> Result<Vec<DocumentRef>, ApiError> {
    let mut docs = state
        .storage
        .list_doc_refs(query.provider.as_deref(), query.q.as_deref())?;

    if let Some(ref raw_proj) = query.project {
        let proj = normalize_project_folder(raw_proj)?;
        let prefix = format!("{proj}/");

        let proj_entries = state.storage.list_entries(&SearchQuery {
            project: Some(proj),
            ..Default::default()
        })?;
        let mut linked_doc_ids = HashSet::new();
        for entry in proj_entries {
            if let Ok(links) = state.storage.list_links(EntityId::from(entry.id)) {
                for l in links {
                    linked_doc_ids.insert(l.from.0);
                    linked_doc_ids.insert(l.to.0);
                }
            }
        }

        docs.retain(|d| d.uri.starts_with(&prefix) || linked_doc_ids.contains(&d.id.0));
    }

    Ok(docs)
}

/// Soft-delete a `DocumentRef` (preserving tombstones & activity log) and delete provider bytes.
pub async fn delete_document(
    state: &DaemonState,
    actor: &str,
    id_or_prefix: &str,
) -> Result<DeleteDocumentResponse, ApiError> {
    let id = state.resolve_doc_ref_id(id_or_prefix)?;
    let doc = state
        .storage
        .get_doc_ref(id)?
        .ok_or_else(|| ApiError::not_found(format!("document '{id_or_prefix}' not found")))?;

    if let Ok(provider) = state.docs.get_provider(&doc.provider) {
        let _ = provider.delete(&doc.uri).await;
    }

    let deleted_at = state.storage.delete_doc_ref(actor, id).await?;
    state.publish(WsEvent::DocRefDeleted { id, deleted_at });
    state.publish_latest_activity();

    Ok(DeleteDocumentResponse { id, deleted_at })
}
