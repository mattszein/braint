use std::collections::HashSet;
use std::time::Instant;

use super::effects::{EffectId, border_glow_effect, tab_change_effect, title_pulse_effect};
use super::panels::activity::ActivityPanel;
use super::panels::scratch::ScratchPanel;
use super::panels::tasks::TasksPanel;
use super::panels::week::WeekPanel;
use super::theme::{Theme, VIOLET};
use super::utils::entry_matches_tag_filter;
use braint_proto::{Entry, EntryKind};
use ratatui::layout::Rect;
use tachyonfx::EffectManager;
use throbber_widgets_tui::ThrobberState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Help,
    Search,
    TagFilter,
    GlobalFilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    Inspector,
    WeekPlanner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelFocus {
    Left,
    Today,
    Activity,
    Pool,
    WeekGrid,
}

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
    pub fn label(self) -> &'static str {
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

pub struct App {
    pub mode: Mode,
    pub view: AppView,
    pub panel_focus: PanelFocus,
    /// 0=all  1=ideas  2=notes  3=tasks  4=week
    pub inspector_tab: usize,
    pub scratch: ScratchPanel,
    pub activity: ActivityPanel,
    pub tasks: TasksPanel,
    pub week: WeekPanel,
    pub review_open: bool,
    pub review_lens: ReviewLens,
    pub review_entries: Vec<Entry>,
    pub command: String,
    pub status: String,
    pub status_expires: Option<Instant>,
    pub search_query: String,
    pub tag_filter: String,
    pub global_filter: String,
    pub detail_entry: Option<Entry>,
    pub delete_confirm: bool,
    pub edit_buffer: Option<String>,
    pub tag_input: Option<String>,
    pub tag_remove_active: bool,
    pub tag_remove_items: Vec<String>,
    pub tag_remove_cursor: usize,
    pub tag_remove_toggled: HashSet<usize>,
    pub link_overlay_open: bool,
    pub link_target_query: String,
    pub link_target_cursor: usize,
    pub link_type_cursor: usize,
    pub pool: super::panels::pool::PoolPanel,
    pub assign_mode: bool,
    pub assign_day_cursor: usize,
    pub theme: Theme,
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
        Self {
            mode: Mode::Normal,
            view: AppView::Inspector,
            panel_focus: PanelFocus::Left,
            inspector_tab: 0,
            scratch: ScratchPanel::new(),
            activity: ActivityPanel::new(),
            tasks: TasksPanel::new(),
            week: WeekPanel::new(),
            review_open: false,
            review_lens: ReviewLens::default(),
            review_entries: Vec::new(),
            command: String::new(),
            status: String::new(),
            status_expires: None,
            search_query: String::new(),
            tag_filter: String::new(),
            global_filter: String::new(),
            detail_entry: None,
            delete_confirm: false,
            edit_buffer: None,
            tag_input: None,
            tag_remove_active: false,
            tag_remove_items: Vec::new(),
            tag_remove_cursor: 0,
            tag_remove_toggled: HashSet::new(),
            link_overlay_open: false,
            link_target_query: String::new(),
            link_target_cursor: 0,
            link_type_cursor: 0,
            pool: super::panels::pool::PoolPanel::new(),
            assign_mode: false,
            assign_day_cursor: 0,
            theme: VIOLET,
            throbber_state: ThrobberState::default(),
            daemon_ok: true,
            effects: EffectManager::default(),
            pending_effects: Vec::new(),
            last_frame: Instant::now(),
        }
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

    pub fn next_inspector_tab(&mut self) {
        self.inspector_tab = (self.inspector_tab + 1) % 4;
        self.scratch.list_state.select(None);
    }

    pub fn prev_inspector_tab(&mut self) {
        self.inspector_tab = if self.inspector_tab == 0 {
            3
        } else {
            self.inspector_tab - 1
        };
        self.scratch.list_state.select(None);
    }

    pub fn ensure_selection(&mut self) {
        match self.panel_focus {
            PanelFocus::Left => {
                let count = self.left_panel_visible_count();
                match self.scratch.list_state.selected() {
                    None if count > 0 => self.scratch.list_state.select(Some(0)),
                    Some(i) if i >= count => {
                        self.scratch
                            .list_state
                            .select(if count == 0 { None } else { Some(0) });
                    }
                    _ => {}
                }
            }
            PanelFocus::Today => {
                self.tasks.clamp_selection();
            }
            PanelFocus::Pool => {
                if self.pool.list_state.selected().is_none() && !self.pool.entries.is_empty() {
                    self.pool.list_state.select(Some(0));
                }
            }
            PanelFocus::WeekGrid => {
                self.week.clamp_row();
            }
            PanelFocus::Activity => {}
        }
    }

    pub fn cycle_panel_focus(&mut self, dir: i8) {
        match self.view {
            AppView::Inspector => {
                self.panel_focus = match (self.panel_focus, dir >= 0) {
                    (PanelFocus::Left, true) => PanelFocus::Today,
                    (PanelFocus::Today, true) => PanelFocus::Activity,
                    (PanelFocus::Activity, true) => PanelFocus::Left,
                    (PanelFocus::Left, false) => PanelFocus::Activity,
                    (PanelFocus::Today, false) => PanelFocus::Left,
                    (PanelFocus::Activity, false) => PanelFocus::Today,
                    _ => PanelFocus::Left,
                };
            }
            AppView::WeekPlanner => {
                self.panel_focus = match (self.panel_focus, dir >= 0) {
                    (PanelFocus::Pool, true) => PanelFocus::WeekGrid,
                    (PanelFocus::WeekGrid, true) => PanelFocus::Pool,
                    (PanelFocus::Pool, false) => PanelFocus::WeekGrid,
                    (PanelFocus::WeekGrid, false) => PanelFocus::Pool,
                    _ => PanelFocus::Pool,
                };
            }
        }
    }

    pub fn cursor_entry(&self) -> Option<&Entry> {
        match self.panel_focus {
            PanelFocus::Left => {
                let visible = self.left_panel_entries();
                self.scratch
                    .list_state
                    .selected()
                    .and_then(|i| visible.get(i).copied())
            }
            PanelFocus::Today => self.tasks.panel_selected_entry(),
            PanelFocus::Pool => self.pool.selected_entry(),
            PanelFocus::WeekGrid => self.week.selected_entry(),
            PanelFocus::Activity => None,
        }
    }

    pub fn left_panel_entries(&self) -> Vec<&Entry> {
        let query = self.search_query.to_lowercase();
        let tag_f = &self.tag_filter;
        let global_f = self.global_filter.to_lowercase();
        self.scratch
            .entries
            .iter()
            .filter(|e| match self.inspector_tab {
                1 => matches!(e.kind, EntryKind::Idea),
                2 => matches!(e.kind, EntryKind::Note),
                3 => matches!(e.kind, EntryKind::Task),
                _ => true,
            })
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, tag_f))
            .filter(|e| global_f.is_empty() || e.body.to_lowercase().contains(&global_f))
            .collect()
    }

    pub fn left_panel_visible_count(&self) -> usize {
        self.left_panel_entries().len()
    }

    pub fn tab_counts(&self) -> (usize, usize, usize, usize) {
        let total = self.scratch.entries.len();
        let ideas = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Idea))
            .count();
        let notes = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Note))
            .count();
        let tasks = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Task))
            .count();
        (total, ideas, notes, tasks)
    }

    pub fn build_tag_remove_items(entry: &Entry) -> Vec<String> {
        let mut items: Vec<String> = Vec::new();
        if let Some(p) = &entry.project {
            items.push(format!("project:{}", p.0));
        }
        for t in &entry.tags.principal {
            items.push(format!("{}:{}", t.prefix(), t.value()));
        }
        for f in &entry.tags.free {
            items.push(format!("#{f}"));
        }
        items
    }

    /// Materialize pending pane effects for `area` when `focused`.
    pub fn materialize_pane_effects(&mut self, area: Rect, focused: bool) {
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
                EffectId::TabChange => {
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
