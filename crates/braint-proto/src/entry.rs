//! Core entry, task status, and canonical directional link types.

use crate::Hlc;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use uuid::Uuid;

/// Error returned when parsing an enum string fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseEnumError(pub String);

impl std::fmt::Display for ParseEnumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ParseEnumError {}

fn short_hex(id: Uuid) -> String {
    id.simple().to_string().chars().take(8).collect()
}

/// Newtype wrapper around UUIDv7 for core entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct EntryId(pub Uuid);

impl EntryId {
    /// Generate a new time-ordered UUIDv7 entry ID.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }

    /// Short 8-character hex prefix for display.
    pub fn short(&self) -> String {
        short_hex(self.0)
    }
}

impl std::fmt::Display for EntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Newtype wrapper around UUIDv7 for document references.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct DocumentRefId(pub Uuid);

impl DocumentRefId {
    /// Generate a new time-ordered UUIDv7 document reference ID.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }

    /// Short 8-character hex prefix for display.
    pub fn short(&self) -> String {
        short_hex(self.0)
    }
}

impl std::fmt::Display for DocumentRefId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Polymorphic entity identifier (`EntryId` or `DocumentRefId`) used in links, sync ops, and activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct EntityId(pub Uuid);

impl EntityId {
    /// Short 8-character hex prefix for display.
    pub fn short(&self) -> String {
        short_hex(self.0)
    }

    /// Interpret this entity ID as an [`EntryId`].
    pub const fn as_entry_id(&self) -> EntryId {
        EntryId(self.0)
    }

    /// Interpret this entity ID as a [`DocumentRefId`].
    pub const fn as_doc_ref_id(&self) -> DocumentRefId {
        DocumentRefId(self.0)
    }
}

impl From<EntryId> for EntityId {
    fn from(id: EntryId) -> Self {
        Self(id.0)
    }
}

impl From<DocumentRefId> for EntityId {
    fn from(id: DocumentRefId) -> Self {
        Self(id.0)
    }
}

impl std::fmt::Display for EntityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Kind of a core entry (`task` or `note`, with legacy `"idea"` deserializing as `note`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Task,
    #[serde(alias = "idea")]
    Note,
}

impl EntryKind {
    /// Canonical lowercase string representation.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Note => "note",
        }
    }
}

impl std::fmt::Display for EntryKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EntryKind {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "task" | "todo" => Ok(Self::Task),
            "note" | "idea" => Ok(Self::Note),
            other => Err(ParseEnumError(format!("unknown entry kind: '{other}'"))),
        }
    }
}

/// Lifecycle state of a `Task` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Open,
    Doing,
    Blocked,
    Done,
    Cancelled,
}

impl TaskStatus {
    /// Canonical lowercase string representation.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Doing => "doing",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

impl std::fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskStatus {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "open" => Ok(Self::Open),
            "doing" => Ok(Self::Doing),
            "blocked" => Ok(Self::Blocked),
            "done" => Ok(Self::Done),
            "cancelled" | "canceled" => Ok(Self::Cancelled),
            other => Err(ParseEnumError(format!("unknown task status: '{other}'"))),
        }
    }
}

/// A lightweight core entry (`idea`, `task`, or `note`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub kind: EntryKind,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<TaskStatus>,
    pub created_hlc: Hlc,
    pub updated_hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<Hlc>,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Entry {
    /// Return all `project:<name>` memberships on this entry.
    pub fn projects(&self) -> Vec<&str> {
        self.tags
            .iter()
            .filter_map(|t| t.strip_prefix("project:"))
            .filter(|p| !p.is_empty())
            .collect()
    }

    /// Return the first `project:<name>` membership, if any.
    pub fn first_project(&self) -> Option<&str> {
        self.tags
            .iter()
            .filter_map(|t| t.strip_prefix("project:"))
            .find(|p| !p.is_empty())
    }

    /// Return the life/area scope (`scope:<name>`), excluding legacy `scope:always`.
    pub fn scope(&self) -> Option<&str> {
        self.tag_value("scope")
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("always"))
    }

    /// Return all categories (`category:<name>` or `cat:<name>`).
    pub fn categories(&self) -> Vec<&str> {
        self.tags
            .iter()
            .filter_map(|t| {
                t.strip_prefix("category:")
                    .or_else(|| t.strip_prefix("cat:"))
            })
            .filter(|c| !c.is_empty())
            .collect()
    }

    /// Return `true` when this entry should surface globally (`pin:always` or legacy `scope:always`).
    pub fn is_pinned_always(&self) -> bool {
        self.has_tag("pin:always") || self.has_tag("scope:always")
    }

    /// Return the value for a `prefix:value` tag (e.g., `"priority"` matches `"priority:high"`).
    pub fn tag_value(&self, prefix: &str) -> Option<&str> {
        self.tags.iter().find_map(|t| {
            let rest = t.strip_prefix(prefix)?;
            rest.strip_prefix(':')
        })
    }

    /// Return `true` if `tag` is present on this entry.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    /// Return `true` if this entry has been soft-deleted.
    pub const fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
}

/// Source of a legacy 0.1 ingest request (dropped when Phase 2 removes 0.1 JSON-RPC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cli,
}

/// Canonical directional link types stored in SQLite and sync ops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkType {
    ParentOf,
    Blocks,
    RelatesTo,
}

impl LinkType {
    /// Canonical lowercase string representation.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::ParentOf => "parent_of",
            Self::Blocks => "blocks",
            Self::RelatesTo => "relates_to",
        }
    }
}

impl std::fmt::Display for LinkType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LinkType {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "parent_of" | "parent-of" => Ok(Self::ParentOf),
            "blocks" => Ok(Self::Blocks),
            "relates_to" | "relates-to" => Ok(Self::RelatesTo),
            other => Err(ParseEnumError(format!("unknown link type: '{other}'"))),
        }
    }
}

/// Display / CLI helper covering both outgoing canonical links and derived inverse directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkDirection {
    ParentOf,
    ChildOf,
    Blocks,
    BlockedBy,
    RelatesTo,
}

impl LinkDirection {
    /// Derive the display direction for a stored canonical [`LinkType`].
    pub const fn from_link(link_type: LinkType, is_outgoing: bool) -> Self {
        match (link_type, is_outgoing) {
            (LinkType::ParentOf, true) => Self::ParentOf,
            (LinkType::ParentOf, false) => Self::ChildOf,
            (LinkType::Blocks, true) => Self::Blocks,
            (LinkType::Blocks, false) => Self::BlockedBy,
            (LinkType::RelatesTo, _) => Self::RelatesTo,
        }
    }

    /// Convert to canonical `(LinkType, swap_endpoints)`.
    ///
    /// When `swap_endpoints` is `true` (e.g. `ChildOf`, `BlockedBy`), callers swap
    /// `(from, to)` before storing so only canonical edges are persisted.
    pub const fn to_canonical(self) -> (LinkType, bool) {
        match self {
            Self::ParentOf => (LinkType::ParentOf, false),
            Self::ChildOf => (LinkType::ParentOf, true),
            Self::Blocks => (LinkType::Blocks, false),
            Self::BlockedBy => (LinkType::Blocks, true),
            Self::RelatesTo => (LinkType::RelatesTo, false),
        }
    }

    /// Canonical lowercase string representation.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::ParentOf => "parent_of",
            Self::ChildOf => "child_of",
            Self::Blocks => "blocks",
            Self::BlockedBy => "blocked_by",
            Self::RelatesTo => "relates_to",
        }
    }
}

impl std::fmt::Display for LinkDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LinkDirection {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "parent_of" | "parent-of" => Ok(Self::ParentOf),
            "child_of" | "child-of" => Ok(Self::ChildOf),
            "blocks" => Ok(Self::Blocks),
            "blocked_by" | "blocked-by" => Ok(Self::BlockedBy),
            "relates_to" | "relates-to" => Ok(Self::RelatesTo),
            other => Err(ParseEnumError(format!("unknown link direction: '{other}'"))),
        }
    }
}

/// A canonical directional link between two entities (entries or document references).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryLink {
    pub from: EntityId,
    pub to: EntityId,
    pub link_type: LinkType,
    pub added_hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_hlc: Option<Hlc>,
}
