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
