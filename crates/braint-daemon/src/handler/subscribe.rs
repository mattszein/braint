//! Subscribe / unsubscribe handlers.

use crate::{server::state::DaemonState, subscription::ConnectionId};
use braint_proto::{
    JsonRpcError, SubscribeRequest, SubscribeResponse, UnsubscribeRequest, UnsubscribeResponse,
};
use tokio::sync::mpsc;

pub async fn handle_subscribe(
    state: &DaemonState,
    req: SubscribeRequest,
    connection_id: ConnectionId,
    notify_tx: &mpsc::Sender<Vec<u8>>,
) -> Result<SubscribeResponse, JsonRpcError> {
    let (sub_id, mut rx) = state
        .subs
        .subscribe(req.topic, req.filter, connection_id)
        .await;

    let tx = notify_tx.clone();
    tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            if tx.send(bytes).await.is_err() {
                break;
            }
        }
    });

    Ok(SubscribeResponse {
        subscription_id: sub_id,
    })
}

pub async fn handle_unsubscribe(
    state: &DaemonState,
    req: UnsubscribeRequest,
) -> Result<UnsubscribeResponse, JsonRpcError> {
    state.subs.unsubscribe(req.subscription_id).await;
    Ok(UnsubscribeResponse {})
}
