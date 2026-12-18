//! Peer configuration and hybrid sync engine tunables.

use serde::{Deserialize, Serialize};

/// Configuration for a single remote `braintd` peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerConfig {
    /// Human-friendly peer label (e.g. `"homelab"`, `"laptop"`).
    pub name: String,
    /// Base HTTP/HTTPS URL of the peer daemon (e.g. `"http://homelab.tailnet.ts.net:7432"`).
    pub url: String,
    /// Optional bearer token used when authenticating to this peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_token: Option<String>,
    /// Lower numbers are contacted first (default `10`; set `0` for always-on homelab).
    #[serde(default = "default_priority")]
    pub priority: u8,
}

const fn default_priority() -> u8 {
    10
}

/// Runtime sync settings for [`crate::SyncEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub peers: Vec<PeerConfig>,
    /// Debounce window before pushing newly committed local ops over `/sync/v1/stream`.
    pub debounce_ms: u64,
    /// Periodic safety reconciliation interval across peers (default `300` seconds).
    pub reconcile_interval_secs: u64,
    /// Maximum ops returned in a single exchange batch.
    pub max_batch_ops: usize,
    /// Exponential reconnect backoff delays in seconds (`5 -> 15 -> 30 -> 60`).
    pub backoff_secs: Vec<u64>,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            peers: Vec::new(),
            debounce_ms: 200,
            reconcile_interval_secs: 300,
            max_batch_ops: 1000,
            backoff_secs: vec![5, 15, 30, 60],
        }
    }
}

/// Sort peers stably by priority ascending (homelab first), then name.
pub fn sort_peers_by_priority(peers: &mut [PeerConfig]) {
    peers.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.name.cmp(&b.name))
    });
}
