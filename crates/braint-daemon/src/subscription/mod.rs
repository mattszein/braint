//! Subscription manager — server-side pub/sub for entry change notifications.
//!
//! Clients subscribe with a topic + optional [`EntryFilter`] and receive JSON-RPC
//! notification frames. Scratch subscribers get [`EntryChangeNotification`] frames;
//! RecentActivity subscribers get [`ActivityNotification`] frames.

pub mod filter;

use braint_proto::{
    ActivityNotification, EntryChange, EntryChangeNotification, EntryFilter, JsonRpcNotification,
    METHOD_NOTIFY_ACTIVITY, METHOD_NOTIFY_ENTRY_CHANGED, SubscriptionId, SubscriptionTopic,
};
use std::collections::HashMap;
use tokio::sync::mpsc;
use uuid::Uuid;

/// Pre-serialised bytes sent to the connection writer for outbound notifications.
pub type NotifySender = mpsc::Sender<Vec<u8>>;
pub type NotifyReceiver = mpsc::Receiver<Vec<u8>>;

/// Opaque identifier for a single socket connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId(pub Uuid);

impl ConnectionId {
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }
}

struct SubscriptionEntry {
    topic: SubscriptionTopic,
    filter: EntryFilter,
    sender: NotifySender,
    connection_id: ConnectionId,
}

/// Manages all active subscriptions across all connections.
///
/// Cheaply cloneable — the inner state is wrapped in an `Arc`.
#[derive(Default)]
pub struct SubscriptionManager {
    subs: tokio::sync::RwLock<HashMap<SubscriptionId, SubscriptionEntry>>,
}

impl SubscriptionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a new subscription. Returns `(subscription_id, receiver)`.
    pub async fn subscribe(
        &self,
        topic: SubscriptionTopic,
        filter: EntryFilter,
        connection_id: ConnectionId,
    ) -> (SubscriptionId, NotifyReceiver) {
        let id = SubscriptionId::generate();
        let (tx, rx) = mpsc::channel(1024);
        self.subs.write().await.insert(
            id,
            SubscriptionEntry {
                topic,
                filter,
                sender: tx,
                connection_id,
            },
        );
        (id, rx)
    }

    pub async fn unsubscribe(&self, id: SubscriptionId) {
        self.subs.write().await.remove(&id);
    }

    pub async fn unregister_connection(&self, connection_id: ConnectionId) {
        self.subs
            .write()
            .await
            .retain(|_, e| e.connection_id != connection_id);
    }

    /// Push an `EntryChangeNotification` to all `Scratch` subscribers whose filter matches.
    pub async fn publish(&self, change: EntryChange, entry: &braint_proto::Entry) {
        let subs = self.subs.read().await;
        for (sub_id, sub) in subs.iter() {
            if sub.topic != SubscriptionTopic::Scratch {
                continue;
            }
            if !filter::filter_matches(&sub.filter, entry) {
                continue;
            }
            let notif = JsonRpcNotification::new(
                METHOD_NOTIFY_ENTRY_CHANGED,
                EntryChangeNotification {
                    subscription_id: *sub_id,
                    change,
                    entry: entry.clone(),
                },
            );
            if let Ok(bytes) = serde_json::to_vec(&notif) {
                let _ = sub.sender.try_send(bytes);
            }
        }
    }

    /// Push an `ActivityNotification` to all `RecentActivity` subscribers.
    pub async fn publish_activity(&self, notif_data: ActivityNotification) {
        let subs = self.subs.read().await;
        for (sub_id, sub) in subs.iter() {
            if sub.topic != SubscriptionTopic::RecentActivity {
                continue;
            }
            let notif = JsonRpcNotification::new(
                METHOD_NOTIFY_ACTIVITY,
                ActivityNotification {
                    subscription_id: *sub_id,
                    ..notif_data.clone()
                },
            );
            if let Ok(bytes) = serde_json::to_vec(&notif) {
                let _ = sub.sender.try_send(bytes);
            }
        }
    }
}
