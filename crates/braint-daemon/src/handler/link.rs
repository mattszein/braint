//! Entry-link handlers — link, unlink, list_links.

use crate::server::state::DaemonState;
use braint_proto::{
    ERR_NOT_FOUND, ERR_STORAGE, JsonRpcError, LinkRequest, LinkResponse, ListLinksRequest,
    ListLinksResponse, UnlinkRequest, UnlinkResponse,
};
use std::time::SystemTime;

pub async fn handle_link(
    state: &DaemonState,
    req: LinkRequest,
) -> Result<LinkResponse, JsonRpcError> {
    // Verify both entries exist.
    let storage = state.storage.lock().await;
    storage
        .get(req.from)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| {
            JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {}", req.from))
        })?;
    storage
        .get(req.to)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?
        .ok_or_else(|| JsonRpcError::new(ERR_NOT_FOUND, format!("entry not found: {}", req.to)))?;
    drop(storage);

    let created_at_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let lnk = braint_proto::EntryLink {
        from: req.from,
        to: req.to,
        link_type: req.link_type,
        created_at_ms,
    };

    state
        .storage
        .lock()
        .await
        .save_link(&lnk)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;

    Ok(LinkResponse {})
}

pub async fn handle_unlink(
    state: &DaemonState,
    req: UnlinkRequest,
) -> Result<UnlinkResponse, JsonRpcError> {
    state
        .storage
        .lock()
        .await
        .delete_link(req.from, req.to, req.link_type)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;
    Ok(UnlinkResponse {})
}

pub async fn handle_list_links(
    state: &DaemonState,
    req: ListLinksRequest,
) -> Result<ListLinksResponse, JsonRpcError> {
    let links = state
        .storage
        .lock()
        .await
        .list_links_for(req.entry_id)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;
    Ok(ListLinksResponse { links })
}
