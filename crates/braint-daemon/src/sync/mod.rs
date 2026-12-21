//! Daemon-side peer sync routes (`/sync/v1/*`, `/api/v1/sync/*`) and `SyncEngine` wiring.

use crate::config::DaemonConfig;
use crate::server::{error::ApiError, state::DaemonState};
use axum::{
    Json,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::IntoResponse,
};
use braint_proto::{
    DeviceId, DocumentRefId, EntryId, EntryLink, Hlc, SyncExchangeRequest, SyncExchangeResponse,
    SyncNowResponse, SyncOp, SyncOpKind, SyncStatusResponse, SyncStreamMessage, VectorWatermark,
    WsEvent,
};
use braint_storage::StorageHandle;
use braint_sync::engine::{SyncEngine, SyncEngineEvent};
use braint_sync::protocol::{DEFAULT_MAX_BATCH_OPS, handle_exchange, record_peer_sync};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

/// Start `SyncEngine` for `config.sync` and forward engine events to `events_tx`.
pub fn start_sync_engine(
    storage: &StorageHandle,
    config: &DaemonConfig,
    events_tx: broadcast::Sender<WsEvent>,
) -> SyncEngine {
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let engine = SyncEngine::start(storage.clone(), config.sync.clone(), Some(ev_tx));

    if tokio::runtime::Handle::try_current().is_ok() {
        let storage = storage.clone();
        tokio::spawn(async move {
            while let Some(ev) = ev_rx.recv().await {
                match ev {
                    SyncEngineEvent::RemoteOpsApplied(ops) => {
                        publish_remote_ops_as_ws_events(&storage, &events_tx, &ops);
                    }
                    SyncEngineEvent::StatusChanged(status) => {
                        let _ = events_tx.send(WsEvent::SyncStatus {
                            connected_peers: status.connected_peers,
                            total_peers: status.total_peers,
                            syncing: status.syncing,
                            last_sync_ms: status.last_sync_ms,
                        });
                    }
                }
            }
        });
    }

    engine
}

/// Broadcast applied remote [`SyncOp`]s onto the UI `/api/v1/events` WebSocket feed.
pub fn publish_remote_ops_as_ws_events(
    storage: &StorageHandle,
    events_tx: &broadcast::Sender<WsEvent>,
    ops: &[SyncOp],
) {
    for op in ops {
        match &op.kind {
            SyncOpKind::CreateEntry { .. } => {
                if let Ok(Some(entry)) = storage.get_entry(EntryId(op.entity_id.0)) {
                    let _ = events_tx.send(WsEvent::EntryCreated { entry });
                }
            }
            SyncOpKind::UpdateEntry { .. }
            | SyncOpKind::AddTag { .. }
            | SyncOpKind::RemoveTag { .. } => {
                if let Ok(Some(entry)) = storage.get_entry(EntryId(op.entity_id.0)) {
                    let _ = events_tx.send(WsEvent::EntryUpdated { entry });
                }
            }
            SyncOpKind::DeleteEntry => {
                let _ = events_tx.send(WsEvent::EntryDeleted {
                    id: EntryId(op.entity_id.0),
                    deleted_at: op.hlc,
                });
            }
            SyncOpKind::AddLink {
                from,
                to,
                link_type,
            } => {
                let _ = events_tx.send(WsEvent::LinkAdded {
                    link: EntryLink {
                        from: *from,
                        to: *to,
                        link_type: *link_type,
                        added_hlc: op.hlc,
                        removed_hlc: None,
                    },
                });
            }
            SyncOpKind::RemoveLink {
                from,
                to,
                link_type,
            } => {
                let _ = events_tx.send(WsEvent::LinkRemoved {
                    link: EntryLink {
                        from: *from,
                        to: *to,
                        link_type: *link_type,
                        added_hlc: Hlc::ZERO,
                        removed_hlc: Some(op.hlc),
                    },
                });
            }
            SyncOpKind::UpsertDocRef { .. } => {
                if let Ok(Some(doc)) = storage.get_doc_ref(DocumentRefId(op.entity_id.0)) {
                    let _ = events_tx.send(WsEvent::DocRefUpserted { doc });
                }
            }
            SyncOpKind::DeleteDocRef => {
                let _ = events_tx.send(WsEvent::DocRefDeleted {
                    id: DocumentRefId(op.entity_id.0),
                    deleted_at: op.hlc,
                });
            }
        }
    }
}

/// `GET /api/v1/sync/status` — current peer connection states & local watermark.
pub async fn get_sync_status(State(state): State<DaemonState>) -> Json<SyncStatusResponse> {
    Json(state.sync.status())
}

/// `POST /api/v1/sync/now` — trigger an immediate batch catch-up against all peers.
pub async fn trigger_sync_now(State(state): State<DaemonState>) -> Json<SyncNowResponse> {
    Json(state.sync.sync_now().await)
}

/// `POST /sync/v1/exchange` — P2P batch op exchange endpoint.
pub async fn sync_exchange(
    State(state): State<DaemonState>,
    Json(req): Json<SyncExchangeRequest>,
) -> Result<Json<SyncExchangeResponse>, ApiError> {
    let remote_device_id = req.device_id;
    let remote_watermark = req.watermark.clone();
    let max_batch = state.config.sync.max_batch_ops.max(1);

    let (resp, applied_ops) = handle_exchange(&state.storage, req, max_batch)
        .await
        .map_err(|e| ApiError::internal(format!("sync exchange failed: {e}")))?;

    let peer_label = remote_device_id.to_string();
    let _ = record_peer_sync(
        &state.storage,
        remote_device_id,
        &peer_label,
        None,
        &remote_watermark,
    )
    .await;

    if !applied_ops.is_empty() {
        publish_remote_ops_as_ws_events(&state.storage, &state.events_tx, &applied_ops);
    }

    Ok(Json(resp))
}

/// `GET /sync/v1/stream` — WebSocket live bidirectional op stream between peers.
pub async fn sync_stream(
    ws: WebSocketUpgrade,
    State(state): State<DaemonState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_sync_ws(socket, state))
}

async fn handle_sync_ws(mut socket: WebSocket, state: DaemonState) {
    let local_wm = match state.storage.get_watermark() {
        Ok(wm) => wm,
        Err(e) => {
            tracing::warn!("sync ws failed to load local watermark: {e}");
            return;
        }
    };
    let hello = SyncStreamMessage::Hello {
        device_id: state.device_id,
        watermark: local_wm,
    };
    if let Ok(json) = serde_json::to_string(&hello)
        && socket.send(Message::Text(json.into())).await.is_err()
    {
        return;
    }

    let max_batch = if state.config.sync.max_batch_ops == 0 {
        DEFAULT_MAX_BATCH_OPS
    } else {
        state.config.sync.max_batch_ops
    };
    let debounce_ms = state.config.sync.debounce_ms.max(25);

    let mut peer_wm = VectorWatermark::default();
    let mut peer_device: Option<DeviceId> = None;
    let mut ops_rx = state.storage.subscribe_ops();
    let mut debounce_pending = false;
    let debounce_sleep = tokio::time::sleep(Duration::from_millis(debounce_ms));
    tokio::pin!(debounce_sleep);

    loop {
        tokio::select! {
            changed = ops_rx.changed() => {
                if changed.is_ok() {
                    debounce_pending = true;
                    debounce_sleep
                        .as_mut()
                        .reset(tokio::time::Instant::now() + Duration::from_millis(debounce_ms));
                }
            }
            _ = &mut debounce_sleep, if debounce_pending => {
                debounce_pending = false;
                if let Ok(unseen) = state.storage.list_ops_since(&peer_wm, Some(max_batch))
                    && !unseen.is_empty()
                {
                    for op in &unseen {
                        peer_wm.advance(op.device_id, op.hlc);
                    }
                    let msg = SyncStreamMessage::Ops {
                        from_device: state.device_id,
                        ops: unseen,
                    };
                    if let Ok(json) = serde_json::to_string(&msg)
                        && socket.send(Message::Text(json.into())).await.is_err()
                    {
                        break;
                    }
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(txt))) => {
                        match serde_json::from_str::<SyncStreamMessage>(&txt) {
                            Ok(SyncStreamMessage::Hello { device_id, watermark }) => {
                                peer_device = Some(device_id);
                                peer_wm.merge(&watermark);
                                let _ = record_peer_sync(
                                    &state.storage,
                                    device_id,
                                    &device_id.to_string(),
                                    None,
                                    &peer_wm,
                                ).await;

                                if let Ok(unseen) = state.storage.list_ops_since(&peer_wm, Some(max_batch))
                                    && !unseen.is_empty()
                                {
                                    for op in &unseen {
                                        peer_wm.advance(op.device_id, op.hlc);
                                    }
                                    let msg = SyncStreamMessage::Ops {
                                        from_device: state.device_id,
                                        ops: unseen,
                                    };
                                    if let Ok(json) = serde_json::to_string(&msg)
                                        && socket.send(Message::Text(json.into())).await.is_err()
                                    {
                                        break;
                                    }
                                }
                            }
                            Ok(SyncStreamMessage::Ops { from_device, ops }) => {
                                peer_device.get_or_insert(from_device);
                                for op in &ops {
                                    peer_wm.advance(op.device_id, op.hlc);
                                }
                                let outcome = match state.storage.apply_remote_ops_detailed(ops).await {
                                    Ok(o) => o,
                                    Err(e) => {
                                        tracing::warn!("sync ws apply_remote_ops failed: {e}");
                                        break;
                                    }
                                };
                                let wm = state.storage.get_watermark().unwrap_or_default();
                                if let Some(pid) = peer_device {
                                    let _ = record_peer_sync(
                                        &state.storage,
                                        pid,
                                        &pid.to_string(),
                                        None,
                                        &peer_wm,
                                    ).await;
                                }
                                if !outcome.applied_ops.is_empty() {
                                    publish_remote_ops_as_ws_events(
                                        &state.storage,
                                        &state.events_tx,
                                        &outcome.applied_ops,
                                    );
                                }
                                let ack = SyncStreamMessage::Ack {
                                    device_id: state.device_id,
                                    watermark: wm,
                                    applied: outcome.applied,
                                };
                                if let Ok(json) = serde_json::to_string(&ack)
                                    && socket.send(Message::Text(json.into())).await.is_err()
                                {
                                    break;
                                }
                            }
                            Ok(SyncStreamMessage::Ack { watermark, .. }) => {
                                peer_wm.merge(&watermark);
                            }
                            Err(e) => {
                                tracing::debug!("ignoring malformed /sync/v1/stream msg: {e}");
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}
