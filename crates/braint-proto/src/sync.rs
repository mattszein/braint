//! Multi-device HLC op-log and peer watermark exchange wire types.

use crate::{
    DeviceId, DocumentRef, EntityId, EntryKind, Hlc, LinkType, ParseEnumError, TaskStatus,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::str::FromStr;
use uuid::Uuid;

/// Unique UUIDv7 identifier for an immutable sync operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SyncOpId(pub Uuid);

impl SyncOpId {
    /// Generate a new time-ordered UUIDv7 operation ID.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }
}

impl std::fmt::Display for SyncOpId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Entity category targeted by a [`SyncOp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncEntityType {
    Entry,
    Tag,
    Link,
    DocRef,
}

impl SyncEntityType {
    /// Canonical SQLite storage name (`'entry' | 'tag' | 'link' | 'doc_ref'`).
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Tag => "tag",
            Self::Link => "link",
            Self::DocRef => "doc_ref",
        }
    }
}

impl std::fmt::Display for SyncEntityType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SyncEntityType {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "entry" => Ok(Self::Entry),
            "tag" => Ok(Self::Tag),
            "link" => Ok(Self::Link),
            "doc_ref" => Ok(Self::DocRef),
            other => Err(ParseEnumError(format!(
                "unknown sync entity type: '{other}'"
            ))),
        }
    }
}

/// Typed operation payload carried in `sync_ops.payload_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op_kind", rename_all = "snake_case")]
pub enum SyncOpKind {
    CreateEntry {
        kind: EntryKind,
        title: String,
        body: String,
        status: Option<TaskStatus>,
    },
    UpdateEntry {
        kind: Option<EntryKind>,
        title: Option<String>,
        body: Option<String>,
        status: Option<Option<TaskStatus>>,
    },
    DeleteEntry,
    AddTag {
        tag: String,
    },
    RemoveTag {
        tag: String,
    },
    AddLink {
        from: EntityId,
        to: EntityId,
        link_type: LinkType,
    },
    RemoveLink {
        from: EntityId,
        to: EntityId,
        link_type: LinkType,
    },
    UpsertDocRef {
        doc: DocumentRef,
    },
    DeleteDocRef,
}

impl SyncOpKind {
    /// Canonical operation kind string stored in `sync_ops.op_kind`.
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::CreateEntry { .. } => "create_entry",
            Self::UpdateEntry { .. } => "update_entry",
            Self::DeleteEntry => "delete_entry",
            Self::AddTag { .. } => "add_tag",
            Self::RemoveTag { .. } => "remove_tag",
            Self::AddLink { .. } => "add_link",
            Self::RemoveLink { .. } => "remove_link",
            Self::UpsertDocRef { .. } => "upsert_doc_ref",
            Self::DeleteDocRef => "delete_doc_ref",
        }
    }

    /// Corresponding entity type for this operation.
    pub const fn entity_type(&self) -> SyncEntityType {
        match self {
            Self::CreateEntry { .. } | Self::UpdateEntry { .. } | Self::DeleteEntry => {
                SyncEntityType::Entry
            }
            Self::AddTag { .. } | Self::RemoveTag { .. } => SyncEntityType::Tag,
            Self::AddLink { .. } | Self::RemoveLink { .. } => SyncEntityType::Link,
            Self::UpsertDocRef { .. } | Self::DeleteDocRef => SyncEntityType::DocRef,
        }
    }
}

/// Self-contained operation exchanged between peers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOp {
    pub op_id: SyncOpId,
    pub device_id: DeviceId,
    pub hlc: Hlc,
    pub entity_type: SyncEntityType,
    pub entity_id: EntityId,
    pub kind: SyncOpKind,
}

/// Per-origin-device maximum observed HLC watermark map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorWatermark {
    pub clocks: BTreeMap<DeviceId, Hlc>,
}

impl VectorWatermark {
    /// Highest HLC seen for `device`, or [`Hlc::ZERO`] if unseen.
    pub fn get(&self, device: &DeviceId) -> Hlc {
        self.clocks.get(device).copied().unwrap_or(Hlc::ZERO)
    }

    /// Advance the watermark for `device` monotonically to `max(current, hlc)`.
    pub fn advance(&mut self, device: DeviceId, hlc: Hlc) {
        self.clocks
            .entry(device)
            .and_modify(|cur| {
                if hlc > *cur {
                    *cur = hlc;
                }
            })
            .or_insert(hlc);
    }

    /// Merge another watermark pointwise (taking the maximum HLC per device).
    pub fn merge(&mut self, other: &VectorWatermark) {
        for (&device, &hlc) in &other.clocks {
            self.advance(device, hlc);
        }
    }
}

/// Peer-to-peer batch op exchange request (`POST /sync/v1/exchange`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExchangeRequest {
    pub device_id: DeviceId,
    pub watermark: VectorWatermark,
    pub push_ops: Vec<SyncOp>,
}

/// Peer-to-peer batch op exchange response (`POST /sync/v1/exchange`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExchangeResponse {
    pub device_id: DeviceId,
    pub watermark: VectorWatermark,
    pub pull_ops: Vec<SyncOp>,
}

/// WebSocket message exchanged over `/sync/v1/stream`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncStreamMessage {
    Hello {
        device_id: DeviceId,
        watermark: VectorWatermark,
    },
    Ops {
        from_device: DeviceId,
        ops: Vec<SyncOp>,
    },
    Ack {
        device_id: DeviceId,
        watermark: VectorWatermark,
        applied: usize,
    },
}

/// Persisted peer metadata row stored in SQLite `sync_peers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPeerRecord {
    pub device_id: DeviceId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    pub last_pulled_hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_ms: Option<i64>,
}

/// Live connection state of a configured sync peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PeerConnectionState {
    Online,
    Syncing,
    #[default]
    Offline,
}

/// Per-peer runtime + persisted sync status (`GET /api/v1/sync/status`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSyncStatus {
    pub name: String,
    pub url: String,
    pub priority: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<DeviceId>,
    pub state: PeerConnectionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_pulled_hlc: Option<Hlc>,
}

/// Aggregate node sync status (`GET /api/v1/sync/status`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatusResponse {
    pub device_id: DeviceId,
    pub local_watermark: VectorWatermark,
    pub syncing: bool,
    pub connected_peers: usize,
    pub total_peers: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_ms: Option<i64>,
    pub peers: Vec<PeerSyncStatus>,
}

/// Outcome of syncing against one peer during `POST /api/v1/sync/now`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSyncOutcome {
    pub name: String,
    pub url: String,
    pub ok: bool,
    pub pulled: usize,
    pub pushed: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Aggregate outcome of an immediate sync run (`POST /api/v1/sync/now`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncNowResponse {
    pub results: Vec<PeerSyncOutcome>,
    pub total_pulled: usize,
    pub total_pushed: usize,
}
