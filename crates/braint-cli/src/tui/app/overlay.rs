//! Single active modal state machine (`Overlay`) replacing overlapping boolean flags.

use braint_proto::{DocumentRefId, EntityId, Entry, EntryId, EntryKind, EntryLink};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReviewLens {
    #[default]
    Week,
    Day,
    Month,
    Quarter,
    Year,
}

impl ReviewLens {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Day => "D",
            Self::Week => "W",
            Self::Month => "M",
            Self::Quarter => "Q",
            Self::Year => "Y",
        }
    }

    pub fn since_ms(self) -> u64 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let delta: u64 = match self {
            Self::Day => 86_400_000,
            Self::Week => 604_800_000,
            Self::Month => 2_592_000_000,
            Self::Quarter => 7_862_400_000,
            Self::Year => 31_536_000_000,
        };
        now.saturating_sub(delta)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailSubMode {
    View,
    EditTitle(String),
    EditBody(String),
    TagAdd(String),
    TagRemove {
        items: Vec<String>,
        cursor: usize,
        toggled: HashSet<usize>,
    },
    DeleteConfirm,
}

#[derive(Debug, Clone)]
pub struct DetailState {
    pub entry: Entry,
    pub links: Vec<EntryLink>,
    pub sub_mode: DetailSubMode,
}

impl DetailState {
    pub fn new(entry: Entry, links: Vec<EntryLink>) -> Self {
        Self {
            entry,
            links,
            sub_mode: DetailSubMode::View,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureField {
    #[default]
    Title,
    Kind,
    Scope,
    Project,
    Categories,
    When,
    Tags,
    Body,
}

impl CaptureField {
    pub const fn next(self) -> Self {
        match self {
            Self::Title => Self::Kind,
            Self::Kind => Self::Scope,
            Self::Scope => Self::Project,
            Self::Project => Self::Categories,
            Self::Categories => Self::When,
            Self::When => Self::Tags,
            Self::Tags => Self::Body,
            Self::Body => Self::Title,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Title => Self::Body,
            Self::Kind => Self::Title,
            Self::Scope => Self::Kind,
            Self::Project => Self::Scope,
            Self::Categories => Self::Project,
            Self::When => Self::Categories,
            Self::Tags => Self::When,
            Self::Body => Self::Tags,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureState {
    pub kind: EntryKind,
    pub title: String,
    pub scope: String,
    pub project: String,
    pub categories: String,
    pub when: String,
    pub tags: String,
    pub body: String,
    pub active_field: CaptureField,
}

impl CaptureState {
    pub fn new(
        default_kind: EntryKind,
        default_scope: Option<&str>,
        default_project: Option<&str>,
        default_category: Option<&str>,
        default_when: &str,
    ) -> Self {
        Self {
            kind: default_kind,
            title: String::new(),
            scope: default_scope.unwrap_or("").to_string(),
            project: default_project.unwrap_or("").to_string(),
            categories: default_category.unwrap_or("").to_string(),
            when: default_when.to_string(),
            tags: String::new(),
            body: String::new(),
            active_field: CaptureField::Title,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriageSubMode {
    Overview,
    PickScope { input: String, cursor: usize },
    PickProject { input: String, cursor: usize },
    AddCategories(String),
    AddTags(String),
    ConfirmDrop,
}

#[derive(Debug, Clone)]
pub struct TriageState {
    pub queue: Vec<EntryId>,
    pub index: usize,
    pub mode: TriageSubMode,
}

impl TriageState {
    pub fn new(queue: Vec<EntryId>) -> Self {
        Self {
            queue,
            index: 0,
            mode: TriageSubMode::Overview,
        }
    }

    pub fn current_id(&self) -> Option<EntryId> {
        self.queue.get(self.index).copied()
    }
}

#[derive(Debug, Clone)]
pub struct LinkCandidate {
    pub id: EntityId,
    pub badge: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct LinkState {
    pub from_id: EntityId,
    pub from_title: String,
    pub query: String,
    pub target_cursor: usize,
    pub type_cursor: usize,
    pub targets: Vec<LinkCandidate>,
}

#[derive(Debug, Clone)]
pub struct ReviewState {
    pub lens: ReviewLens,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct AssignState {
    pub entry_id: EntryId,
    pub entry_title: String,
    pub day_cursor: usize,
}

#[derive(Debug, Clone)]
pub struct BatchTagState {
    pub entry_ids: Vec<EntryId>,
    pub input: String,
}

/// Exclusive active modal overlay — at most one overlay can be open at any instant.
#[derive(Debug, Clone)]
pub enum Overlay {
    Help,
    Detail(DetailState),
    QuickCapture(CaptureState),
    ScratchTriage(TriageState),
    Link(LinkState),
    Review(ReviewState),
    WeekAssign(AssignState),
    BatchTag(BatchTagState),
    BatchDelete(Vec<EntryId>),
    DeleteDocumentConfirm { id: DocumentRefId, title: String },
}
