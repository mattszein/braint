use braint_core::Clock;
use braint_daemon::{
    config::{DaemonConfig, load_or_create_device_id},
    plugin::PluginManager,
    scheduler,
    server::{self, state::DaemonState},
    storage::Storage,
};
use interprocess::local_socket::tokio::prelude::*;
use interprocess::local_socket::{GenericFilePath, ListenerOptions};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let config = DaemonConfig::from_env();

    std::fs::create_dir_all(&config.data_dir)?;
    // Remove stale socket from a previous run.
    let _ = std::fs::remove_file(&config.socket_path);

    let device_id = load_or_create_device_id(&config.device_id_path)?;
    let storage = Storage::open(&config.db_path)?;
    let clock = Clock::new(device_id);

    // Load plugins from configured directories.
    let plugins = PluginManager::load(&config.plugin_dirs)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("plugin load error: {e}");
            PluginManager::empty()
        });

    let state = DaemonState::new(storage, clock, device_id, config.clone(), plugins);

    let socket_str = config.socket_path.to_string_lossy().to_string();
    let name = socket_str.to_fs_name::<GenericFilePath>()?;
    let listener = ListenerOptions::new().name(name).create_tokio()?;

    tracing::info!("daemon listening on {:?}", config.socket_path);

    // Spawn the recurring task scheduler in the background.
    tokio::spawn(scheduler::run(state.clone()));

    server::run(listener, state).await
}
