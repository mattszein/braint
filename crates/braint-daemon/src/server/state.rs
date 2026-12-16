//! Shared daemon state — cloned cheaply per request (all heavy fields are `Arc` or channel handles).

use crate::{config::DaemonConfig, plugin::PluginManager};
use braint_proto::{DeviceId, EntryId, WsEvent};
use braint_storage::{StorageError, StorageHandle};
use std::sync::Arc;
use tokio::sync::broadcast;

/// Bounded broadcast capacity for `/api/v1/events` WebSocket subscribers.
const EVENT_CHANNEL_CAPACITY: usize = 1024;

/// All mutable state shared across HTTP handlers, WS subscribers, and background tasks.
#[derive(Clone)]
pub struct DaemonState {
    /// Standalone WAL+FTS5 SQLite storage handle.
    pub storage: StorageHandle,
    /// Stable identifier for this daemon instance.
    pub device_id: DeviceId,
    /// Runtime configuration.
    pub config: Arc<DaemonConfig>,
    /// Loaded subprocess plugin manager.
    pub plugins: Arc<PluginManager>,
    /// Broadcast channel for live WebSocket events.
    pub events_tx: broadcast::Sender<WsEvent>,
}

impl DaemonState {
    /// Construct a new [`DaemonState`].
    pub fn new(
        storage: StorageHandle,
        device_id: DeviceId,
        config: DaemonConfig,
        plugins: PluginManager,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        Self {
            storage,
            device_id,
            config: Arc::new(config),
            plugins: Arc::new(plugins),
            events_tx,
        }
    }

    /// Broadcast a [`WsEvent`] to all live `/api/v1/events` subscribers.
    pub fn publish(&self, event: WsEvent) {
        let _ = self.events_tx.send(event);
    }

    /// Broadcast the newest activity row (if any) after a local mutation.
    pub fn publish_latest_activity(&self) {
        if let Ok(mut rows) = self.storage.list_activity(1, None)
            && let Some(record) = rows.pop()
        {
            self.publish(WsEvent::Activity { record });
        }
    }

    /// Resolve a full UUID or short hex prefix to an active [`EntryId`].
    pub fn resolve_entry_id(
        &self,
        id_or_prefix: &str,
    ) -> std::result::Result<EntryId, StorageError> {
        let trimmed = id_or_prefix.trim();
        if let Ok(uuid) = uuid::Uuid::parse_str(trimmed) {
            return Ok(EntryId(uuid));
        }
        self.storage.resolve_id_prefix(trimmed)
    }
}
