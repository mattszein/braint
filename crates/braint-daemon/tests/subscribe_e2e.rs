mod common;

use braint_daemon::server;
use braint_proto::{
    CreateEntryRequest, CreateLinkRequest, EntityId, EntryKind, LinkDirection, TagPatchRequest,
    WsEvent,
};
use std::time::Duration;
use tokio::net::TcpListener;

async fn recv_until<F>(
    rx: &mut braint_api::EventStream,
    timeout_ms: u64,
    mut pred: F,
) -> Option<WsEvent>
where
    F: FnMut(&WsEvent) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return None;
        }
        match tokio::time::timeout(deadline - now, rx.recv()).await {
            Ok(Some(ev)) if pred(&ev) => return Some(ev),
            Ok(Some(_)) => continue,
            Ok(None) | Err(_) => return None,
        }
    }
}

#[tokio::test]
async fn websocket_receives_live_crud_and_link_events() {
    let handle = common::spawn_test_daemon().await;
    let mut rx = handle.client.subscribe_events().unwrap();

    // Give WS handshake a moment.
    tokio::time::sleep(Duration::from_millis(80)).await;

    let a = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "WS idea A".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    let ev = recv_until(
        &mut rx,
        1000,
        |e| matches!(e, WsEvent::EntryCreated { entry } if entry.id == a.id),
    )
    .await;
    assert!(ev.is_some(), "expected EntryCreated event");

    handle
        .client
        .patch_tags(
            &a.id.to_string(),
            &TagPatchRequest {
                add: vec!["#ws".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    let ev = recv_until(&mut rx, 1000, |e| {
        matches!(e, WsEvent::EntryUpdated { entry } if entry.id == a.id && entry.has_tag("#ws"))
    })
    .await;
    assert!(ev.is_some(), "expected EntryUpdated event");

    let b = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "WS idea B".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    handle
        .client
        .add_link(&CreateLinkRequest {
            from: EntityId::from(a.id),
            to: EntityId::from(b.id),
            direction: LinkDirection::RelatesTo,
        })
        .await
        .unwrap();

    let ev = recv_until(
        &mut rx,
        1000,
        |e| matches!(e, WsEvent::LinkAdded { link } if link.from == EntityId::from(a.id)),
    )
    .await;
    assert!(ev.is_some(), "expected LinkAdded event");

    handle.client.delete_entry(&b.id.to_string()).await.unwrap();
    let ev = recv_until(
        &mut rx,
        1000,
        |e| matches!(e, WsEvent::EntryDeleted { id, .. } if *id == b.id),
    )
    .await;
    assert!(ev.is_some(), "expected EntryDeleted event");
}

#[tokio::test]
async fn websocket_client_automatically_reconnects_after_server_restart() {
    let handle = common::spawn_test_daemon().await;
    let mut rx = handle.client.subscribe_events().unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let first = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "Before restart".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    assert!(
        recv_until(&mut rx, 1000, |e| {
            matches!(e, WsEvent::EntryCreated { entry } if entry.id == first.id)
        })
        .await
        .is_some()
    );

    // Abort the running HTTP/WS server and restart a fresh listener on the same address.
    handle.task.abort();
    let _ = handle.task.await;
    tokio::time::sleep(Duration::from_millis(50)).await;

    let listener = TcpListener::bind(handle.bind_addr).await.unwrap();
    let restart_state = handle.state.clone();
    let restarted = tokio::spawn(async move {
        let _ = server::run(listener, restart_state).await;
    });

    // Wait past the 500ms initial reconnect backoff.
    tokio::time::sleep(Duration::from_millis(750)).await;

    let second = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "After reconnect".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    let ev = recv_until(
        &mut rx,
        1500,
        |e| matches!(e, WsEvent::EntryCreated { entry } if entry.id == second.id),
    )
    .await;
    assert!(ev.is_some(), "expected EntryCreated after WS reconnect");

    restarted.abort();
}

async fn recv_status_until<F>(
    rx: &mut braint_api::StatusEventStream,
    timeout_ms: u64,
    mut pred: F,
) -> Option<braint_api::WsStreamItem>
where
    F: FnMut(&braint_api::WsStreamItem) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return None;
        }
        match tokio::time::timeout(deadline - now, rx.recv()).await {
            Ok(Some(item)) if pred(&item) => return Some(item),
            Ok(Some(_)) => continue,
            Ok(None) | Err(_) => return None,
        }
    }
}

#[tokio::test]
async fn websocket_status_stream_emits_disconnected_and_reconnected_on_restart() {
    use braint_api::WsStreamItem;
    use tokio::net::TcpStream;

    let handle = common::spawn_test_daemon().await;
    let backend_addr = handle.bind_addr;

    // Put a tiny TCP relay in front of `braintd` so aborting a relay task sends a real
    // OS TCP FIN/close to the client (unlike aborting `axum::serve`, whose spawned
    // connection task keeps running until process exit).
    let front_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let front_addr = front_listener.local_addr().unwrap();
    let client = braint_api::BraintClient::new(format!("http://{front_addr}"));

    let (drop_tx, _) = tokio::sync::watch::channel(0u64);
    let relay_drop_tx = drop_tx.clone();
    let relay = tokio::spawn(async move {
        loop {
            let Ok((mut inbound, _)) = front_listener.accept().await else {
                break;
            };
            let mut rx = relay_drop_tx.subscribe();
            tokio::spawn(async move {
                let Ok(mut outbound) = TcpStream::connect(backend_addr).await else {
                    return;
                };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound) => {}
                    _ = rx.changed() => {}
                }
            });
        }
    });

    let mut rx = client.subscribe_events_with_status().unwrap();

    // 1. Initial connection reports reconnected == false.
    let initial = recv_status_until(&mut rx, 1000, |item| {
        matches!(item, WsStreamItem::Connected { reconnected: false })
    })
    .await;
    assert!(initial.is_some(), "expected initial Connected(false)");

    // 2. Drop the active TCP socket (simulating daemon crash/exit) -> triggers Disconnected.
    drop_tx.send(1).unwrap();
    let disconnected = recv_status_until(&mut rx, 1500, |item| {
        matches!(item, WsStreamItem::Disconnected)
    })
    .await;
    assert!(
        disconnected.is_some(),
        "expected Disconnected after TCP drop"
    );

    // 3. Client automatically reconnects -> triggers Connected(true) and resumes live events.
    let reconnected = recv_status_until(&mut rx, 2500, |item| {
        matches!(item, WsStreamItem::Connected { reconnected: true })
    })
    .await;
    assert!(
        reconnected.is_some(),
        "expected Connected(true) after reconnect"
    );

    let created = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "After status reconnect".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    let ev = recv_status_until(&mut rx, 1500, |item| {
        matches!(
            item,
            WsStreamItem::Event(WsEvent::EntryCreated { entry }) if entry.id == created.id
        )
    })
    .await;
    assert!(ev.is_some(), "expected EntryCreated after reconnect");

    relay.abort();
    handle.task.abort();
}
