//! Authoritative Phase 4 TUI state model, cached view accessors, and WS/API delta updates.

pub mod cache;
pub mod overlay;

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use braint_proto::{DocumentRef, DocumentRefId, EntityId, Entry, EntryId};
use chrono::Local;
use ratatui::{layout::Rect, widgets::ListState};
use tachyonfx::EffectManager;
use throbber_widgets_tui::ThrobberState;

use super::effects::{EffectId, border_glow_effect, tab_change_effect, title_pulse_effect};
use super::keybinds::KeyMap;
use super::panels::activity::ActivityPanel;
use super::panels::tasks::{DateFilter, StatusFilter};
use super::theme::Theme;
use crate::config::TuiConfig;
use cache::{CacheInputs, PreviewCache, PreviewTarget, SidebarKind, ViewCache};
use overlay::Overlay;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkspaceView {
    #[default]
    Core,
    WeekPlanner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainTab {
    #[default]
    Scratch,
    Tasks,
    Notes,
    Documents,
}

impl MainTab {
    pub const fn index(self) -> usize {
        match self {
            Self::Scratch => 0,
            Self::Tasks => 1,
            Self::Notes => 2,
            Self::Documents => 3,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Scratch => "Scratch",
            Self::Tasks => "Tasks",
            Self::Notes => "Notes",
            Self::Documents => "Docs",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Scratch => Self::Tasks,
            Self::Tasks => Self::Notes,
            Self::Notes => Self::Documents,
            Self::Documents => Self::Scratch,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Scratch => Self::Documents,
            Self::Tasks => Self::Scratch,
            Self::Notes => Self::Tasks,
            Self::Documents => Self::Notes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaneFocus {
    Sidebar,
    #[default]
    Main,
    Preview,
    Activity,
    Pool,
    WeekGrid,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SidebarFilter {
    #[default]
    All,
    Scratch,
    Project(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotesKindFilter {
    #[default]
    All,
    Notes,
    Ideas,
}

impl NotesKindFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Notes,
            Self::Notes => Self::Ideas,
            Self::Ideas => Self::All,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Notes => "notes",
            Self::Ideas => "ideas",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FooterMode {
    #[default]
    Normal,
    Command,
    Search,
    TagFilter,
}

#[derive(Debug, Clone, Copy)]
pub enum SelectedItem<'a> {
    Entry(&'a Entry),
    Document(&'a DocumentRef),
}

pub struct App {
    pub view: WorkspaceView,
    pub main_tab: MainTab,
    pub pane_focus: PaneFocus,
    pub footer_mode: FooterMode,

    pub entries: Vec<Entry>,
    pub documents: Vec<DocumentRef>,
    pub doc_linked_projects: BTreeMap<DocumentRefId, HashSet<String>>,

    pub sidebar_filter: SidebarFilter,
    pub focus_project: Option<String>,
    pub sidebar_state: ListState,

    pub scratch_state: ListState,
    pub tasks_state: ListState,
    pub tasks_status_filter: StatusFilter,
    pub tasks_date_filter: DateFilter,
    pub notes_state: ListState,
    pub notes_filter: NotesKindFilter,
    pub docs_state: ListState,

    pub pool_state: ListState,
    pub week_offset: isize,
    pub week_selected_col: usize,
    pub week_selected_row: Option<usize>,

    pub selected_ids: HashSet<EntryId>,

    pub activity: ActivityPanel,
    pub preview: PreviewCache,
    pub cache: ViewCache,

    pub active_overlay: Option<Overlay>,

    pub command: String,
    pub search_query: String,
    pub tag_filter: String,
    pub status: String,
    pub status_expires: Option<Instant>,

    pub theme: Theme,
    pub effects_enabled: bool,
    pub keymap: KeyMap,
    pub throbber_state: ThrobberState,
    pub daemon_ok: bool,
    pub effects: EffectManager<EffectId>,
    pub pending_effects: Vec<EffectId>,
    pub last_frame: Instant,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::with_config(&TuiConfig::default(), None)
    }

    pub fn with_config(cfg: &TuiConfig, initial_focus: Option<String>) -> Self {
        let focus_project = initial_focus.filter(|s| !s.trim().is_empty());
        let sidebar_filter = match &focus_project {
            Some(p) => SidebarFilter::Project(p.to_ascii_lowercase()),
            None => SidebarFilter::All,
        };
        let main_tab = if focus_project.is_some() {
            MainTab::Tasks
        } else {
            MainTab::Scratch
        };

        let mut app = Self {
            view: WorkspaceView::Core,
            main_tab,
            pane_focus: PaneFocus::Main,
            footer_mode: FooterMode::Normal,
            entries: Vec::new(),
            documents: Vec::new(),
            doc_linked_projects: BTreeMap::new(),
            sidebar_filter,
            focus_project,
            sidebar_state: ListState::default(),
            scratch_state: ListState::default(),
            tasks_state: ListState::default(),
            tasks_status_filter: StatusFilter::Open,
            tasks_date_filter: DateFilter::Today,
            notes_state: ListState::default(),
            notes_filter: NotesKindFilter::All,
            docs_state: ListState::default(),
            pool_state: ListState::default(),
            week_offset: 0,
            week_selected_col: 0,
            week_selected_row: None,
            selected_ids: HashSet::new(),
            activity: ActivityPanel::new(),
            preview: PreviewCache::default(),
            cache: ViewCache::default(),
            active_overlay: None,
            command: String::new(),
            search_query: String::new(),
            tag_filter: String::new(),
            status: String::new(),
            status_expires: None,
            theme: Theme::from_name(&cfg.theme),
            effects_enabled: cfg.effects,
            keymap: KeyMap::from_config(&cfg.keybinds),
            throbber_state: ThrobberState::default(),
            daemon_ok: true,
            effects: EffectManager::default(),
            pending_effects: Vec::new(),
            last_frame: Instant::now(),
        };
        app.ensure_cache();
        app
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_expires = Some(Instant::now() + std::time::Duration::from_secs(3));
    }

    pub fn tick_status(&mut self) {
        if self.status_expires.is_some_and(|exp| Instant::now() >= exp) {
            self.status.clear();
            self.status_expires = None;
        }
    }

    pub fn mark_dirty(&mut self) {
        self.cache.mark_dirty();
    }

    pub fn ensure_cache(&mut self) {
        if !self.cache.dirty {
            return;
        }
        let today = Local::now().naive_local().date();
        self.cache.rebuild(CacheInputs {
            entries: &self.entries,
            documents: &self.documents,
            doc_linked_projects: &self.doc_linked_projects,
            sidebar_filter: &self.sidebar_filter,
            focus_project: self.focus_project.as_deref(),
            status_filter: self.tasks_status_filter,
            date_filter: self.tasks_date_filter,
            notes_filter: self.notes_filter,
            search_query: &self.search_query,
            tag_filter: &self.tag_filter,
            week_offset: self.week_offset,
            today,
        });
        self.clamp_all_selections();
    }

    fn clamp_list_state(state: &mut ListState, len: usize) {
        match state.selected() {
            None if len > 0 => state.select(Some(0)),
            Some(_) if len == 0 => state.select(None),
            Some(i) if i >= len => state.select(Some(len - 1)),
            _ => {}
        }
    }

    pub fn clamp_all_selections(&mut self) {
        // Align sidebar selection with current sidebar_filter when appropriate.
        if let Some(pos) = self
            .cache
            .projects
            .iter()
            .position(|p| p.matches_filter(&self.sidebar_filter))
        {
            if self.sidebar_state.selected().is_none() {
                self.sidebar_state.select(Some(pos));
            } else {
                Self::clamp_list_state(&mut self.sidebar_state, self.cache.projects.len());
            }
        } else {
            Self::clamp_list_state(&mut self.sidebar_state, self.cache.projects.len());
        }

        Self::clamp_list_state(&mut self.scratch_state, self.cache.scratch_indices.len());
        Self::clamp_list_state(&mut self.tasks_state, self.cache.task_indices.len());
        Self::clamp_list_state(&mut self.notes_state, self.cache.note_indices.len());
        Self::clamp_list_state(&mut self.docs_state, self.cache.doc_indices.len());
        Self::clamp_list_state(&mut self.pool_state, self.cache.pool_indices.len());

        let col_len = self.cache.week_columns[self.week_selected_col].len();
        match self.week_selected_row {
            None if col_len > 0 => self.week_selected_row = Some(0),
            Some(_) if col_len == 0 => self.week_selected_row = None,
            Some(r) if r >= col_len => self.week_selected_row = Some(col_len - 1),
            _ => {}
        }
    }

    pub fn load_entries(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        self.mark_dirty();
        self.ensure_cache();
    }

    pub fn load_documents(&mut self, docs: Vec<DocumentRef>) {
        self.documents = docs;
        self.mark_dirty();
        self.ensure_cache();
    }

    pub fn upsert_entry(&mut self, entry: Entry) {
        if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
            self.entries[pos] = entry.clone();
        } else {
            self.entries.insert(0, entry.clone());
        }
        if let Some(Overlay::Detail(ref mut detail)) = self.active_overlay
            && detail.entry.id == entry.id
        {
            detail.entry = entry.clone();
        }
        if self.preview.target == PreviewTarget::Entry(entry.id) {
            self.preview.invalidate();
        }
        self.mark_dirty();
    }

    pub fn remove_entry(&mut self, id: EntryId) {
        self.entries.retain(|e| e.id != id);
        self.selected_ids.remove(&id);
        if self.preview.target == PreviewTarget::Entry(id) {
            self.preview.reset();
        }
        if let Some(Overlay::Detail(ref detail)) = self.active_overlay
            && detail.entry.id == id
        {
            self.active_overlay = None;
        }
        self.mark_dirty();
    }

    pub fn upsert_document(&mut self, doc: DocumentRef) {
        if let Some(pos) = self.documents.iter().position(|d| d.id == doc.id) {
            self.documents[pos] = doc.clone();
        } else {
            self.documents.insert(0, doc.clone());
        }
        if self.preview.target == PreviewTarget::Document(doc.id) {
            self.preview.invalidate();
        }
        self.mark_dirty();
    }

    pub fn remove_document(&mut self, id: DocumentRefId) {
        self.documents.retain(|d| d.id != id);
        self.doc_linked_projects.remove(&id);
        if self.preview.target == PreviewTarget::Document(id) {
            self.preview.reset();
        }
        self.mark_dirty();
    }

    pub fn active_main_list_mut(&mut self) -> (&mut ListState, usize) {
        self.ensure_cache();
        match self.main_tab {
            MainTab::Scratch => (&mut self.scratch_state, self.cache.scratch_indices.len()),
            MainTab::Tasks => (&mut self.tasks_state, self.cache.task_indices.len()),
            MainTab::Notes => (&mut self.notes_state, self.cache.note_indices.len()),
            MainTab::Documents => (&mut self.docs_state, self.cache.doc_indices.len()),
        }
    }

    pub fn nav_next_in_pane(&mut self) {
        self.ensure_cache();
        match self.pane_focus {
            PaneFocus::Sidebar => {
                Self::step_list_next(&mut self.sidebar_state, self.cache.projects.len());
                if let Some(idx) = self.sidebar_state.selected()
                    && let Some(item) = self.cache.projects.get(idx)
                {
                    self.sidebar_filter = item.to_filter();
                    self.mark_dirty();
                }
            }
            PaneFocus::Main => {
                let (state, len) = self.active_main_list_mut();
                Self::step_list_next(state, len);
            }
            PaneFocus::Preview => {
                self.preview.scroll = self.preview.scroll.saturating_add(1);
            }
            PaneFocus::Activity => {
                self.activity.scroll_down();
            }
            PaneFocus::Pool => {
                Self::step_list_next(&mut self.pool_state, self.cache.pool_indices.len());
            }
            PaneFocus::WeekGrid => {
                let len = self.cache.week_columns[self.week_selected_col].len();
                if len > 0 {
                    self.week_selected_row =
                        Some(self.week_selected_row.map(|r| (r + 1) % len).unwrap_or(0));
                }
            }
        }
    }

    pub fn nav_prev_in_pane(&mut self) {
        self.ensure_cache();
        match self.pane_focus {
            PaneFocus::Sidebar => {
                Self::step_list_prev(&mut self.sidebar_state, self.cache.projects.len());
                if let Some(idx) = self.sidebar_state.selected()
                    && let Some(item) = self.cache.projects.get(idx)
                {
                    self.sidebar_filter = item.to_filter();
                    self.mark_dirty();
                }
            }
            PaneFocus::Main => {
                let (state, len) = self.active_main_list_mut();
                Self::step_list_prev(state, len);
            }
            PaneFocus::Preview => {
                self.preview.scroll = self.preview.scroll.saturating_sub(1);
            }
            PaneFocus::Activity => {
                self.activity.scroll_up();
            }
            PaneFocus::Pool => {
                Self::step_list_prev(&mut self.pool_state, self.cache.pool_indices.len());
            }
            PaneFocus::WeekGrid => {
                let len = self.cache.week_columns[self.week_selected_col].len();
                if len > 0 {
                    self.week_selected_row = Some(
                        self.week_selected_row
                            .map(|r| if r == 0 { len - 1 } else { r - 1 })
                            .unwrap_or(0),
                    );
                }
            }
        }
    }

    fn step_list_next(state: &mut ListState, len: usize) {
        if len == 0 {
            state.select(None);
            return;
        }
        let next = state.selected().map(|i| (i + 1) % len).unwrap_or(0);
        state.select(Some(next));
    }

    fn step_list_prev(state: &mut ListState, len: usize) {
        if len == 0 {
            state.select(None);
            return;
        }
        let prev = state
            .selected()
            .map(|i| if i == 0 { len - 1 } else { i - 1 })
            .unwrap_or(0);
        state.select(Some(prev));
    }

    pub fn cycle_pane(&mut self, forward: bool) {
        self.pane_focus = match self.view {
            WorkspaceView::Core => match (self.pane_focus, forward) {
                (PaneFocus::Sidebar, true) => PaneFocus::Main,
                (PaneFocus::Main, true) => PaneFocus::Preview,
                (PaneFocus::Preview, true) => PaneFocus::Activity,
                (PaneFocus::Activity, true) => PaneFocus::Sidebar,
                (PaneFocus::Sidebar, false) => PaneFocus::Activity,
                (PaneFocus::Main, false) => PaneFocus::Sidebar,
                (PaneFocus::Preview, false) => PaneFocus::Main,
                (PaneFocus::Activity, false) => PaneFocus::Preview,
                _ => PaneFocus::Main,
            },
            WorkspaceView::WeekPlanner => match (self.pane_focus, forward) {
                (PaneFocus::Pool, true) | (PaneFocus::Pool, false) => PaneFocus::WeekGrid,
                (PaneFocus::WeekGrid, true) | (PaneFocus::WeekGrid, false) => PaneFocus::Pool,
                _ => PaneFocus::Pool,
            },
        };
        self.trigger_focus_change();
    }

    pub fn set_main_tab(&mut self, tab: MainTab) {
        if self.main_tab != tab {
            self.main_tab = tab;
            if self.view != WorkspaceView::Core {
                self.view = WorkspaceView::Core;
            }
            if !matches!(
                self.pane_focus,
                PaneFocus::Sidebar | PaneFocus::Main | PaneFocus::Preview | PaneFocus::Activity
            ) {
                self.pane_focus = PaneFocus::Main;
            }
            self.trigger_tab_change();
        } else if self.view == WorkspaceView::WeekPlanner {
            self.view = WorkspaceView::Core;
            self.pane_focus = PaneFocus::Main;
        }
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        match self.view {
            WorkspaceView::WeekPlanner => match self.pane_focus {
                PaneFocus::Pool => self
                    .pool_state
                    .selected()
                    .and_then(|i| self.cache.pool_indices.get(i))
                    .and_then(|&idx| self.entries.get(idx)),
                PaneFocus::WeekGrid => self
                    .week_selected_row
                    .and_then(|r| self.cache.week_columns[self.week_selected_col].get(r))
                    .and_then(|&idx| self.entries.get(idx)),
                _ => None,
            },
            WorkspaceView::Core => match self.main_tab {
                MainTab::Scratch => self
                    .scratch_state
                    .selected()
                    .and_then(|i| self.cache.scratch_indices.get(i))
                    .and_then(|&idx| self.entries.get(idx)),
                MainTab::Tasks => self
                    .tasks_state
                    .selected()
                    .and_then(|i| self.cache.task_indices.get(i))
                    .and_then(|&idx| self.entries.get(idx)),
                MainTab::Notes => self
                    .notes_state
                    .selected()
                    .and_then(|i| self.cache.note_indices.get(i))
                    .and_then(|&idx| self.entries.get(idx)),
                MainTab::Documents => None,
            },
        }
    }

    pub fn selected_document(&self) -> Option<&DocumentRef> {
        if self.view == WorkspaceView::Core && self.main_tab == MainTab::Documents {
            self.docs_state
                .selected()
                .and_then(|i| self.cache.doc_indices.get(i))
                .and_then(|&idx| self.documents.get(idx))
        } else {
            None
        }
    }

    pub fn selected_item(&self) -> Option<SelectedItem<'_>> {
        if let Some(e) = self.selected_entry() {
            Some(SelectedItem::Entry(e))
        } else {
            self.selected_document().map(SelectedItem::Document)
        }
    }

    pub fn selected_entity_for_link(&self) -> Option<(EntityId, String)> {
        match self.selected_item()? {
            SelectedItem::Entry(e) => Some((EntityId::from(e.id), e.title.clone())),
            SelectedItem::Document(d) => Some((EntityId::from(d.id), d.title.clone())),
        }
    }

    pub fn desired_preview_target(&self) -> PreviewTarget {
        match self.selected_item() {
            Some(SelectedItem::Entry(e)) => PreviewTarget::Entry(e.id),
            Some(SelectedItem::Document(d)) => PreviewTarget::Document(d.id),
            None => PreviewTarget::None,
        }
    }

    pub fn needs_preview_refresh(&self) -> bool {
        let desired = self.desired_preview_target();
        desired != self.preview.target || (desired != PreviewTarget::None && self.preview.dirty)
    }

    pub fn toggle_multi_select_current(&mut self) {
        if let Some(entry) = self.selected_entry() {
            let id = entry.id;
            if !self.selected_ids.remove(&id) {
                self.selected_ids.insert(id);
            }
        }
    }

    pub fn target_entry_ids_or_current(&self) -> Vec<EntryId> {
        if !self.selected_ids.is_empty() {
            // Preserve visible order first, then any off-screen selections.
            let mut ordered = Vec::with_capacity(self.selected_ids.len());
            for e in &self.entries {
                if self.selected_ids.contains(&e.id) {
                    ordered.push(e.id);
                }
            }
            ordered
        } else if let Some(e) = self.selected_entry() {
            vec![e.id]
        } else {
            Vec::new()
        }
    }

    pub fn active_project_context(&self) -> Option<&str> {
        match &self.sidebar_filter {
            SidebarFilter::Project(p) => Some(p.as_str()),
            SidebarFilter::All => self.focus_project.as_deref(),
            SidebarFilter::Scratch => None,
        }
    }

    pub fn existing_project_names(&self) -> Vec<String> {
        self.cache
            .projects
            .iter()
            .filter_map(|p| match &p.kind {
                SidebarKind::Project(name) => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn trigger_focus_change(&mut self) {
        if !self.effects_enabled {
            return;
        }
        self.effects.cancel_unique_effect(EffectId::BorderGlow);
        self.pending_effects.push(EffectId::BorderGlow);
        self.pending_effects.push(EffectId::TitlePulse);
    }

    pub fn trigger_tab_change(&mut self) {
        if !self.effects_enabled {
            return;
        }
        self.pending_effects.push(EffectId::TabChange);
    }

    pub fn trigger_overlay_open(&mut self) {
        if !self.effects_enabled {
            return;
        }
        self.pending_effects.push(EffectId::OverlayOpen);
    }

    /// Materialize pending pane effects for `area` when `focused`.
    pub fn materialize_pane_effects(&mut self, area: Rect, focused: bool) {
        if !self.effects_enabled {
            self.pending_effects.clear();
            return;
        }
        let accent = self.theme.accent;
        let mut to_materialize: Vec<EffectId> = Vec::new();

        for id in &self.pending_effects {
            match id {
                EffectId::BorderGlow if focused => to_materialize.push(EffectId::BorderGlow),
                EffectId::TitlePulse if focused => to_materialize.push(EffectId::TitlePulse),
                EffectId::TabChange if focused => to_materialize.push(EffectId::TabChange),
                _ => {}
            }
        }

        for id in to_materialize {
            self.pending_effects.retain(|k| *k != id);
            match id {
                EffectId::BorderGlow => {
                    self.effects
                        .add_unique_effect(EffectId::BorderGlow, border_glow_effect(accent, area));
                }
                EffectId::TitlePulse => {
                    let title_area = Rect {
                        x: area.x,
                        y: area.y,
                        width: area.width.min(24),
                        height: 1,
                    };
                    self.effects.add_unique_effect(
                        EffectId::TitlePulse,
                        title_pulse_effect(accent).with_area(title_area),
                    );
                }
                EffectId::TabChange if area.height >= 3 && area.width >= 4 => {
                    let tab_area = Rect {
                        x: area.x + 1,
                        y: area.y + 1,
                        width: area.width.saturating_sub(2),
                        height: 1,
                    };
                    self.effects.add_unique_effect(
                        EffectId::TabChange,
                        tab_change_effect().with_area(tab_area),
                    );
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{EntryKind, Hlc, TaskStatus};

    fn make_entry(
        kind: EntryKind,
        title: &str,
        tags: &[&str],
        status: Option<TaskStatus>,
    ) -> Entry {
        let hlc = Hlc::pack(10_000, 0);
        Entry {
            id: EntryId::generate(),
            kind,
            title: title.to_string(),
            body: String::new(),
            status,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn focus_lens_pins_scope_always_at_top_of_tasks() {
        let mut app = App::with_config(&TuiConfig::default(), Some("braint".into()));
        app.tasks_date_filter = DateFilter::All;
        let t_braint = make_entry(
            EntryKind::Task,
            "Build TUI sidebar",
            &["project:braint"],
            Some(TaskStatus::Open),
        );
        let t_other = make_entry(
            EntryKind::Task,
            "Clean garage",
            &["project:home"],
            Some(TaskStatus::Open),
        );
        let t_always = make_entry(
            EntryKind::Task,
            "Take vitamins",
            &["project:health", "scope:always"],
            Some(TaskStatus::Open),
        );

        app.load_entries(vec![t_braint.clone(), t_other.clone(), t_always.clone()]);
        assert_eq!(app.cache.pinned_task_count, 1);
        assert_eq!(app.cache.task_indices.len(), 2);
        assert_eq!(app.entries[app.cache.task_indices[0]].id, t_always.id);
        assert_eq!(app.entries[app.cache.task_indices[1]].id, t_braint.id);
    }

    #[test]
    fn upsert_and_delete_are_idempotent_and_track_dirty_flag() {
        let mut app = App::new();
        let initial_rebuilds = app.cache.rebuild_count;
        app.ensure_cache();
        assert_eq!(app.cache.rebuild_count, initial_rebuilds);

        let e = make_entry(EntryKind::Idea, "untriaged spark", &[], None);
        app.upsert_entry(e.clone());
        assert!(app.cache.dirty);
        app.ensure_cache();
        assert_eq!(app.cache.scratch_indices.len(), 1);
        assert_eq!(app.cache.rebuild_count, initial_rebuilds + 1);

        // Second upsert with same ID updates rather than duplicating.
        let mut updated = e.clone();
        updated.title = "updated spark".into();
        app.upsert_entry(updated);
        app.ensure_cache();
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].title, "updated spark");

        // Multi-select + delete cleans up selected_ids too.
        app.toggle_multi_select_current();
        assert!(app.selected_ids.contains(&e.id));
        app.remove_entry(e.id);
        app.ensure_cache();
        assert!(app.cache.scratch_indices.is_empty());
        assert!(app.selected_ids.is_empty());
    }
}
