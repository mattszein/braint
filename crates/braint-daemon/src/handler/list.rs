//! List handler — query existing entries with optional filter.

use crate::server::state::DaemonState;
use crate::subscription::filter::filter_matches;
use braint_proto::{
    ActivityNotification, ERR_STORAGE, JsonRpcError, ListActivityRequest, ListActivityResponse,
    ListRequest, ListResponse, SubscriptionId,
};
use uuid::Uuid;

pub async fn handle(state: &DaemonState, req: ListRequest) -> Result<ListResponse, JsonRpcError> {
    let entries = state
        .storage
        .lock()
        .await
        .list(req.limit)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;

    // Apply filter client-side (storage returns all; filter is applied in memory for Phase 2).
    // Phase 4+: push filter into SQL for performance.
    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|e| filter_matches(&req.filter, e))
        .collect();

    Ok(ListResponse { entries: filtered })
}

pub async fn handle_activity(
    state: &DaemonState,
    req: ListActivityRequest,
) -> Result<ListActivityResponse, JsonRpcError> {
    let limit = req.limit.unwrap_or(100);
    let rows = state
        .storage
        .lock()
        .await
        .list_activity(limit)
        .map_err(|e| JsonRpcError::new(ERR_STORAGE, format!("storage error: {e}")))?;

    let notifs = rows
        .into_iter()
        .map(|r| ActivityNotification {
            subscription_id: SubscriptionId(Uuid::nil()),
            seq: r.seq,
            ts_ms: r.ts_ms,
            change: r.change,
            entry_id: r.entry_id,
            kind: r.kind,
            body_preview: r.body_preview,
            project: r.project,
        })
        .collect();

    Ok(ListActivityResponse { rows: notifs })
}
