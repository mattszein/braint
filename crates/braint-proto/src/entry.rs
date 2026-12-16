use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Newtype wrapper around UUIDv7. Always use this, never raw Uuid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct EntryId(pub Uuid);

impl EntryId {
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }
}

impl std::fmt::Display for EntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Idea,
    Task,
    Note,
}

/// Hybrid Logical Clock: (physical_ms, logical, device_id).
/// Lexicographic compare gives total ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridLogicalClock {
    pub physical_ms: u64,
    pub logical: u32,
    pub device_id: DeviceId,
}

/// Stable identifier for this daemon instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct DeviceId(pub Uuid);

impl DeviceId {
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }
}

/// An entry is the unit of capture in the system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub kind: EntryKind,
    pub body: String,
    pub created_at: HybridLogicalClock,
    pub created_on_device: DeviceId,
    pub last_modified_at: HybridLogicalClock,
    pub last_modified_on_device: DeviceId,
    pub project: Option<ProjectId>,
    pub tags: TagSet,
}

/// Free-form string project identifier. v2 may switch to Uuid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(transparent)]
pub struct ProjectId(pub String);

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A recognized structural tag. Serialized as "prefix:value" strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "k", content = "v")]
pub enum PrincipalTag {
    Status(String),
    Priority(String),
    When(String),
    Due(String),
    Scope(String),
    Recurring(String),
    Type(String),
    /// Carries a kind-change intent through the verb grammar (used by `update` and `retype`).
    /// Value is the serde snake_case name: "idea", "task", "note".
    Kind(String),
}

impl PrincipalTag {
    pub fn prefix(&self) -> &'static str {
        match self {
            Self::Status(_) => "status",
            Self::Priority(_) => "priority",
            Self::When(_) => "when",
            Self::Due(_) => "due",
            Self::Scope(_) => "scope",
            Self::Recurring(_) => "recurring",
            Self::Type(_) => "type",
            Self::Kind(_) => "kind",
        }
    }

    pub fn value(&self) -> &str {
        match self {
            Self::Status(v)
            | Self::Priority(v)
            | Self::When(v)
            | Self::Due(v)
            | Self::Scope(v)
            | Self::Recurring(v)
            | Self::Type(v)
            | Self::Kind(v) => v,
        }
    }
}

impl std::fmt::Display for PrincipalTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.prefix(), self.value())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagSet {
    pub principal: Vec<PrincipalTag>,
    pub free: Vec<String>,
}

/// Source of the ingest request. Used in Phase 2+ for confirmation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cli,
    Voice,
}

/// The semantic relationship between two linked entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkType {
    RelatesTo,
    ParentOf,
    ChildOf,
    Blocks,
    BlockedBy,
}

impl std::fmt::Display for LinkType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::RelatesTo => "relates_to",
            Self::ParentOf => "parent_of",
            Self::ChildOf => "child_of",
            Self::Blocks => "blocks",
            Self::BlockedBy => "blocked_by",
        };
        write!(f, "{s}")
    }
}

/// A directional link between two entries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryLink {
    pub from: EntryId,
    pub to: EntryId,
    pub link_type: LinkType,
    pub created_at_ms: u64,
}
