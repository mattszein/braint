//! Hybrid background & foreground multi-device sync engine.
//!
//! Combines:
//! 1. Immediate catch-up on startup / reconnect / mobile foreground open.
//! 2. Persistent WebSocket (`/sync/v1/stream`) with debounced live op push on commit.
//! 3. Exponential backoff reconnect when peers are offline.
//! 4. Periodic safety reconcile (`reconcile_interval_secs`).

use crate::config::{PeerConfig, SyncConfig, sort_peers_by_priority};
use crate::error::{Result, SyncError};
use crate::protocol::{now_epoch_ms, record_peer_sync, sync_once_with_transport};
use crate::transport::{HttpSyncTransport, build_sync_ws_url};
use braint_proto::{
    DeviceId, Hlc, PeerConnectionState, PeerSyncOutcome, PeerSyncStatus, SyncNowResponse, SyncOp,
    SyncStatusResponse, SyncStreamMessage, VectorWatermark,
};
use braint_storage::StorageHandle;
use futures::{SinkExt, StreamExt};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

/// Live events emitted by [`SyncEngine`] to the daemon's UI WebSocket bridge.
#[derive(Debug, Clone)]
pub enum SyncEngineEvent {
    RemoteOpsApplied(Vec<SyncOp>),
    StatusChanged(SyncStatusResponse),
}

struct PeerRuntime {
    cfg: PeerConfig,
    device_id: Option<DeviceId>,
    state: PeerConnectionState,
    last_sync_ms: Option<i64>,
    last_error: Option<String>,
    last_pulled_hlc: Option<Hlc>,
    remote_watermark: VectorWatermark,
}

struct SyncEngineInner {
    storage: StorageHandle,
    config: SyncConfig,
    peers: RwLock<Vec<PeerRuntime>>,
    shutdown_tx: watch::Sender<bool>,
    event_tx: Option<mpsc::UnboundedSender<SyncEngineEvent>>,
}

/// Cloneable handle to the active sync engine.
#[derive(Clone)]
pub struct SyncEngine {
    inner: Arc<SyncEngineInner>,
}

impl SyncEngine {
    /// Start background sync workers for every configured peer.
    ///
    /// When `config.peers` is empty, zero background tasks are spawned.
    pub fn start(
        storage: StorageHandle,
        mut config: SyncConfig,
        event_tx: Option<mpsc::UnboundedSender<SyncEngineEvent>>,
    ) -> Self {
        sort_peers_by_priority(&mut config.peers);
        let stored_peers = storage.list_sync_peers().unwrap_or_default();

        let peers: Vec<PeerRuntime> = config
            .peers
            .iter()
            .cloned()
            .map(|cfg| {
                let matched = stored_peers.iter().find(|r| {
                    r.name == cfg.name || r.endpoint_url.as_deref() == Some(cfg.url.as_str())
                });
                PeerRuntime {
                    cfg,
                    device_id: matched.map(|m| m.device_id),
                    state: PeerConnectionState::Offline,
                    last_sync_ms: matched.and_then(|m| m.last_seen_ms),
                    last_error: None,
                    last_pulled_hlc: matched.map(|m| m.last_pulled_hlc),
                    remote_watermark: VectorWatermark::default(),
                }
            })
            .collect();

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let inner = Arc::new(SyncEngineInner {
            storage,
            config,
            peers: RwLock::new(peers),
            shutdown_tx,
            event_tx,
        });

        for idx in 0..inner.config.peers.len() {
            let worker_inner = Arc::clone(&inner);
            let rx = shutdown_rx.clone();
            tokio::spawn(async move {
                run_peer_worker(worker_inner, idx, rx).await;
            });
        }

        Self { inner }
    }

    /// Snapshot current aggregate and per-peer sync status.
    pub fn status(&self) -> SyncStatusResponse {
        self.inner.build_status_snapshot()
    }

    /// Signal all background peer tasks to stop cleanly.
    pub fn shutdown(&self) {
        let _ = self.inner.shutdown_tx.send(true);
    }

    /// Immediately run batch exchange against all configured peers (in priority order).
    pub async fn sync_now(&self) -> SyncNowResponse {
        let peers_snapshot: Vec<(usize, PeerConfig, VectorWatermark)> = {
            let guard = self.inner.peers.read().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.cfg.clone(), p.remote_watermark.clone()))
                .collect()
        };

        let mut results = Vec::with_capacity(peers_snapshot.len());
        let mut total_pulled = 0usize;
        let mut total_pushed = 0usize;

        for (idx, cfg, mut wm) in peers_snapshot {
            self.inner
                .set_peer_state(idx, PeerConnectionState::Syncing, None);
            let transport = HttpSyncTransport::new(cfg.url.clone(), cfg.auth_token.clone());
            match sync_once_with_transport(
                &self.inner.storage,
                &transport,
                &mut wm,
                self.inner.config.max_batch_ops,
            )
            .await
            {
                Ok(summary) => {
                    total_pulled += summary.pulled;
                    total_pushed += summary.pushed;
                    let _ = record_peer_sync(
                        &self.inner.storage,
                        summary.remote_device_id,
                        &cfg.name,
                        Some(&cfg.url),
                        &summary.remote_watermark,
                    )
                    .await;
                    self.inner.record_peer_success(
                        idx,
                        summary.remote_device_id,
                        summary.remote_watermark,
                    );
                    if !summary.applied_ops.is_empty() {
                        self.inner
                            .emit(SyncEngineEvent::RemoteOpsApplied(summary.applied_ops));
                    }
                    results.push(PeerSyncOutcome {
                        name: cfg.name,
                        url: cfg.url,
                        ok: true,
                        pulled: summary.pulled,
                        pushed: summary.pushed,
                        error: None,
                    });
                }
                Err(e) => {
                    let msg = e.to_string();
                    self.inner
                        .set_peer_state(idx, PeerConnectionState::Offline, Some(msg.clone()));
                    results.push(PeerSyncOutcome {
                        name: cfg.name,
                        url: cfg.url,
                        ok: false,
                        pulled: 0,
                        pushed: 0,
                        error: Some(msg),
                    });
                }
            }
        }

        SyncNowResponse {
            results,
            total_pulled,
            total_pushed,
        }
    }

    /// Stateless foreground sync helper intended for mobile/GUI foreground wakeups.
    ///
    /// Sorts `peers` by priority (homelab first), attempts HTTP exchange against each
    /// reachable peer until offline peers are skipped cleanly, and returns aggregate stats.
    pub async fn sync_foreground_once(
        storage: &StorageHandle,
        peers: &[PeerConfig],
    ) -> SyncNowResponse {
        let mut sorted = peers.to_vec();
        sort_peers_by_priority(&mut sorted);
        let mut results = Vec::with_capacity(sorted.len());
        let mut total_pulled = 0usize;
        let mut total_pushed = 0usize;

        for cfg in sorted {
            let mut wm = VectorWatermark::default();
            let transport = HttpSyncTransport::new(cfg.url.clone(), cfg.auth_token.clone());
            match sync_once_with_transport(storage, &transport, &mut wm, 1000).await {
                Ok(summary) => {
                    total_pulled += summary.pulled;
                    total_pushed += summary.pushed;
                    let _ = record_peer_sync(
                        storage,
                        summary.remote_device_id,
                        &cfg.name,
                        Some(&cfg.url),
                        &summary.remote_watermark,
                    )
                    .await;
                    results.push(PeerSyncOutcome {
                        name: cfg.name,
                        url: cfg.url,
                        ok: true,
                        pulled: summary.pulled,
                        pushed: summary.pushed,
                        error: None,
                    });
                }
                Err(e) => results.push(PeerSyncOutcome {
                    name: cfg.name,
                    url: cfg.url,
                    ok: false,
                    pulled: 0,
                    pushed: 0,
                    error: Some(e.to_string()),
                }),
            }
        }

        SyncNowResponse {
            results,
            total_pulled,
            total_pushed,
        }
    }
}

impl SyncEngineInner {
    fn emit(&self, ev: SyncEngineEvent) {
        if let Some(ref tx) = self.event_tx {
            let _ = tx.send(ev);
        }
    }

    fn build_status_snapshot(&self) -> SyncStatusResponse {
        let local_watermark = self.storage.get_watermark().unwrap_or_default();
        let guard = self.peers.read().unwrap_or_else(|e| e.into_inner());
        let peers: Vec<PeerSyncStatus> = guard
            .iter()
            .map(|p| PeerSyncStatus {
                name: p.cfg.name.clone(),
                url: p.cfg.url.clone(),
                priority: p.cfg.priority,
                device_id: p.device_id,
                state: p.state,
                last_sync_ms: p.last_sync_ms,
                last_error: p.last_error.clone(),
                last_pulled_hlc: p.last_pulled_hlc,
            })
            .collect();
        let connected_peers = peers
            .iter()
            .filter(|p| p.state != PeerConnectionState::Offline)
            .count();
        let syncing = peers
            .iter()
            .any(|p| p.state == PeerConnectionState::Syncing);
        let last_sync_ms = peers.iter().filter_map(|p| p.last_sync_ms).max();

        SyncStatusResponse {
            device_id: self.storage.device_id(),
            local_watermark,
            syncing,
            connected_peers,
            total_peers: peers.len(),
            last_sync_ms,
            peers,
        }
    }

    fn set_peer_state(&self, idx: usize, state: PeerConnectionState, err: Option<String>) {
        {
            let mut guard = self.peers.write().unwrap_or_else(|e| e.into_inner());
            if let Some(peer) = guard.get_mut(idx) {
                peer.state = state;
                if err.is_some() || state != PeerConnectionState::Offline {
                    peer.last_error = err;
                }
            }
        }
        self.emit(SyncEngineEvent::StatusChanged(self.build_status_snapshot()));
    }

    fn record_peer_success(
        &self,
        idx: usize,
        remote_device_id: DeviceId,
        remote_watermark: VectorWatermark,
    ) {
        let now = now_epoch_ms();
        {
            let mut guard = self.peers.write().unwrap_or_else(|e| e.into_inner());
            if let Some(peer) = guard.get_mut(idx) {
                peer.device_id = Some(remote_device_id);
                peer.remote_watermark.merge(&remote_watermark);
                let pulled_hlc = peer.remote_watermark.get(&remote_device_id);
                if pulled_hlc > Hlc::ZERO {
                    peer.last_pulled_hlc = Some(pulled_hlc);
                }
                peer.last_sync_ms = Some(now);
                peer.last_error = None;
                peer.state = PeerConnectionState::Online;
            }
        }
        self.emit(SyncEngineEvent::StatusChanged(self.build_status_snapshot()));
    }

    fn peer_config(&self, idx: usize) -> Option<(PeerConfig, VectorWatermark)> {
        let guard = self.peers.read().unwrap_or_else(|e| e.into_inner());
        guard
            .get(idx)
            .map(|p| (p.cfg.clone(), p.remote_watermark.clone()))
    }
}

async fn run_peer_worker(
    inner: Arc<SyncEngineInner>,
    idx: usize,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut backoff_idx = 0usize;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let Some((cfg, mut wm)) = inner.peer_config(idx) else {
            break;
        };

        inner.set_peer_state(idx, PeerConnectionState::Syncing, None);
        let transport = HttpSyncTransport::new(cfg.url.clone(), cfg.auth_token.clone());

        // Step 1: HTTP watermark catch-up.
        match sync_once_with_transport(
            &inner.storage,
            &transport,
            &mut wm,
            inner.config.max_batch_ops,
        )
        .await
        {
            Ok(summary) => {
                backoff_idx = 0;
                let _ = record_peer_sync(
                    &inner.storage,
                    summary.remote_device_id,
                    &cfg.name,
                    Some(&cfg.url),
                    &summary.remote_watermark,
                )
                .await;
                inner.record_peer_success(
                    idx,
                    summary.remote_device_id,
                    summary.remote_watermark.clone(),
                );
                if !summary.applied_ops.is_empty() {
                    inner.emit(SyncEngineEvent::RemoteOpsApplied(summary.applied_ops));
                }

                // Step 2: Persistent WS stream with live debounced push & safety reconcile.
                if let Err(e) =
                    run_ws_stream_session(&inner, idx, &cfg, &transport, &mut wm, &mut shutdown_rx)
                        .await
                    && !*shutdown_rx.borrow()
                {
                    tracing::debug!("peer '{}' stream ended: {e}", cfg.name);
                    inner.set_peer_state(idx, PeerConnectionState::Offline, Some(e.to_string()));
                }
            }
            Err(e) => {
                tracing::debug!("peer '{}' catch-up failed: {e}", cfg.name);
                inner.set_peer_state(idx, PeerConnectionState::Offline, Some(e.to_string()));
            }
        }

        if *shutdown_rx.borrow() {
            break;
        }

        let delays = if inner.config.backoff_secs.is_empty() {
            &[5u64][..]
        } else {
            &inner.config.backoff_secs[..]
        };
        let wait_secs = delays[backoff_idx.min(delays.len() - 1)];
        backoff_idx = (backoff_idx + 1).min(delays.len() - 1);

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
            _ = shutdown_rx.changed() => break,
        }
    }
}

async fn run_ws_stream_session(
    inner: &SyncEngineInner,
    idx: usize,
    cfg: &PeerConfig,
    transport: &HttpSyncTransport,
    remote_wm: &mut VectorWatermark,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<()> {
    let ws_url = build_sync_ws_url(&cfg.url)?;
    let mut req = ws_url
        .as_str()
        .into_client_request()
        .map_err(SyncError::WebSocket)?;
    if let Some(ref tok) = cfg.auth_token
        && let Ok(val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {tok}"))
    {
        req.headers_mut()
            .insert(reqwest::header::AUTHORIZATION, val);
    }

    let (ws_stream, _) = connect_async(req).await?;
    let (mut ws_sink, mut ws_read) = ws_stream.split();

    // Send Hello with local watermark.
    let hello = SyncStreamMessage::Hello {
        device_id: inner.storage.device_id(),
        watermark: inner.storage.get_watermark()?,
    };
    ws_sink
        .send(Message::Text(serde_json::to_string(&hello)?.into()))
        .await?;

    let mut ops_rx = inner.storage.subscribe_ops();
    let debounce_ms = inner.config.debounce_ms.max(25);
    let mut debounce_pending = false;
    let debounce_sleep = tokio::time::sleep(Duration::from_millis(debounce_ms));
    tokio::pin!(debounce_sleep);

    let reconcile_secs = inner.config.reconcile_interval_secs.max(5);
    let mut reconcile_tick = tokio::time::interval(Duration::from_secs(reconcile_secs));
    // Consume immediate first tick since we just ran HTTP catch-up right before connecting.
    reconcile_tick.tick().await;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    let _ = ws_sink.close().await;
                    return Ok(());
                }
            }
            changed = ops_rx.changed() => {
                if changed.is_ok() {
                    debounce_pending = true;
                    debounce_sleep.as_mut().reset(tokio::time::Instant::now() + Duration::from_millis(debounce_ms));
                }
            }
            _ = &mut debounce_sleep, if debounce_pending => {
                debounce_pending = false;
                let unseen = inner
                    .storage
                    .list_ops_since(remote_wm, Some(inner.config.max_batch_ops))?;
                if !unseen.is_empty() {
                    for op in &unseen {
                        remote_wm.advance(op.device_id, op.hlc);
                    }
                    let msg = SyncStreamMessage::Ops {
                        from_device: inner.storage.device_id(),
                        ops: unseen,
                    };
                    ws_sink.send(Message::Text(serde_json::to_string(&msg)?.into())).await?;
                }
            }
            _ = reconcile_tick.tick() => {
                let summary = sync_once_with_transport(
                    &inner.storage,
                    transport,
                    remote_wm,
                    inner.config.max_batch_ops,
                ).await?;
                let _ = record_peer_sync(
                    &inner.storage,
                    summary.remote_device_id,
                    &cfg.name,
                    Some(&cfg.url),
                    &summary.remote_watermark,
                ).await;
                inner.record_peer_success(idx, summary.remote_device_id, summary.remote_watermark);
                if !summary.applied_ops.is_empty() {
                    inner.emit(SyncEngineEvent::RemoteOpsApplied(summary.applied_ops));
                }
            }
            frame = ws_read.next() => {
                match frame {
                    Some(Ok(Message::Text(txt))) => {
                        match serde_json::from_str::<SyncStreamMessage>(&txt) {
                            Ok(SyncStreamMessage::Hello { device_id, watermark }) => {
                                remote_wm.merge(&watermark);
                                inner.record_peer_success(idx, device_id, watermark.clone());
                                let _ = record_peer_sync(
                                    &inner.storage,
                                    device_id,
                                    &cfg.name,
                                    Some(&cfg.url),
                                    &watermark,
                                ).await;
                                // Immediately push any local/transitive ops peer hasn't seen.
                                let unseen = inner
                                    .storage
                                    .list_ops_since(remote_wm, Some(inner.config.max_batch_ops))?;
                                if !unseen.is_empty() {
                                    for op in &unseen {
                                        remote_wm.advance(op.device_id, op.hlc);
                                    }
                                    let msg = SyncStreamMessage::Ops {
                                        from_device: inner.storage.device_id(),
                                        ops: unseen,
                                    };
                                    ws_sink.send(Message::Text(serde_json::to_string(&msg)?.into())).await?;
                                }
                            }
                            Ok(SyncStreamMessage::Ops { from_device, ops }) => {
                                for op in &ops {
                                    remote_wm.advance(op.device_id, op.hlc);
                                }
                                let outcome = inner.storage.apply_remote_ops_detailed(ops).await?;
                                let local_wm = inner.storage.get_watermark()?;
                                inner.record_peer_success(idx, from_device, remote_wm.clone());
                                let _ = record_peer_sync(
                                    &inner.storage,
                                    from_device,
                                    &cfg.name,
                                    Some(&cfg.url),
                                    remote_wm,
                                ).await;
                                if !outcome.applied_ops.is_empty() {
                                    inner.emit(SyncEngineEvent::RemoteOpsApplied(outcome.applied_ops));
                                }
                                let ack = SyncStreamMessage::Ack {
                                    device_id: inner.storage.device_id(),
                                    watermark: local_wm,
                                    applied: outcome.applied,
                                };
                                ws_sink.send(Message::Text(serde_json::to_string(&ack)?.into())).await?;
                            }
                            Ok(SyncStreamMessage::Ack { device_id, watermark, .. }) => {
                                remote_wm.merge(&watermark);
                                inner.record_peer_success(idx, device_id, watermark);
                            }
                            Err(e) => {
                                tracing::debug!("ignoring malformed sync stream message: {e}");
                            }
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        ws_sink.send(Message::Pong(p)).await?;
                    }
                    Some(Ok(Message::Pong(_))) => {}
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(Message::Binary(_))) | Some(Ok(Message::Frame(_))) => {}
                    Some(Err(e)) => return Err(SyncError::WebSocket(e)),
                }
            }
        }
    }
}
