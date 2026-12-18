use braint_daemon::{
    config::{DaemonConfig, load_or_create_device_id},
    docs::local_fs,
    plugin::PluginManager,
    scheduler,
    server::{self, state::DaemonState},
};
use braint_storage::StorageHandle;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let config = DaemonConfig::from_env_and_file()?;
    std::fs::create_dir_all(&config.data_dir)?;
    std::fs::create_dir_all(&config.docs_dir)?;

    let device_id = load_or_create_device_id(&config.device_id_path)?;
    let storage = StorageHandle::open(&config.db_path, device_id)?;
    let docs = config.build_doc_registry()?;

    // Load plugins from configured directories.
    let plugins = PluginManager::load(&config.plugin_dirs)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("plugin load error: {e}");
            PluginManager::empty()
        });

    let state = DaemonState::with_docs(storage, device_id, config.clone(), plugins, docs);

    let listener = TcpListener::bind(config.bind).await?;
    tracing::info!("daemon listening on http://{}", listener.local_addr()?);

    // Spawn the recurring task scheduler in the background.
    tokio::spawn(scheduler::run(state.clone()));

    // Spawn debounced local_fs document watcher when enabled.
    let watcher_handle = if config.watch_docs {
        match local_fs::spawn_watcher(
            config.docs_dir.clone(),
            "local_fs".to_string(),
            state.clone(),
        ) {
            Ok(h) => Some(h),
            Err(e) => {
                tracing::warn!("document watcher failed to start: {e}");
                None
            }
        }
    } else {
        None
    };

    let res = server::run(listener, state.clone()).await;
    if let Some(h) = watcher_handle {
        h.abort();
    }
    state.sync.shutdown();
    state.plugins.shutdown().await;
    res
}
