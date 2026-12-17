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

use super::effects::{EffectId, tab_change_effect};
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
    Tasks,
    Ideas,
    Notes,
    Documents,
}

impl MainTab {
    pub const fn index(self) -> usize {
        match self {
            Self::Tasks => 0,
            Self::Ideas => 1,
            Self::Notes => 2,
            Self::Documents => 3,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Tasks => "Tasks",
            Self::Ideas => "Ideas",
            Self::Notes => "Notes",
            Self::Documents => "Docs",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Tasks => Self::Ideas,
            Self::Ideas => Self::Notes,
            Self::Notes => Self::Documents,
            Self::Documents => Self::Tasks,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Tasks => Self::Documents,
            Self::Ideas => Self::Tasks,
            Self::Notes => Self::Ideas,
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
    pub show_activity: bool,
    pub footer_mode: FooterMode,

    pub entries: Vec<Entry>,
    pub documents: Vec<DocumentRef>,
    pub doc_linked_projects: BTreeMap<DocumentRefId, HashSet<String>>,

    pub sidebar_filter: SidebarFilter,
    pub focus_project: Option<String>,
    pub sidebar_state: ListState,

    pub tasks_state: ListState,
    pub tasks_status_filter: StatusFilter,
    pub tasks_date_filter: DateFilter,
    pub ideas_state: ListState,
    pub notes_state: ListState,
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

        let mut app = Self {
            view: WorkspaceView::Core,
            main_tab: MainTab::Tasks,
            pane_focus: PaneFocus::Main,
            show_activity: false,
            footer_mode: FooterMode::Normal,
            entries: Vec::new(),
            documents: Vec::new(),
            doc_linked_projects: BTreeMap::new(),
            sidebar_filter,
            focus_project,
            sidebar_state: ListState::default(),
            tasks_state: ListState::default(),
            tasks_status_filter: StatusFilter::Open,
            tasks_date_filter: DateFilter::Today,
            ideas_state: ListState::default(),
            notes_state: ListState::default(),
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

        Self::clamp_list_state(&mut self.tasks_state, self.cache.task_indices.len());
        Self::clamp_list_state(&mut self.ideas_state, self.cache.idea_indices.len());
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
            MainTab::Tasks => (&mut self.tasks_state, self.cache.task_indices.len()),
            MainTab::Ideas => (&mut self.ideas_state, self.cache.idea_indices.len()),
            MainTab::Notes => (&mut self.notes_state, self.cache.note_indices.len()),
            MainTab::Documents => (&mut self.docs_state, self.cache.doc_indices.len()),
        }
    }

    pub fn toggle_activity(&mut self) {
        self.show_activity = !self.show_activity;
        if !self.show_activity && self.pane_focus == PaneFocus::Activity {
            self.pane_focus = PaneFocus::Sidebar;
        }
        if self.show_activity {
            self.set_status("activity log opened");
        } else {
            self.set_status("activity log hidden");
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
            WorkspaceView::Core => match (self.pane_focus, forward, self.show_activity) {
                (PaneFocus::Sidebar, true, true) => PaneFocus::Activity,
                (PaneFocus::Sidebar, true, false) => PaneFocus::Main,
                (PaneFocus::Activity, true, _) => PaneFocus::Main,
                (PaneFocus::Main, true, _) => PaneFocus::Preview,
                (PaneFocus::Preview, true, _) => PaneFocus::Sidebar,

                (PaneFocus::Sidebar, false, _) => PaneFocus::Preview,
                (PaneFocus::Preview, false, _) => PaneFocus::Main,
                (PaneFocus::Main, false, true) => PaneFocus::Activity,
                (PaneFocus::Main, false, false) => PaneFocus::Sidebar,
                (PaneFocus::Activity, false, _) => PaneFocus::Sidebar,

                _ => PaneFocus::Main,
            },
            WorkspaceView::WeekPlanner => match (self.pane_focus, forward) {
                (PaneFocus::Pool, true) | (PaneFocus::Pool, false) => PaneFocus::WeekGrid,
                (PaneFocus::WeekGrid, true) | (PaneFocus::WeekGrid, false) => PaneFocus::Pool,
                _ => PaneFocus::Pool,
            },
        };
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
                MainTab::Tasks => self
                    .tasks_state
                    .selected()
                    .and_then(|i| self.cache.task_indices.get(i))
                    .and_then(|&idx| self.entries.get(idx)),
                MainTab::Ideas => self
                    .ideas_state
                    .selected()
                    .and_then(|i| self.cache.idea_indices.get(i))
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

    /// Materialize pending tab effects for `area` when `focused`.
    pub fn materialize_pane_effects(&mut self, area: Rect, focused: bool) {
        if !self.effects_enabled {
            self.pending_effects.clear();
            return;
        }
        if focused
            && self.pending_effects.contains(&EffectId::TabChange)
            && area.height >= 3
            && area.width >= 4
        {
            self.pending_effects.retain(|k| *k != EffectId::TabChange);
            let tab_area = Rect {
                x: area.x + 1,
                y: area.y + 1,
                width: area.width.saturating_sub(2),
                height: 1,
            };
            self.effects
                .add_unique_effect(EffectId::TabChange, tab_change_effect().with_area(tab_area));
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
    fn multi_project_idea_appears_in_both_projects_and_not_in_scratch() {
        let mut app = App::new();
        app.set_main_tab(MainTab::Ideas);
        let dual = make_entry(
            EntryKind::Idea,
            "shared sync protocol",
            &["project:braint", "project:homelab"],
            None,
        );
        let untriaged = make_entry(EntryKind::Idea, "raw scratch spark", &[], None);
        app.load_entries(vec![dual.clone(), untriaged.clone()]);

        // Scratch shows only untriaged.
        app.sidebar_filter = SidebarFilter::Scratch;
        app.mark_dirty();
        app.ensure_cache();
        assert_eq!(app.cache.idea_indices.len(), 1);
        assert_eq!(app.entries[app.cache.idea_indices[0]].id, untriaged.id);

        // project:braint shows dual-tagged idea.
        app.sidebar_filter = SidebarFilter::Project("braint".into());
        app.mark_dirty();
        app.ensure_cache();
        assert_eq!(app.cache.idea_indices.len(), 1);
        assert_eq!(app.entries[app.cache.idea_indices[0]].id, dual.id);

        // project:homelab also shows dual-tagged idea.
        app.sidebar_filter = SidebarFilter::Project("homelab".into());
        app.mark_dirty();
        app.ensure_cache();
        assert_eq!(app.cache.idea_indices.len(), 1);
        assert_eq!(app.entries[app.cache.idea_indices[0]].id, dual.id);
    }

    #[test]
    fn toggle_activity_updates_focus_and_pane_cycle() {
        let mut app = App::new();
        assert!(!app.show_activity);

        // When hidden, Sidebar -> Main skips Activity.
        app.pane_focus = PaneFocus::Sidebar;
        app.cycle_pane(true);
        assert_eq!(app.pane_focus, PaneFocus::Main);

        // When shown, Sidebar -> Activity -> Main.
        app.toggle_activity();
        assert!(app.show_activity);
        app.pane_focus = PaneFocus::Sidebar;
        app.cycle_pane(true);
        assert_eq!(app.pane_focus, PaneFocus::Activity);

        // Hiding while focused on Activity moves focus back to Sidebar.
        app.toggle_activity();
        assert!(!app.show_activity);
        assert_eq!(app.pane_focus, PaneFocus::Sidebar);
    }

    #[test]
    fn upsert_and_delete_are_idempotent_and_track_dirty_flag() {
        let mut app = App::new();
        app.set_main_tab(MainTab::Ideas);
        let initial_rebuilds = app.cache.rebuild_count;
        app.ensure_cache();
        assert_eq!(app.cache.rebuild_count, initial_rebuilds);

        let e = make_entry(EntryKind::Idea, "untriaged spark", &[], None);
        app.upsert_entry(e.clone());
        assert!(app.cache.dirty);
        app.ensure_cache();
        assert_eq!(app.cache.idea_indices.len(), 1);
        assert_eq!(app.cache.rebuild_count, initial_rebuilds + 1);

        let mut updated = e.clone();
        updated.title = "updated spark".into();
        app.upsert_entry(updated);
        app.ensure_cache();
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].title, "updated spark");

        app.toggle_multi_select_current();
        assert!(app.selected_ids.contains(&e.id));
        app.remove_entry(e.id);
        app.ensure_cache();
        assert!(app.cache.idea_indices.is_empty());
        assert!(app.selected_ids.is_empty());
    }
}
