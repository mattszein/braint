//! Shared daemon state — cloned cheaply per-connection (all heavy fields are `Arc`).

use crate::{
    config::DaemonConfig, plugin::PluginManager, storage::Storage,
    subscription::SubscriptionManager,
};
use braint_core::HlcClock;
use braint_proto::{ActivityNotification, DeviceId, EntryChange};
use std::sync::Arc;
use tokio::sync::Mutex;

/// All mutable state shared between connection handler tasks.
///
/// `Clone` is O(1) — all fields are `Arc`-wrapped.
#[derive(Clone)]
pub struct DaemonState {
    /// SQLite storage, guarded for concurrent access.
    pub storage: Arc<Mutex<Storage>>,
    /// Hybrid logical clock.
    pub clock: Arc<HlcClock>,
    /// Stable identifier for this daemon instance.
    pub device_id: DeviceId,
    /// Active subscriptions for entry-change notifications.
    pub subs: Arc<SubscriptionManager>,
    /// Runtime configuration (paths, TTLs, limits).
    pub config: Arc<DaemonConfig>,
    /// Loaded plugin manager.
    pub plugins: Arc<PluginManager>,
}

impl DaemonState {
    /// Record `change` in the activity log, notify Scratch subscribers, and notify
    /// RecentActivity subscribers. Errors from the activity write are logged but do
    /// not fail the request — the entry is already committed.
    pub async fn commit_change(&self, change: EntryChange, entry: &braint_proto::Entry) {
        let activity_row = {
            let mut storage = self.storage.lock().await;
            match storage.record_activity(change, entry) {
                Ok(()) => {
                    // Re-query the inserted row's seq so we can include it in the notification.
                    storage.last_activity_seq()
                }
                Err(e) => {
                    tracing::warn!("activity log write failed: {e}");
                    None
                }
            }
        };

        // Notify Scratch subscribers (existing behaviour).
        self.subs.publish(change, entry).await;

        // Notify RecentActivity subscribers with the activity row data.
        if let Some(seq) = activity_row {
            let ts_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            let body_preview: String = entry.title.chars().take(80).collect();
            let notif = ActivityNotification {
                subscription_id: braint_proto::SubscriptionId(uuid::Uuid::nil()),
                seq,
                ts_ms,
                change,
                entry_id: entry.id,
                kind: entry.kind,
                body_preview,
                project: entry.first_project().map(str::to_string),
            };
            self.subs.publish_activity(notif).await;
        }
    }

    /// Construct a new `DaemonState`, initialising all sub-components.
    pub fn new(
        storage: Storage,
        clock: HlcClock,
        device_id: DeviceId,
        config: DaemonConfig,
        plugins: PluginManager,
    ) -> Self {
        Self {
            storage: Arc::new(Mutex::new(storage)),
            clock: Arc::new(clock),
            device_id,
            subs: Arc::new(SubscriptionManager::new()),
            config: Arc::new(config),
            plugins: Arc::new(plugins),
        }
    }
}
