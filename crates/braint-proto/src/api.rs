//! Typed REST and WebSocket DTOs for `braintd` (`/api/v1/*`).

use crate::{
    DeviceId, DocumentRef, DocumentRefId, EntityId, Entry, EntryId, EntryKind, EntryLink, Hlc,
    LinkDirection, TaskStatus,
};
use serde::{Deserialize, Serialize};

/// Response for `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub device_id: DeviceId,
}

/// Response for `DELETE /api/v1/entries/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteEntryResponse {
    pub id: EntryId,
    pub deleted_at: Hlc,
}

/// Response for `DELETE /api/v1/links`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlinkResponse {
    pub removed: bool,
}

/// Save/upload a document into a Document Provider (`POST /api/v1/documents`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveDocumentRequest {
    pub uri: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    pub content_base64: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub link_entry_id: Option<EntryId>,
}

/// Document metadata paired with base64-encoded bytes (`GET /api/v1/documents/{id}/content`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentContentResponse {
    pub doc: DocumentRef,
    pub content_base64: String,
}

/// Response for `DELETE /api/v1/documents/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteDocumentResponse {
    pub id: DocumentRefId,
    pub deleted_at: Hlc,
}

/// Query parameters for `GET /api/v1/documents`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDocumentsQuery {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub q: Option<String>,
}

/// Typed outcome returned by `POST /api/v1/ingest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum IngestOutcome {
    Entry {
        entry: Entry,
    },
    Deleted {
        id: EntryId,
        deleted_at: Hlc,
    },
    Linked {
        link: EntryLink,
    },
    Unlinked {
        from: EntityId,
        to: EntityId,
        removed: bool,
    },
    Noop,
}

/// Create a new core entry (`POST /api/v1/entries`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateEntryRequest {
    pub kind: EntryKind,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub status: Option<TaskStatus>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Patch an existing entry (`PATCH /api/v1/entries/:id`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateEntryRequest {
    #[serde(default)]
    pub kind: Option<EntryKind>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub status: Option<Option<TaskStatus>>,
}

/// Add and/or remove tags on an entry (`PATCH /api/v1/entries/:id/tags`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagPatchRequest {
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
}

/// Create a link using a canonical or inverse direction (`POST /api/v1/links`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateLinkRequest {
    pub from: EntityId,
    pub to: EntityId,
    pub direction: LinkDirection,
}

/// Structured query parameters for `GET /api/v1/search` and `braint-storage` queries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub kind: Option<EntryKind>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub status: Option<TaskStatus>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub untriaged: bool,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub since_hlc: Option<Hlc>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Combined entry + document search response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResponse {
    pub entries: Vec<Entry>,
    pub documents: Vec<DocumentRef>,
}

/// Append-only activity log row (`GET /api/v1/activity`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRecord {
    pub seq: i64,
    pub ts_ms: i64,
    pub device_id: DeviceId,
    pub actor: String,
    pub change_type: String,
    pub entity_id: EntityId,
    pub summary: String,
}

/// Query parameters for `GET /api/v1/activity`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListActivityQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub before_seq: Option<i64>,
}

/// Human shorthand verb capture payload (`POST /api/v1/ingest`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestTextRequest {
    pub text: String,
    #[serde(default)]
    pub focus_project: Option<String>,
}

/// Live WebSocket delta event emitted on `/api/v1/events`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WsEvent {
    EntryCreated {
        entry: Entry,
    },
    EntryUpdated {
        entry: Entry,
    },
    EntryDeleted {
        id: crate::EntryId,
        deleted_at: Hlc,
    },
    LinkAdded {
        link: EntryLink,
    },
    LinkRemoved {
        link: EntryLink,
    },
    DocRefUpserted {
        doc: DocumentRef,
    },
    DocRefDeleted {
        id: crate::DocumentRefId,
        deleted_at: Hlc,
    },
    Activity {
        record: ActivityRecord,
    },
    SyncStatus {
        connected_peers: usize,
        total_peers: usize,
        syncing: bool,
        last_sync_ms: Option<i64>,
    },
}

/// Structured HTTP error payload returned by `/api/v1/*`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorResponse {
    pub code: String,
    pub message: String,
}
