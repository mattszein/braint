//! Pure protocol helpers for batch `/sync/v1/exchange` and peer watermark persistence.

use crate::error::Result;
use crate::transport::SyncTransport;
use braint_proto::{
    DeviceId, Hlc, SyncExchangeRequest, SyncExchangeResponse, SyncOp, SyncPeerRecord,
    VectorWatermark,
};
use braint_storage::StorageHandle;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_MAX_BATCH_OPS: usize = 1000;
const MAX_EXCHANGE_ROUNDS: usize = 64;

/// Summary returned after converging one sync session against a peer.
#[derive(Debug, Clone)]
pub struct ExchangeSummary {
    pub remote_device_id: DeviceId,
    pub remote_watermark: VectorWatermark,
    pub pushed: usize,
    pub pulled: usize,
    pub applied_ops: Vec<SyncOp>,
}

/// Server-side handler for `POST /sync/v1/exchange`:
/// 1. Idempotently applies incoming `push_ops`.
/// 2. Computes updated local watermark.
/// 3. Queries unseen local/transitive ops since `req.watermark`.
pub async fn handle_exchange(
    storage: &StorageHandle,
    req: SyncExchangeRequest,
    max_batch: usize,
) -> Result<(SyncExchangeResponse, Vec<SyncOp>)> {
    let apply_out = if req.push_ops.is_empty() {
        Default::default()
    } else {
        storage.apply_remote_ops_detailed(req.push_ops).await?
    };

    let local_watermark = storage.get_watermark()?;
    let pull_ops = storage.list_ops_since(&req.watermark, Some(max_batch.max(1)))?;

    Ok((
        SyncExchangeResponse {
            device_id: storage.device_id(),
            watermark: local_watermark,
            pull_ops,
        },
        apply_out.applied_ops,
    ))
}

/// Client-side full convergence exchange over any [`SyncTransport`].
///
/// Loops across batches (up to `MAX_EXCHANGE_ROUNDS`) until both peers have zero unseen ops.
pub async fn sync_once_with_transport(
    storage: &StorageHandle,
    transport: &dyn SyncTransport,
    known_remote_watermark: &mut VectorWatermark,
    max_batch: usize,
) -> Result<ExchangeSummary> {
    let batch_limit = max_batch.max(1);
    let mut pushed_total = 0usize;
    let mut pulled_total = 0usize;
    let mut applied_ops = Vec::new();
    let mut remote_device_id = None;

    for _ in 0..MAX_EXCHANGE_ROUNDS {
        let local_watermark = storage.get_watermark()?;
        let push_ops = storage.list_ops_since(known_remote_watermark, Some(batch_limit))?;
        let push_len = push_ops.len();

        let resp = transport
            .exchange(SyncExchangeRequest {
                device_id: storage.device_id(),
                watermark: local_watermark,
                push_ops: push_ops.clone(),
            })
            .await?;

        remote_device_id = Some(resp.device_id);
        pushed_total += push_len;
        for op in &push_ops {
            known_remote_watermark.advance(op.device_id, op.hlc);
        }
        known_remote_watermark.merge(&resp.watermark);

        let pulled_len = resp.pull_ops.len();
        if pulled_len > 0 {
            let outcome = storage.apply_remote_ops_detailed(resp.pull_ops).await?;
            pulled_total += outcome.applied;
            applied_ops.extend(outcome.applied_ops);
        }

        let more_to_push = !storage
            .list_ops_since(known_remote_watermark, Some(1))?
            .is_empty();
        let more_to_pull = pulled_len >= batch_limit;
        if !more_to_push && !more_to_pull {
            break;
        }
    }

    Ok(ExchangeSummary {
        remote_device_id: remote_device_id.unwrap_or_else(DeviceId::generate),
        remote_watermark: known_remote_watermark.clone(),
        pushed: pushed_total,
        pulled: pulled_total,
        applied_ops,
    })
}

/// Record/update peer metadata and watermark in SQLite `sync_peers`.
pub async fn record_peer_sync(
    storage: &StorageHandle,
    device_id: DeviceId,
    name: &str,
    endpoint_url: Option<&str>,
    watermark: &VectorWatermark,
) -> Result<Hlc> {
    let remote_hlc = watermark.get(&device_id);
    storage
        .upsert_sync_peer(SyncPeerRecord {
            device_id,
            name: name.to_string(),
            endpoint_url: endpoint_url.map(ToString::to_string),
            last_pulled_hlc: remote_hlc,
            last_seen_ms: Some(now_epoch_ms()),
        })
        .await?;
    Ok(remote_hlc)
}

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
