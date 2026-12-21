//! End-to-end integration tests for multi-daemon P2P sync (`/sync/v1/*` and `/api/v1/sync/*`).

use braint_api::BraintClient;
use braint_daemon::{
    config::DaemonConfig,
    docs::{local_fs::LocalFsProvider, registry::DocumentRegistry},
    plugin::PluginManager,
    server::{self, state::DaemonState},
};
use braint_proto::{
    CreateEntryRequest, DeviceId, EntryKind, SearchQuery, SyncExchangeRequest, TagPatchRequest,
    TaskStatus, VectorWatermark, WsEvent,
};
use braint_storage::StorageHandle;
use braint_sync::{PeerConfig, SyncConfig};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

struct RunningPeer {
    base_url: String,
    state: DaemonState,
    client: BraintClient,
    task: JoinHandle<()>,
}

impl Drop for RunningPeer {
    fn drop(&mut self) {
        self.state.sync.shutdown();
        self.task.abort();
    }
}

async fn spawn_peer_daemon(
    root: &Path,
    listener: TcpListener,
    device_id: DeviceId,
    auth_token: &str,
    peers: Vec<PeerConfig>,
) -> RunningPeer {
    let db_path = root.join("braint.db");
    let docs_dir = root.join("docs");
    std::fs::create_dir_all(&docs_dir).unwrap();

    let storage = StorageHandle::open(&db_path, device_id).unwrap();
    let bind_addr = listener.local_addr().unwrap();
    let base_url = format!("http://{bind_addr}");

    let local = Arc::new(LocalFsProvider::new("local_fs", docs_dir.clone()));
    let registry = DocumentRegistry::new(local);

    let config = DaemonConfig {
        bind: bind_addr,
        auth_token: Some(auth_token.to_string()),
        timezone: None,
        data_dir: root.to_path_buf(),
        db_path,
        device_id_path: root.join("device_id"),
        docs_dir,
        watch_docs: false,
        doc_routes: vec![],
        s3: None,
        plugin_dirs: vec![],
        sync: SyncConfig {
            peers,
            debounce_ms: 50,
            reconcile_interval_secs: 300,
            max_batch_ops: 1000,
            backoff_secs: vec![1],
        },
    };

    let state =
        DaemonState::with_docs(storage, device_id, config, PluginManager::empty(), registry);
    let server_state = state.clone();
    let task = tokio::spawn(async move {
        let _ = server::run(listener, server_state).await;
    });

    let client = BraintClient::new(&base_url)
        .with_token(auth_token)
        .with_actor("sync-e2e");

    RunningPeer {
        base_url,
        state,
        client,
        task,
    }
}

async fn bind_loopback() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

#[tokio::test]
async fn live_ws_sync_now_and_ui_ws_broadcast() {
    let tmp_a = tempfile::tempdir().unwrap();
    let tmp_b = tempfile::tempdir().unwrap();
    let token = "shared-sync-secret";

    let (listener_b, addr_b) = bind_loopback().await;
    let peer_b = spawn_peer_daemon(
        tmp_b.path(),
        listener_b,
        DeviceId::generate(),
        token,
        vec![],
    )
    .await;

    let (listener_a, _) = bind_loopback().await;
    let peer_a = spawn_peer_daemon(
        tmp_a.path(),
        listener_a,
        DeviceId::generate(),
        token,
        vec![PeerConfig {
            name: "homelab".to_string(),
            url: format!("http://{addr_b}"),
            auth_token: Some(token.to_string()),
            priority: 0,
        }],
    )
    .await;

    // Subscribe to Peer A's UI event stream before Peer B mutates state.
    let mut ui_events = peer_a.client.subscribe_events().unwrap();

    // Wait until Peer A's background worker completes initial catch-up & opens /sync/v1/stream.
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let st = peer_a.client.sync_status().await.unwrap();
            if st.connected_peers == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("peer A did not reach Online state for peer B in time");

    // Mutate Peer B locally -> Peer B pushes over /sync/v1/stream to Peer A automatically!
    let created_on_b = peer_b
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Verify live P2P sync".into(),
            body: "sent over /sync/v1/stream".into(),
            status: Some(TaskStatus::Open),
            tags: vec!["project:braint".into(), "#sync".into()],
        })
        .await
        .unwrap();

    // Verify Peer A's UI /api/v1/events WS receives WsEvent::EntryCreated.
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ui_events.recv().await {
                Some(WsEvent::EntryCreated { entry }) if entry.id == created_on_b.id => break,
                Some(_) => continue,
                None => panic!("UI event stream closed unexpectedly"),
            }
        }
    })
    .await
    .expect("peer A UI WS did not receive remote EntryCreated");

    // Now mutate Peer A and trigger explicit sync_now() -> verify Peer B pulls it immediately.
    let created_on_a = peer_a
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Note,
            title: "Note captured on laptop".into(),
            body: String::new(),
            status: None,
            tags: vec!["project:braint".into(), "#idea".into()],
        })
        .await
        .unwrap();

    let now_resp = peer_a.client.sync_now().await.unwrap();
    assert_eq!(now_resp.results.len(), 1);
    assert!(now_resp.results[0].ok);

    let on_b = peer_b
        .client
        .get_entry(&created_on_a.id.to_string())
        .await
        .unwrap();
    assert_eq!(on_b.title, "Note captured on laptop");
    assert!(on_b.tags.iter().any(|t| t == "#idea"));

    // Verify auth enforcement on /sync/v1/exchange and /api/v1/sync/status.
    let unauth_http = reqwest::Client::builder().no_proxy().build().unwrap();
    let status_res = unauth_http
        .get(format!("{}/api/v1/sync/status", peer_a.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(status_res.status(), reqwest::StatusCode::UNAUTHORIZED);

    let exchange_res = unauth_http
        .post(format!("{}/sync/v1/exchange", peer_b.base_url))
        .json(&SyncExchangeRequest {
            device_id: DeviceId::generate(),
            watermark: VectorWatermark::default(),
            push_ops: vec![],
        })
        .send()
        .await
        .unwrap();
    assert_eq!(exchange_res.status(), reqwest::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn offline_peer_restart_catchup_converges() {
    let tmp_a = tempfile::tempdir().unwrap();
    let tmp_b = tempfile::tempdir().unwrap();
    let token = "offline-catchup-token";

    let dev_a = DeviceId::generate();
    let dev_b = DeviceId::generate();

    let (listener_a, addr_a) = bind_loopback().await;
    let peer_a = spawn_peer_daemon(tmp_a.path(), listener_a, dev_a, token, vec![]).await;

    // Peer B starts online, writes one entry, syncs with Peer A, then shuts down.
    let (listener_b1, _) = bind_loopback().await;
    let peer_b1 = spawn_peer_daemon(
        tmp_b.path(),
        listener_b1,
        dev_b,
        token,
        vec![PeerConfig {
            name: "peer-a".to_string(),
            url: format!("http://{addr_a}"),
            auth_token: Some(token.to_string()),
            priority: 0,
        }],
    )
    .await;

    let initial_b = peer_b1
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Initial task from B".into(),
            body: String::new(),
            status: Some(TaskStatus::Open),
            tags: vec!["project:sync".into()],
        })
        .await
        .unwrap();

    let res1 = peer_b1.client.sync_now().await.unwrap();
    assert!(res1.results[0].ok);
    assert_eq!(
        peer_a
            .client
            .get_entry(&initial_b.id.to_string())
            .await
            .unwrap()
            .title,
        "Initial task from B"
    );

    // Peer B goes offline completely.
    drop(peer_b1);

    // Mutate Peer A while Peer B is offline.
    let offline_on_a = peer_a
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Task,
            title: "Created while B offline".into(),
            body: String::new(),
            status: Some(TaskStatus::Open),
            tags: vec!["project:sync".into()],
        })
        .await
        .unwrap();

    peer_a
        .client
        .patch_tags(
            &initial_b.id.to_string(),
            &TagPatchRequest {
                add: vec!["#triaged".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    // Restart Peer B with same data dir and device_id -> startup catch-up + sync_now pulls all missed ops.
    let (listener_b2, _) = bind_loopback().await;
    let peer_b2 = spawn_peer_daemon(
        tmp_b.path(),
        listener_b2,
        dev_b,
        token,
        vec![PeerConfig {
            name: "peer-a".to_string(),
            url: format!("http://{addr_a}"),
            auth_token: Some(token.to_string()),
            priority: 0,
        }],
    )
    .await;

    let res2 = peer_b2.client.sync_now().await.unwrap();
    assert!(res2.results[0].ok);

    let pulled_new = peer_b2
        .client
        .get_entry(&offline_on_a.id.to_string())
        .await
        .unwrap();
    assert_eq!(pulled_new.title, "Created while B offline");

    let updated_initial = peer_b2
        .client
        .get_entry(&initial_b.id.to_string())
        .await
        .unwrap();
    assert!(updated_initial.tags.iter().any(|t| t == "#triaged"));

    let entries_a = peer_a
        .client
        .list_entries(&SearchQuery::default())
        .await
        .unwrap();
    let entries_b = peer_b2
        .client
        .list_entries(&SearchQuery::default())
        .await
        .unwrap();
    assert_eq!(entries_a.len(), 2);
    assert_eq!(entries_b.len(), 2);
}
