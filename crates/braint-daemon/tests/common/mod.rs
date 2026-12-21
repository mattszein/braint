use braint_api::BraintClient;
use braint_daemon::{
    config::DaemonConfig,
    docs::local_fs::LocalFsProvider,
    docs::registry::{DocRouteRule, DocumentRegistry},
    docs::s3::S3Provider,
    plugin::PluginManager,
    server::{self, state::DaemonState},
};
use braint_proto::{DeviceId, EntryId};
use braint_storage::StorageHandle;
use object_store::memory::InMemory;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

#[allow(dead_code)]
pub struct TestDaemonHandle {
    pub base_url: String,
    pub bind_addr: SocketAddr,
    pub db_path: PathBuf,
    pub docs_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub device_id: DeviceId,
    pub state: DaemonState,
    pub client: BraintClient,
    pub task: JoinHandle<()>,
    pub _tempdir: tempfile::TempDir,
}

#[allow(dead_code)]
pub async fn spawn_test_daemon() -> TestDaemonHandle {
    spawn_test_daemon_with_options(vec![], None, None).await
}

#[allow(dead_code)]
pub async fn spawn_test_daemon_with_plugins(plugin_dirs: Vec<PathBuf>) -> TestDaemonHandle {
    spawn_test_daemon_with_options(plugin_dirs, None, None).await
}

#[allow(dead_code)]
pub async fn spawn_test_daemon_with_options(
    plugin_dirs: Vec<PathBuf>,
    auth_token: Option<String>,
    timezone: Option<String>,
) -> TestDaemonHandle {
    spawn_test_daemon_full(plugin_dirs, auth_token, timezone, false, vec![]).await
}

#[allow(dead_code)]
pub async fn spawn_test_daemon_with_s3_routes(routes: Vec<DocRouteRule>) -> TestDaemonHandle {
    spawn_test_daemon_full(vec![], None, None, true, routes).await
}

#[allow(dead_code)]
pub async fn spawn_test_daemon_full(
    plugin_dirs: Vec<PathBuf>,
    auth_token: Option<String>,
    timezone: Option<String>,
    enable_memory_s3: bool,
    doc_routes: Vec<DocRouteRule>,
) -> TestDaemonHandle {
    let tempdir = tempfile::Builder::new().prefix("braint").tempdir().unwrap();
    let db_path = tempdir.path().join("test.db");
    let docs_dir = tempdir.path().join("docs");
    let cache_dir = tempdir.path().join("doc_cache");
    std::fs::create_dir_all(&docs_dir).unwrap();

    let device_id = DeviceId::generate();
    let storage = StorageHandle::open(&db_path, device_id).unwrap();

    let plugins = PluginManager::load(&plugin_dirs).await.unwrap_or_else(|e| {
        eprintln!("warn: plugin load error: {e}");
        PluginManager::empty()
    });

    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let bind_addr = listener.local_addr().unwrap();
    let base_url = format!("http://{bind_addr}");

    let local = Arc::new(LocalFsProvider::new("local_fs", docs_dir.clone()));
    let mut registry = DocumentRegistry::new(local);
    if enable_memory_s3 {
        let mem_s3 = Arc::new(InMemory::new());
        let s3 = Arc::new(S3Provider::from_object_store(
            "s3",
            mem_s3,
            "braint-docs",
            Some(cache_dir.clone()),
        ));
        registry.register(s3);
    }
    if !doc_routes.is_empty() {
        registry.set_routes(doc_routes);
    }

    let config = DaemonConfig {
        bind: bind_addr,
        auth_token: auth_token.clone(),
        timezone,
        db_path: db_path.clone(),
        device_id_path: tempdir.path().join("device_id"),
        docs_dir: docs_dir.clone(),
        watch_docs: false,
        doc_routes: vec![],
        s3: None,
        data_dir: tempdir.path().to_path_buf(),
        plugin_dirs,
        sync: Default::default(),
    };

    let state = DaemonState::with_docs(storage, device_id, config, plugins, registry);
    let server_state = state.clone();
    let task = tokio::spawn(async move {
        let _ = server::run(listener, server_state).await;
    });

    let mut client = BraintClient::new(&base_url).with_actor("test");
    if let Some(tok) = auth_token {
        client = client.with_token(tok);
    }

    TestDaemonHandle {
        base_url,
        bind_addr,
        db_path,
        docs_dir,
        cache_dir,
        device_id,
        state,
        client,
        task,
        _tempdir: tempdir,
    }
}

/// Count active (non-tombstoned) rows in `entries` matching `entry_id`.
#[allow(dead_code)]
pub fn query_active_count(db_path: &Path, entry_id: EntryId) -> i64 {
    let conn = rusqlite::Connection::open(db_path).unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE id = ?1 AND deleted_hlc IS NULL",
        [entry_id.0.as_bytes().as_slice()],
        |row| row.get(0),
    )
    .unwrap()
}

/// Returns the path to the `braint-plugin-hello` binary from `target/debug/`.
#[allow(dead_code)]
pub fn hello_plugin_path() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
    workspace_root
        .join("target")
        .join("debug")
        .join("braint-plugin-hello")
}
