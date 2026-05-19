use std::collections::HashSet;
use std::time::Instant;

use braint_proto::{Entry, EntryChange, EntryKind, PrincipalTag};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs},
};
use throbber_widgets_tui::{Throbber, ThrobberState};

use tachyonfx::EffectManager;
use super::effects::{
    EffectId, border_glow_effect, overlay_open_effect,
    tab_change_effect, title_pulse_effect,
};
use super::theme::{self, Theme, VIOLET};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Help,
    Search,
    TagFilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    Inspector,
    Tasks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelFocus {
    Left,
    Today,
    Activity,
}

/// Status filter for the Tasks full-screen view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    Open,
    Done,
    Blocked,
    Cancelled,
    All,
}

impl StatusFilter {
    pub fn next(self) -> Self {
        match self {
            Self::Open => Self::Done,
            Self::Done => Self::Blocked,
            Self::Blocked => Self::Cancelled,
            Self::Cancelled => Self::All,
            Self::All => Self::Open,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
            Self::All => "all",
        }
    }

    pub fn matches(self, entry: &Entry) -> bool {
        let status = entry_status(entry);
        match self {
            Self::All => true,
            Self::Open => status == "open",
            Self::Done => status == "done",
            Self::Blocked => status == "blocked",
            Self::Cancelled => status == "cancelled",
        }
    }
}

pub struct ScratchPanel {
    pub entries: Vec<Entry>,
    pub list_state: ListState,
}

impl Default for ScratchPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ScratchPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            list_state: ListState::default(),
        }
    }

    pub fn push(&mut self, entry: Entry) {
        self.entries.insert(0, entry);
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => self.push(entry),
            EntryChange::Updated => {
                if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
                    self.entries[pos] = entry;
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
            }
        }
    }

    pub fn next_filtered(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let i = self.list_state.selected().map(|i| (i + 1) % count).unwrap_or(0);
        self.list_state.select(Some(i));
    }

    pub fn prev_filtered(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let i = self
            .list_state
            .selected()
            .map(|i| if i == 0 { count - 1 } else { i - 1 })
            .unwrap_or(0);
        self.list_state.select(Some(i));
    }
}

pub struct ActivityPanel {
    pub lines: Vec<(String, Color)>,
    pub scroll: usize,
}

impl Default for ActivityPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityPanel {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            scroll: 0,
        }
    }

    pub fn push_notification(&mut self, n: &braint_proto::ActivityNotification, prepend: bool) {
        let kind_str = match n.kind {
            EntryKind::Idea | EntryKind::Capture => "idea",
            EntryKind::Todo => "todo",
            EntryKind::Note => "note",
        };
        let (action, color) = match n.change {
            braint_proto::EntryChange::Created => ("+", Color::Green),
            braint_proto::EntryChange::Updated => ("~", Color::Yellow),
            braint_proto::EntryChange::Deleted => ("-", Color::Red),
        };
        let id_short = n.entry_id.to_string();
        let id_short = &id_short[..8];
        let line = format!("{action} [{kind_str}] {}  {id_short}", n.body_preview);
        if prepend {
            self.lines.insert(0, (line, color));
        } else {
            self.lines.push((line, color));
        }
        self.lines.truncate(200);
        if prepend && self.scroll > 0 {
            self.scroll = self.scroll.saturating_add(1).min(self.lines.len() - 1);
        }
    }

    pub fn scroll_down(&mut self) {
        if self.scroll + 1 < self.lines.len() {
            self.scroll += 1;
        }
    }

    pub fn scroll_up(&mut self) {
        self.scroll = self.scroll.saturating_sub(1);
    }
}

pub struct TasksPanel {
    pub entries: Vec<Entry>,
    pub today_state: ListState,
    pub all_state: ListState,
    pub status_filter: StatusFilter,
}

impl Default for TasksPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl TasksPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            today_state: ListState::default(),
            all_state: ListState::default(),
            status_filter: StatusFilter::Open,
        }
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => {
                self.entries.insert(0, entry);
            }
            EntryChange::Updated => {
                if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
                    self.entries[pos] = entry;
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
            }
        }
    }

    pub fn today_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                let is_open = entry_status(e) == "open";
                let when_today = e
                    .tags
                    .principal
                    .iter()
                    .any(|t| matches!(t, PrincipalTag::When(w) if w == "today"));
                is_open && when_today
            })
            .collect()
    }

    pub fn filtered_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| self.status_filter.matches(e))
            .collect()
    }

    pub fn today_selected_entry(&self) -> Option<&Entry> {
        let today = self.today_entries();
        self.today_state
            .selected()
            .and_then(|i| today.get(i).copied())
    }

    pub fn all_selected_entry(&self) -> Option<&Entry> {
        let filtered = self.filtered_entries();
        self.all_state
            .selected()
            .and_then(|i| filtered.get(i).copied())
    }

    pub fn nav_next_today(&mut self) {
        let len = self.today_entries().len();
        if len == 0 {
            return;
        }
        let i = self.today_state.selected().map(|i| (i + 1) % len).unwrap_or(0);
        self.today_state.select(Some(i));
    }

    pub fn nav_prev_today(&mut self) {
        let len = self.today_entries().len();
        if len == 0 {
            return;
        }
        let i = self
            .today_state
            .selected()
            .map(|i| if i == 0 { len - 1 } else { i - 1 })
            .unwrap_or(0);
        self.today_state.select(Some(i));
    }

    pub fn nav_next_all(&mut self) {
        let len = self.filtered_entries().len();
        if len == 0 {
            return;
        }
        let i = self.all_state.selected().map(|i| (i + 1) % len).unwrap_or(0);
        self.all_state.select(Some(i));
    }

    pub fn nav_prev_all(&mut self) {
        let len = self.filtered_entries().len();
        if len == 0 {
            return;
        }
        let i = self
            .all_state
            .selected()
            .map(|i| if i == 0 { len - 1 } else { i - 1 })
            .unwrap_or(0);
        self.all_state.select(Some(i));
    }
}

pub struct App {
    pub mode: Mode,
    pub view: AppView,
    pub panel_focus: PanelFocus,
    /// 0=all  1=scratch(capture)  2=notes  3=ideas
    pub inspector_tab: usize,
    pub scratch: ScratchPanel,
    pub activity: ActivityPanel,
    pub tasks: TasksPanel,
    pub command: String,
    pub status: String,
    pub search_query: String,
    pub tag_filter: String,
    pub detail_entry: Option<Entry>,
    pub delete_confirm: bool,
    pub edit_buffer: Option<String>,
    pub tag_input: Option<String>,
    pub tag_remove_active: bool,
    pub tag_remove_items: Vec<String>,
    pub tag_remove_cursor: usize,
    pub tag_remove_toggled: HashSet<usize>,
    pub theme: Theme,
    pub throbber_state: ThrobberState,
    pub daemon_ok: bool,
    // Animation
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
            command: String::new(),
            status: String::new(),
            search_query: String::new(),
            tag_filter: String::new(),
            detail_entry: None,
            delete_confirm: false,
            edit_buffer: None,
            tag_input: None,
            tag_remove_active: false,
            tag_remove_items: Vec::new(),
            tag_remove_cursor: 0,
            tag_remove_toggled: HashSet::new(),
            theme: VIOLET,
            throbber_state: ThrobberState::default(),
            daemon_ok: true,
            effects: EffectManager::default(),
            pending_effects: Vec::new(),
            last_frame: Instant::now(),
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
                if self.scratch.list_state.selected().is_none() {
                    let count = self.left_panel_visible_count();
                    if count > 0 {
                        self.scratch.list_state.select(Some(0));
                    }
                }
            }
            PanelFocus::Today => {
                if self.tasks.today_state.selected().is_none()
                    && !self.tasks.today_entries().is_empty()
                {
                    self.tasks.today_state.select(Some(0));
                }
            }
            PanelFocus::Activity => {}
        }
    }

    pub fn cycle_panel_focus(&mut self, dir: i8) {
        self.panel_focus = match (self.panel_focus, dir >= 0) {
            (PanelFocus::Left, true) => PanelFocus::Today,
            (PanelFocus::Today, true) => PanelFocus::Activity,
            (PanelFocus::Activity, true) => PanelFocus::Left,
            (PanelFocus::Left, false) => PanelFocus::Activity,
            (PanelFocus::Today, false) => PanelFocus::Left,
            (PanelFocus::Activity, false) => PanelFocus::Today,
        };
    }

    /// Entry currently under the navigation cursor (used by detail strip).
    pub fn cursor_entry(&self) -> Option<&Entry> {
        match self.view {
            AppView::Tasks => self.tasks.all_selected_entry(),
            AppView::Inspector => match self.panel_focus {
                PanelFocus::Left => {
                    let visible = self.left_panel_entries();
                    self.scratch
                        .list_state
                        .selected()
                        .and_then(|i| visible.get(i).copied())
                }
                PanelFocus::Today => self.tasks.today_selected_entry(),
                PanelFocus::Activity => None,
            },
        }
    }

    /// Visible entries in the left panel after tab + search + tag filters.
    pub fn left_panel_entries(&self) -> Vec<&Entry> {
        let query = self.search_query.to_lowercase();
        let tag_f = &self.tag_filter;
        self.scratch
            .entries
            .iter()
            .filter(|e| match self.inspector_tab {
                1 => matches!(e.kind, EntryKind::Capture),
                2 => matches!(e.kind, EntryKind::Note),
                3 => matches!(e.kind, EntryKind::Idea),
                _ => true,
            })
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, tag_f))
            .collect()
    }

    pub fn left_panel_visible_count(&self) -> usize {
        self.left_panel_entries().len()
    }

    fn tab_counts(&self) -> (usize, usize, usize, usize) {
        let total = self.scratch.entries.len();
        let scratch = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Capture))
            .count();
        let notes = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Note))
            .count();
        let ideas = self
            .scratch
            .entries
            .iter()
            .filter(|e| matches!(e.kind, EntryKind::Idea))
            .count();
        (total, scratch, notes, ideas)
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

    pub fn render(&mut self, f: &mut Frame) {
        // Compute elapsed since last frame for effect timing.
        let elapsed = self.last_frame.elapsed();
        self.last_frame = Instant::now();

        let size = f.area();

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // topbar
                Constraint::Min(0),    // body
                Constraint::Length(6), // detail strip
                Constraint::Length(1), // footer
            ])
            .split(size);

        self.render_topbar(f, outer[0]);

        match self.view {
            AppView::Inspector => self.render_inspector(f, outer[1]),
            AppView::Tasks => self.render_tasks_fullscreen(f, outer[1]),
        }

        self.render_detail_strip(f, outer[2]);
        self.render_footer(f, outer[3]);

        if self.mode == Mode::Help {
            self.render_help(f, size);
        }
        if self.detail_entry.is_some() {
            self.render_detail_overlay(f, size);
        }

        // Process all active effects on the final buffer.
        let fx_elapsed = tachyonfx::Duration::from_millis(elapsed.as_millis() as u32);
        self.effects.process_effects(fx_elapsed, f.buffer_mut(), size);
    }

    fn render_topbar(&mut self, f: &mut Frame, area: Rect) {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(3)])
            .split(area);

        let view_str = match self.view {
            AppView::Inspector => "inspector",
            AppView::Tasks => "tasks",
        };

        let mut spans = vec![
            Span::raw(" "),
            Span::styled(
                "braint",
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {view_str}"),
                Style::default().fg(Color::DarkGray),
            ),
        ];

        if !self.search_query.is_empty() {
            spans.push(Span::styled(
                format!("  /\"{}\"", self.search_query),
                Style::default().fg(self.theme.accent),
            ));
        }
        if !self.tag_filter.is_empty() {
            spans.push(Span::styled(
                format!("  #\"{}\"", self.tag_filter),
                Style::default().fg(self.theme.secondary),
            ));
        }

        f.render_widget(
            Paragraph::new(Line::from(spans)),
            chunks[0],
        );

        if self.daemon_ok {
            f.render_widget(
                Paragraph::new(" ●").style(Style::default().fg(Color::Green)),
                chunks[1],
            );
        } else {
            let throbber = Throbber::default()
                .throbber_style(Style::default().fg(Color::Yellow));
            f.render_stateful_widget(throbber, chunks[1], &mut self.throbber_state);
        }
    }

    fn render_inspector(&mut self, f: &mut Frame, area: Rect) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(area);

        let right = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(cols[1]);

        self.render_left_panel(f, cols[0]);
        self.render_today_panel(f, right[0]);
        self.render_activity_panel(f, right[1]);
    }

        /// Materialize pending pane effects (BorderGlow, TitlePulse, TabChange) for `area`.
    /// Only applies to focused pane where the Rect is now known.
    fn materialize_pane_effects(&mut self, area: Rect, focused: bool) {
        let accent = self.theme.accent;
        let mut to_materialize: Vec<EffectId> = Vec::new();

        for id in &self.pending_effects {
            match id {
                EffectId::BorderGlow if focused => to_materialize.push(EffectId::BorderGlow),
                EffectId::TitlePulse if focused => to_materialize.push(EffectId::TitlePulse),
                EffectId::TabChange  if focused => to_materialize.push(EffectId::TabChange),
                _ => {}
            }
        }

        for id in to_materialize {
            self.pending_effects.retain(|k| *k != id);
            match id {
                EffectId::BorderGlow => {
                    self.effects.add_unique_effect(EffectId::BorderGlow, border_glow_effect(accent, area));
                }
                EffectId::TitlePulse => {
                    let title_area = Rect { x: area.x, y: area.y, width: area.width.min(24), height: 1 };
                    self.effects.add_unique_effect(EffectId::TitlePulse, title_pulse_effect(accent).with_area(title_area));
                }
                EffectId::TabChange => {
                    let tab_area = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: 1 };
                    self.effects.add_unique_effect(EffectId::TabChange, tab_change_effect().with_area(tab_area));
                }
                _ => {}
            }
        }
    }

    fn render_left_panel(&mut self, f: &mut Frame, area: Rect) {
        let focused = self.panel_focus == PanelFocus::Left;
        let border_color = if focused {
            self.theme.accent
        } else {
            self.theme.border_dim
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" Entry ");

        let inner = block.inner(area);
        f.render_widget(block, area);

        // Materialize pending effects for this pane.
        self.materialize_pane_effects(area, focused);

        let inner_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(0)])
            .split(inner);

        // Tabs
        let (all_c, scratch_c, notes_c, ideas_c) = self.tab_counts();
        let tab_titles = vec![
            format!(" all({all_c}) "),
            format!(" scratch({scratch_c}) "),
            format!(" notes({notes_c}) "),
            format!(" ideas({ideas_c}) "),
        ];
        let accent = self.theme.accent;
        let tabs = Tabs::new(tab_titles)
            .select(self.inspector_tab)
            .style(Style::default().fg(Color::DarkGray))
            .highlight_style(
                Style::default()
                    .fg(accent)
                    .add_modifier(Modifier::BOLD),
            )
            .divider("│");
        f.render_widget(tabs, inner_chunks[0]);

        // Entry list
        let visible = self.left_panel_entries();
        let list_width = inner_chunks[1].width as usize;

        let theme_accent = self.theme.accent;
        let theme_secondary = self.theme.secondary;
        let theme_status_open = self.theme.status_open;
        let theme_status_done = self.theme.status_done;
        let theme_status_blocked = self.theme.status_blocked;
        let theme_status_cancelled = self.theme.status_cancelled;

        let items: Vec<ListItem> = visible
            .iter()
            .map(|e| {
                let status_str = entry_status(e);
                let glyph = theme::status_glyph(status_str);
                let glyph_color = match status_str {
                    "done" => theme_status_done,
                    "blocked" => theme_status_blocked,
                    "cancelled" => theme_status_cancelled,
                    _ => theme_status_open,
                };
                let badge = theme::kind_badge(e.kind);
                let badge_color = match e.kind {
                    EntryKind::Idea => theme_accent,
                    EntryKind::Todo => theme_secondary,
                    EntryKind::Note => Color::Yellow,
                    EntryKind::Capture => Color::White,
                };

                // glyph(1) + spaces(2) + badge(4) + space(1) + proj(10) + time(4) + padding(4)
                let fixed = 26usize;
                let body_width = list_width.saturating_sub(fixed);
                let body_preview = truncate_str(&e.body, body_width);

                let proj = e
                    .project
                    .as_ref()
                    .map(|p| format!(" {}", truncate_str(&p.0, 9)))
                    .unwrap_or_default();
                let ago = theme::time_ago(e.created_at.physical_ms);

                let line = Line::from(vec![
                    Span::raw(" "),
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::styled(badge, Style::default().fg(badge_color)),
                    Span::raw(" "),
                    Span::raw(body_preview),
                    Span::styled(proj, Style::default().fg(theme_secondary)),
                    Span::styled(format!(" {ago}"), Style::default().fg(Color::DarkGray)),
                ]);
                ListItem::new(line)
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        f.render_stateful_widget(list, inner_chunks[1], &mut self.scratch.list_state);
    }

    fn render_today_panel(&mut self, f: &mut Frame, area: Rect) {
        let focused = self.panel_focus == PanelFocus::Today;
        let border_color = if focused {
            self.theme.accent
        } else {
            self.theme.border_dim
        };

        let today_len = self.tasks.today_entries().len();
        let title = format!(" Today ({today_len}) ");

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(title);

        let inner = block.inner(area);
        f.render_widget(block, area);

        // Materialize pending effects for this pane.
        self.materialize_pane_effects(area, focused);

        if today_len == 0 {
            f.render_widget(
                Paragraph::new("  Nothing for today.")
                    .style(Style::default().fg(Color::DarkGray)),
                inner,
            );
            return;
        }

        let list_width = inner.width as usize;
        let theme_status_open = self.theme.status_open;
        let theme_status_done = self.theme.status_done;
        let theme_status_blocked = self.theme.status_blocked;
        let theme_status_cancelled = self.theme.status_cancelled;

        let today = self.tasks.today_entries();
        let items: Vec<ListItem> = today
            .iter()
            .map(|e| {
                let status_str = entry_status(e);
                let glyph = theme::status_glyph(status_str);
                let glyph_color = match status_str {
                    "done" => theme_status_done,
                    "blocked" => theme_status_blocked,
                    "cancelled" => theme_status_cancelled,
                    _ => theme_status_open,
                };
                let priority = e
                    .tags
                    .principal
                    .iter()
                    .find_map(|t| {
                        if let PrincipalTag::Priority(p) = t {
                            Some(p.as_str())
                        } else {
                            None
                        }
                    })
                    .unwrap_or("");

                let fixed = 8usize;
                let body_width = list_width.saturating_sub(fixed);
                let body = truncate_str(&e.body, body_width);

                let line = Line::from(vec![
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::raw(body),
                    Span::styled(
                        format!(" {priority}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]);
                ListItem::new(line)
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        f.render_stateful_widget(list, inner, &mut self.tasks.today_state);
    }

    fn render_activity_panel(&mut self, f: &mut Frame, area: Rect) {
        let focused = self.panel_focus == PanelFocus::Activity;
        let border_color = if focused {
            self.theme.accent
        } else {
            self.theme.border_dim
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(" Activity ");

        let inner = block.inner(area);
        f.render_widget(block, area);

        // Materialize pending effects for this pane.
        self.materialize_pane_effects(area, focused);

        let scroll = self.activity.scroll;
        let visible_h = inner.height as usize;

        let items: Vec<ListItem> = self
            .activity
            .lines
            .iter()
            .skip(scroll)
            .take(visible_h)
            .map(|(line, color)| {
                ListItem::new(Line::from(Span::styled(
                    line.as_str(),
                    Style::default().fg(*color),
                )))
            })
            .collect();

        f.render_widget(List::new(items), inner);
    }

    fn render_tasks_fullscreen(&mut self, f: &mut Frame, area: Rect) {
        let sf = self.tasks.status_filter;
        let filtered = self.tasks.filtered_entries();
        let total = self.tasks.entries.len();

        let border_color = self.theme.accent;
        let title = format!(
            " Tasks ({}/{}) [s: {}] ",
            filtered.len(),
            total,
            sf.label()
        );

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(title);

        let inner = block.inner(area);
        f.render_widget(block, area);

        let list_width = inner.width as usize;
        let theme_status_open = self.theme.status_open;
        let theme_status_done = self.theme.status_done;
        let theme_status_blocked = self.theme.status_blocked;
        let theme_status_cancelled = self.theme.status_cancelled;

        let items: Vec<ListItem> = filtered
            .iter()
            .map(|e| {
                let status_str = entry_status(e);
                let glyph = theme::status_glyph(status_str);
                let glyph_color = match status_str {
                    "done" => theme_status_done,
                    "blocked" => theme_status_blocked,
                    "cancelled" => theme_status_cancelled,
                    _ => theme_status_open,
                };
                let proj = e
                    .project
                    .as_ref()
                    .map(|p| p.0.as_str())
                    .unwrap_or("—");
                let priority = e
                    .tags
                    .principal
                    .iter()
                    .find_map(|t| {
                        if let PrincipalTag::Priority(p) = t {
                            Some(p.as_str())
                        } else {
                            None
                        }
                    })
                    .unwrap_or("");
                let when = e
                    .tags
                    .principal
                    .iter()
                    .find_map(|t| {
                        if let PrincipalTag::When(w) = t {
                            Some(w.as_str())
                        } else {
                            None
                        }
                    })
                    .unwrap_or("");

                let proj_w = 12usize;
                let pri_w = 4usize;
                let when_w = 6usize;
                let fixed = 2 + proj_w + pri_w + when_w + 4;
                let body_width = list_width.saturating_sub(fixed);
                let body = truncate_str(&e.body, body_width);
                let dim = status_str == "done" || status_str == "cancelled";
                let body_color = if dim { Color::DarkGray } else { Color::Reset };

                let line = Line::from(vec![
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::styled(body, Style::default().fg(body_color)),
                    Span::styled(
                        format!("  {proj:<proj_w$}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!(" {priority:<pri_w$}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!(" {when:<when_w$}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]);
                ListItem::new(line)
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        f.render_stateful_widget(list, inner, &mut self.tasks.all_state);
    }

    fn render_detail_strip(&self, f: &mut Frame, area: Rect) {
        let title = match self.cursor_entry() {
            Some(e) => {
                let id_str = e.id.to_string();
                format!(" {} · {} ", crate::tui::theme::kind_badge(e.kind), &id_str[..8])
            }
            None => " Detail ".to_string(),
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.theme.border_dim))
            .title(title);

        let inner = block.inner(area);
        f.render_widget(block, area);

        let entry = match self.cursor_entry() {
            Some(e) => e,
            None => {
                f.render_widget(
                    Paragraph::new("  Navigate to an entry to see details.")
                        .style(Style::default().fg(Color::DarkGray)),
                    inner,
                );
                return;
            }
        };

        let status_str = entry_status(entry);
        let glyph = theme::status_glyph(status_str);
        let glyph_color = self.theme.status_color(status_str);
        let badge = theme::kind_badge(entry.kind);
        let badge_color = self.theme.kind_color(entry.kind);
        let proj = entry
            .project
            .as_ref()
            .map(|p| p.0.as_str())
            .unwrap_or("—");
        let id_str = entry.id.to_string();
        let id_short = &id_str[..8];
        let created_ago = theme::time_ago(entry.created_at.physical_ms);
        let modified_ago = theme::time_ago(entry.last_modified_at.physical_ms);

        let body_width = inner.width.saturating_sub(8) as usize;
        let body_preview = truncate_str(&entry.body, body_width);

        let is_todo = entry.kind == EntryKind::Todo;
        let hint = if is_todo {
            "  [d] done  [c] cancel  [b] block  [Enter] detail  [^h/l] panel"
        } else {
            "  [Enter] detail  [Tab] tabs  [^h/l] panel  [/] filter  [#] tags"
        };

        let mut tag_spans: Vec<Span> =
            vec![Span::styled("  Tags: ", Style::default().fg(Color::DarkGray))];
        if entry.tags.principal.is_empty() && entry.tags.free.is_empty() {
            tag_spans.push(Span::styled("—", Style::default().fg(Color::DarkGray)));
        } else {
            let secondary = self.theme.secondary;
            for t in &entry.tags.principal {
                let text = format!(" {}:{} ", t.prefix(), t.value());
                tag_spans.push(Span::styled(
                    text,
                    Style::default().bg(secondary).fg(Color::Black),
                ));
                tag_spans.push(Span::raw(" "));
            }
            for ft in &entry.tags.free {
                let text = format!(" #{ft} ");
                tag_spans.push(Span::styled(
                    text,
                    Style::default().bg(Color::DarkGray).fg(Color::White),
                ));
                tag_spans.push(Span::raw(" "));
            }
        }

        let lines = vec![
            Line::from(vec![
                Span::raw("  "),
                Span::styled(glyph, Style::default().fg(glyph_color)),
                Span::raw(" "),
                Span::styled(
                    badge,
                    Style::default()
                        .fg(badge_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        " · {proj} · {id_short} · created {created_ago} · modified {modified_ago}"
                    ),
                    Style::default().fg(Color::DarkGray),
                ),
            ]),
            Line::from(vec![
                Span::styled("  Body: ", Style::default().fg(Color::DarkGray)),
                Span::raw(body_preview),
            ]),
            Line::from(tag_spans),
            Line::from(Span::styled(hint, Style::default().fg(Color::DarkGray))),
        ];

        f.render_widget(Paragraph::new(lines), inner);
    }

    fn render_footer(&self, f: &mut Frame, area: Rect) {
        // Input modes: command line at bottom with yellow text, no background.
        match self.mode {
            Mode::Command | Mode::Search | Mode::TagFilter => {
                let text = match self.mode {
                    Mode::Command => format!(" :{}_", self.command),
                    Mode::Search => format!(" /{}_", self.search_query),
                    Mode::TagFilter => format!(" #{}_", self.tag_filter),
                    _ => unreachable!(),
                };
                f.render_widget(
                    Paragraph::new(text)
                        .style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                    area,
                );
                return;
            }
            _ => {}
        }

        // Status message: accent fg on accent-dimmed bg.
        if !self.status.is_empty() {
            f.render_widget(
                Paragraph::new(format!("  {}", self.status)).style(
                    Style::default()
                        .fg(Color::Black)
                        .bg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                area,
            );
            return;
        }

        // Normal hints: accent bg, black text — vim-style statusbar.
        let text = match self.view {
            AppView::Tasks => {
                " j/k  d/c/b lifecycle  s filter  t inspector  Enter detail  ? help  :q quit"
            }
            AppView::Inspector => match self.panel_focus {
                PanelFocus::Left => {
                    " j/k  Tab/] tabs  / search  ^h/l panel  t tasks  ? help  :q quit"
                }
                PanelFocus::Today => {
                    " j/k  d done  c cancel  b block  ^h left  ^j activity  Esc back"
                }
                PanelFocus::Activity => {
                    " j/k scroll  ^k today  ^h left  Esc back  :q quit"
                }
            },
        };

        f.render_widget(
            Paragraph::new(text).style(
                Style::default()
                    .fg(Color::Black)
                    .bg(self.theme.accent),
            ),
            area,
        );
    }

    fn render_help(&mut self, f: &mut Frame, area: Rect) {
        let popup = centered_rect(64, 26, area);
        f.render_widget(Clear, popup);

        // Materialize help-open effect.
        if self.pending_effects.contains(&EffectId::HelpOpen) {
            self.pending_effects.retain(|k| *k != EffectId::HelpOpen);
            self.effects.add_unique_effect(EffectId::HelpOpen, overlay_open_effect().with_area(popup));
        }
        let help_text = vec![
            Line::from(vec![Span::styled(
                " Keybindings",
                Style::default().add_modifier(Modifier::BOLD),
            )]),
            Line::from(""),
            Line::from("  j / ↓       navigate down"),
            Line::from("  k / ↑       navigate up"),
            Line::from("  Tab / ]     cycle inspector tabs forward (left panel only)"),
            Line::from("  Shift+Tab / [  cycle inspector tabs backward"),
            Line::from("  Ctrl+h      focus left panel"),
            Line::from("  Ctrl+l      focus Today panel"),
            Line::from("  Ctrl+j      Today → Activity"),
            Line::from("  Ctrl+k      Activity → Today"),
            Line::from("  t           toggle tasks full-screen"),
            Line::from("  :           command mode"),
            Line::from("  /           search (filter by body text)"),
            Line::from("  #           tag filter"),
            Line::from("  Enter       open full detail overlay"),
            Line::from("  Esc         back / close"),
            Line::from("  ?           toggle this help"),
            Line::from("  :q          quit"),
            Line::from(""),
            Line::from("  Today / Tasks panel"),
            Line::from("  d  mark done    c  cancel    b  block"),
            Line::from("  s  cycle status filter (tasks view)"),
            Line::from(""),
            Line::from("  Detail overlay"),
            Line::from("  d/c/b  lifecycle   e  edit body   D  delete"),
            Line::from("  +  add tag   -  remove tags   K  cycle kind   Esc  close"),
        ];
        let help = Paragraph::new(help_text)
            .block(Block::default().borders(Borders::ALL).title(" Help "))
            .style(Style::default().bg(Color::Black));
        f.render_widget(help, popup);
    }

    fn render_detail_overlay(&mut self, f: &mut Frame, area: Rect) {
        let entry = match &self.detail_entry {
            Some(e) => e,
            None => return,
        };
        // Clone what we need before the mutable borrow.
        let entry = entry.clone();
        let entry = &entry;

        let popup = centered_rect(70, 22, area);
        f.render_widget(Clear, popup);

        // Materialize overlay-open effect.
        if self.pending_effects.contains(&EffectId::OverlayOpen) {
            self.pending_effects.retain(|k| *k != EffectId::OverlayOpen);
            self.effects.add_unique_effect(EffectId::OverlayOpen, overlay_open_effect().with_area(popup));
        }

        let status_str = entry_status(entry);
        let kind_str = match entry.kind {
            EntryKind::Idea => "idea",
            EntryKind::Todo => "todo",
            EntryKind::Note => "note",
            EntryKind::Capture => "capture",
        };
        let proj_str = entry.project.as_ref().map(|p| p.0.as_str()).unwrap_or("—");

        let tags_str = {
            let mut parts: Vec<String> = Vec::new();
            if let Some(p) = &entry.project {
                parts.push(format!("project:{}", p.0));
            }
            for t in &entry.tags.principal {
                parts.push(format!("{}:{}", t.prefix(), t.value()));
            }
            for ft in &entry.tags.free {
                parts.push(format!("#{ft}"));
            }
            if parts.is_empty() {
                "—".to_string()
            } else {
                parts.join("  ")
            }
        };

        let body_display = if let Some(buf) = &self.edit_buffer {
            format!("  [editing] {buf}_")
        } else {
            format!("  {}", entry.body)
        };

        let mut lines = vec![
            Line::from(""),
            Line::from(format!("  ID:      {}", entry.id)),
            Line::from(format!("  Kind:    {kind_str}  [K] cycle")),
            Line::from(format!("  Project: {proj_str}")),
            Line::from(format!("  Status:  {status_str}")),
            Line::from(format!("  Tags:    {tags_str}")),
            Line::from(""),
            Line::from(body_display),
            Line::from(""),
        ];

        if self.delete_confirm {
            lines.push(Line::from(vec![Span::styled(
                "  Delete this entry? [y] confirm  [n] cancel",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )]));
        } else if self.edit_buffer.is_some() {
            lines.push(Line::from("  Enter: save  Esc: cancel edit"));
        } else if let Some(input) = &self.tag_input {
            lines.push(Line::from(format!("  [+] {input}_")));
            lines.push(Line::from("  Enter: apply  Esc: cancel"));
        } else if self.tag_remove_active {
            lines.push(Line::from(vec![Span::styled(
                "  Remove tags: [j/k] nav  [Space] toggle  [Enter] confirm  [Esc] cancel",
                Style::default().fg(Color::Yellow),
            )]));
            for (i, tag_str) in self.tag_remove_items.iter().enumerate() {
                let check = if self.tag_remove_toggled.contains(&i) {
                    "[x]"
                } else {
                    "[ ]"
                };
                let style = if i == self.tag_remove_cursor {
                    Style::default()
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                lines.push(Line::from(vec![Span::styled(
                    format!("  {check} {tag_str}"),
                    style,
                )]));
            }
        } else {
            let is_todo = entry.kind == EntryKind::Todo;
            if is_todo {
                lines.push(Line::from(
                    "  [d] done  [c] cancel  [b] block  [e] edit  [+] add tag  [-] remove tag",
                ));
                lines.push(Line::from("  [D] delete  [K] cycle kind  [Esc] close"));
            } else {
                lines.push(Line::from(
                    "  [e] edit body  [+] add tag  [-] remove tag  [K] cycle kind",
                ));
                lines.push(Line::from("  [D] delete  [Esc] close"));
            }
        }

        let detail = Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(self.theme.accent))
                    .title(" Entry Detail "),
            )
            .style(Style::default().bg(Color::Black));
        f.render_widget(detail, popup);
    }
}

pub fn entry_status(entry: &Entry) -> &str {
    entry
        .tags
        .principal
        .iter()
        .find_map(|t| {
            if let PrincipalTag::Status(s) = t {
                Some(s.as_str())
            } else {
                None
            }
        })
        .unwrap_or("open")
}

fn entry_matches_tag_filter(entry: &Entry, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let lower = filter.to_lowercase();
    entry.tags.principal.iter().any(|t| {
        format!("{}:{}", t.prefix(), t.value())
            .to_lowercase()
            .contains(&lower)
    }) || entry.tags.free.iter().any(|f| {
        format!("#{f}").to_lowercase().contains(&lower)
            || f.to_lowercase().contains(&lower)
    })
}

fn truncate_str(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_string()
    } else {
        let truncated: String = chars[..max.saturating_sub(1)].iter().collect();
        format!("{truncated}…")
    }
}

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(r.height.saturating_sub(height) / 2),
            Constraint::Length(height),
            Constraint::Min(0),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
