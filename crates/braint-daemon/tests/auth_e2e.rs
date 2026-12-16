mod common;

use braint_api::{ApiError, BraintClient};
use braint_daemon::config::DaemonConfig;
use braint_proto::{CreateEntryRequest, EntryKind, SearchQuery, WsEvent};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

#[tokio::test]
async fn bearer_token_enforced_on_api_routes_while_health_is_open() {
    let handle =
        common::spawn_test_daemon_with_options(vec![], Some("secret-token-123".into()), None).await;

    // Unauthenticated client can hit /health
    let unauth = BraintClient::new(&handle.base_url);
    let health = unauth.health().await.expect("/health should stay public");
    assert_eq!(health.status, "ok");

    // Unauthenticated /api/v1/entries must return 401
    let err = unauth
        .list_entries(&SearchQuery::default())
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::Api { status: 401, .. }),
        "expected 401 without token, got {err:?}"
    );

    // Wrong token must return 401
    let wrong = BraintClient::new(&handle.base_url).with_token("wrong-token");
    let err = wrong
        .list_entries(&SearchQuery::default())
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::Api { status: 401, .. }),
        "expected 401 with wrong token, got {err:?}"
    );

    // Valid token succeeds for REST and WebSocket (/api/v1/events)
    let mut rx = handle.client.subscribe_events().unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let entry = handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Idea,
            title: "Authed entry".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .expect("authed create_entry");

    let ws_msg = tokio::time::timeout(Duration::from_millis(1000), rx.recv())
        .await
        .expect("ws timeout")
        .expect("ws closed");
    assert!(matches!(
        ws_msg,
        WsEvent::EntryCreated { entry: e } if e.id == entry.id
    ));
}

#[tokio::test]
async fn websocket_accepts_query_token_when_header_not_used() {
    let handle =
        common::spawn_test_daemon_with_options(vec![], Some("ws-query-tok".into()), None).await;

    let ws_base = handle.base_url.replacen("http://", "ws://", 1);
    let url = format!("{ws_base}/api/v1/events?token=ws-query-tok");
    let (stream, _resp) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WS with ?token= should authenticate");
    drop(stream);

    let bad_url = format!("{ws_base}/api/v1/events?token=wrong");
    assert!(
        tokio_tungstenite::connect_async(&bad_url).await.is_err(),
        "WS with wrong ?token= should be rejected"
    );
}

#[test]
fn non_loopback_bind_requires_auth_token_and_validates_tz() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = DaemonConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)), 7432),
        auth_token: None,
        timezone: None,
        data_dir: dir.path().to_path_buf(),
        db_path: dir.path().join("braint.db"),
        device_id_path: dir.path().join("device_id"),
        plugin_dirs: vec![],
    };
    assert!(cfg.validate().is_err());

    let authed_bad_tz = DaemonConfig {
        auth_token: Some("tok".into()),
        timezone: Some("Mars/Olympus_Mons".into()),
        ..cfg.clone()
    };
    assert!(authed_bad_tz.validate().is_err());

    let valid = DaemonConfig {
        auth_token: Some("tok".into()),
        timezone: Some("America/Argentina/Buenos_Aires".into()),
        ..cfg
    };
    assert!(valid.validate().is_ok());
}
