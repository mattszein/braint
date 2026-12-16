//! Per-connection handler: reads NDJSON lines, dispatches methods, writes responses and notifications.

use crate::{handler, server::state::DaemonState, subscription::ConnectionId};
use braint_proto::{
    IngestRequest, JsonRpcError, JsonRpcResponse, LinkRequest, ListActivityRequest,
    ListLinksRequest, ListRequest, METHOD_INGEST, METHOD_LINK, METHOD_LIST, METHOD_LIST_ACTIVITY,
    METHOD_LIST_LINKS, METHOD_SUBSCRIBE, METHOD_UNLINK, METHOD_UNSUBSCRIBE, SubscribeRequest,
    UnlinkRequest, UnsubscribeRequest,
};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

/// Drive a single client connection to completion.
///
/// Reads newline-delimited JSON-RPC (NDJSON) lines, dispatches to the appropriate
/// handler, and writes responses. Outbound subscription notifications are multiplexed
/// via an internal channel and written between request/response cycles.
pub async fn handle_connection(stream: UnixStream, state: DaemonState) -> anyhow::Result<()> {
    let connection_id = ConnectionId::generate();
    let (reader, writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut writer = BufWriter::new(writer);

    // Channel for outbound notifications from subscriptions to this connection's writer.
    let (notify_tx, mut notify_rx) = mpsc::channel::<Vec<u8>>(1024);

    loop {
        tokio::select! {
            line_result = lines.next_line() => {
                match line_result {
                    Ok(Some(line)) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        let response_bytes = dispatch(line.as_bytes(), &state, connection_id, &notify_tx).await;
                        writer.write_all(&response_bytes).await?;
                        writer.write_all(b"\n").await?;
                        writer.flush().await?;
                    }
                    Ok(None) => break,
                    Err(e) => return Err(e.into()),
                }
            }
            Some(notif_bytes) = notify_rx.recv() => {
                writer.write_all(&notif_bytes).await?;
                writer.write_all(b"\n").await?;
                writer.flush().await?;
            }
        }
    }

    state.subs.unregister_connection(connection_id).await;
    Ok(())
}

/// Deserialise and route a single JSON-RPC line to its handler. Always returns serialised bytes.
async fn dispatch(
    line: &[u8],
    state: &DaemonState,
    connection_id: ConnectionId,
    notify_tx: &mpsc::Sender<Vec<u8>>,
) -> Vec<u8> {
    let request: braint_proto::JsonRpcRequest<Value> = match serde_json::from_slice(line) {
        Ok(r) => r,
        Err(e) => {
            let err = JsonRpcResponse::<Value>::err(
                0,
                JsonRpcError::new(-32700, format!("parse error: {e}")),
            );
            return serde_json::to_vec(&err).unwrap_or_default();
        }
    };

    let id = request.id;
    let method = request.method.as_str();

    macro_rules! parse_params {
        ($T:ty) => {
            match serde_json::from_value::<$T>(request.params.clone()) {
                Ok(p) => p,
                Err(e) => {
                    let err = JsonRpcResponse::<Value>::err(
                        id,
                        JsonRpcError::new(-32602, format!("invalid params: {e}")),
                    );
                    return serde_json::to_vec(&err).unwrap_or_default();
                }
            }
        };
    }

    macro_rules! respond {
        ($result:expr) => {
            match $result {
                Ok(r) => serde_json::to_vec(&JsonRpcResponse::ok(id, r)).unwrap_or_default(),
                Err(e) => {
                    serde_json::to_vec(&JsonRpcResponse::<Value>::err(id, e)).unwrap_or_default()
                }
            }
        };
    }

    match method {
        METHOD_INGEST => {
            let req = parse_params!(IngestRequest);
            respond!(handler::ingest::handle(state, req).await)
        }
        METHOD_SUBSCRIBE => {
            let req = parse_params!(SubscribeRequest);
            respond!(
                handler::subscribe::handle_subscribe(state, req, connection_id, notify_tx).await
            )
        }
        METHOD_UNSUBSCRIBE => {
            let req = parse_params!(UnsubscribeRequest);
            respond!(handler::subscribe::handle_unsubscribe(state, req).await)
        }
        METHOD_LIST => {
            let req = parse_params!(ListRequest);
            respond!(handler::list::handle(state, req).await)
        }
        METHOD_LIST_ACTIVITY => {
            let req = parse_params!(ListActivityRequest);
            respond!(handler::list::handle_activity(state, req).await)
        }
        METHOD_LINK => {
            let req = parse_params!(LinkRequest);
            respond!(handler::link::handle_link(state, req).await)
        }
        METHOD_UNLINK => {
            let req = parse_params!(UnlinkRequest);
            respond!(handler::link::handle_unlink(state, req).await)
        }
        METHOD_LIST_LINKS => {
            let req = parse_params!(ListLinksRequest);
            respond!(handler::link::handle_list_links(state, req).await)
        }
        _ => {
            let err = JsonRpcResponse::<Value>::err(
                id,
                JsonRpcError::new(-32601, format!("method not found: {method}")),
            );
            serde_json::to_vec(&err).unwrap_or_default()
        }
    }
}
