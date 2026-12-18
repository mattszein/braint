//! Shared daemon state — cloned cheaply per request (all heavy fields are `Arc` or channel handles).

use crate::docs::local_fs::LocalFsProvider;
use crate::docs::registry::DocumentRegistry;
use crate::{config::DaemonConfig, plugin::PluginManager};
use braint_proto::{DeviceId, DocumentRefId, EntityId, EntryId, WsEvent};
use braint_storage::{StorageError, StorageHandle};
use braint_sync::SyncEngine;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Bounded broadcast capacity for `/api/v1/events` WebSocket subscribers.
const EVENT_CHANNEL_CAPACITY: usize = 1024;

/// All mutable state shared across HTTP handlers, MCP tools, WS subscribers, and background tasks.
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
    /// Active Document Provider registry (`local_fs`, optional `s3`, routing rules).
    pub docs: Arc<DocumentRegistry>,
    /// Hybrid P2P multi-device sync engine.
    pub sync: SyncEngine,
    /// Broadcast channel for live WebSocket events.
    pub events_tx: broadcast::Sender<WsEvent>,
}

impl DaemonState {
    /// Construct a new [`DaemonState`] with default [`DocumentRegistry`] built from `config`.
    pub fn new(
        storage: StorageHandle,
        device_id: DeviceId,
        config: DaemonConfig,
        plugins: PluginManager,
    ) -> Self {
        let docs = config.build_doc_registry().unwrap_or_else(|_| {
            DocumentRegistry::new(Arc::new(LocalFsProvider::new(
                "local_fs",
                config.docs_dir.clone(),
            )))
        });
        Self::with_docs(storage, device_id, config, plugins, docs)
    }

    /// Construct a new [`DaemonState`] with an explicit [`DocumentRegistry`].
    pub fn with_docs(
        storage: StorageHandle,
        device_id: DeviceId,
        config: DaemonConfig,
        plugins: PluginManager,
        docs: DocumentRegistry,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let sync = crate::sync::start_sync_engine(&storage, &config, events_tx.clone());
        Self {
            storage,
            device_id,
            config: Arc::new(config),
            plugins: Arc::new(plugins),
            docs: Arc::new(docs),
            sync,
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

    /// Resolve a full UUID or short hex prefix to an active [`DocumentRefId`].
    pub fn resolve_doc_ref_id(
        &self,
        id_or_prefix: &str,
    ) -> std::result::Result<DocumentRefId, StorageError> {
        let trimmed = id_or_prefix.trim();
        if let Ok(uuid) = uuid::Uuid::parse_str(trimmed) {
            return Ok(DocumentRefId(uuid));
        }
        self.storage.resolve_doc_ref_id_prefix(trimmed)
    }

    /// Resolve a UUID or short hex prefix against active entries first, then document references.
    pub fn resolve_entity_id(
        &self,
        id_or_prefix: &str,
    ) -> std::result::Result<EntityId, StorageError> {
        let trimmed = id_or_prefix.trim();
        if let Ok(uuid) = uuid::Uuid::parse_str(trimmed) {
            return Ok(EntityId(uuid));
        }
        match self.storage.resolve_id_prefix(trimmed) {
            Ok(id) => Ok(EntityId::from(id)),
            Err(StorageError::NotFound(_)) => self
                .storage
                .resolve_doc_ref_id_prefix(trimmed)
                .map(EntityId::from),
            Err(other) => Err(other),
        }
    }
}
