use braint_proto::{Entry, EntryChange, PrincipalTag};
use chrono::Local;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph},
};

use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};

use super::{Panel, PanelCtx};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateFilter {
    #[default]
    Today,
    All,
}

impl DateFilter {
    pub fn label(self) -> &'static str {
        match self {
            DateFilter::Today => "today",
            DateFilter::All => "all",
        }
    }

    pub fn next(self) -> Self {
        match self {
            DateFilter::Today => DateFilter::All,
            DateFilter::All => DateFilter::Today,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    Open,
    InProgress,
    Done,
    Blocked,
    Cancelled,
    All,
}

impl StatusFilter {
    pub fn next(self) -> Self {
        match self {
            Self::Open => Self::InProgress,
            Self::InProgress => Self::Done,
            Self::Done => Self::Blocked,
            Self::Blocked => Self::Cancelled,
            Self::Cancelled => Self::All,
            Self::All => Self::Open,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::InProgress => "in_progress",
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
            Self::InProgress => status == "in_progress",
            Self::Done => status == "done",
            Self::Blocked => status == "blocked",
            Self::Cancelled => status == "cancelled",
        }
    }
}

pub struct TasksPanel {
    pub entries: Vec<Entry>,
    pub today_state: ListState,
    pub all_state: ListState,
    pub panel_state: ListState,
    pub status_filter: StatusFilter,
    pub date_filter: DateFilter,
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
            panel_state: ListState::default(),
            status_filter: StatusFilter::Open,
            date_filter: DateFilter::default(),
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
        let today = today_date();
        self.entries
            .iter()
            .filter(|e| {
                let is_open = entry_status(e) == "open";
                let when_today = e
                    .tags
                    .principal
                    .iter()
                    .any(|t| matches!(t, PrincipalTag::When(w) if w == &today));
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
        let i = self
            .today_state
            .selected()
            .map(|i| (i + 1) % len)
            .unwrap_or(0);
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
        let i = self
            .all_state
            .selected()
            .map(|i| (i + 1) % len)
            .unwrap_or(0);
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

    pub fn panel_entries(&self, date_filter: DateFilter) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                if !self.status_filter.matches(e) {
                    return false;
                }
                match date_filter {
                    DateFilter::Today => {
                        let today = today_date();
                        e.tags
                            .principal
                            .iter()
                            .any(|t| matches!(t, PrincipalTag::When(w) if w == &today))
                    }
                    DateFilter::All => true,
                }
            })
            .collect()
    }

    pub fn panel_selected_entry(&self) -> Option<&Entry> {
        let entries = self.panel_entries(self.date_filter);
        self.panel_state
            .selected()
            .and_then(|i| entries.get(i).copied())
    }

    pub fn clamp_selection(&mut self) {
        let entries = self.panel_entries(self.date_filter);
        match self.panel_state.selected() {
            None if !entries.is_empty() => self.panel_state.select(Some(0)),
            Some(i) if i >= entries.len() => {
                self.panel_state
                    .select(if entries.is_empty() { None } else { Some(0) });
            }
            _ => {}
        }
    }

    pub fn nav_next_panel(&mut self) {
        let len = self.panel_entries(self.date_filter).len();
        if len == 0 {
            return;
        }
        let i = self
            .panel_state
            .selected()
            .map(|i| (i + 1) % len)
            .unwrap_or(0);
        self.panel_state.select(Some(i));
    }

    pub fn nav_prev_panel(&mut self) {
        let len = self.panel_entries(self.date_filter).len();
        if len == 0 {
            return;
        }
        let i = self
            .panel_state
            .selected()
            .map(|i| if i == 0 { len - 1 } else { i - 1 })
            .unwrap_or(0);
        self.panel_state.select(Some(i));
    }
}

/// Returns today's date as `YYYYMMDD` string (e.g. `"20260521"`).
fn today_date() -> String {
    Local::now().format("%Y%m%d").to_string()
}

impl Panel for TasksPanel {
    fn render(&mut self, f: &mut Frame, area: Rect, ctx: &PanelCtx) {
        let date_filter = self.date_filter;
        let panel_len = self.panel_entries(date_filter).len();

        let hint = format!(
            "  [s] {}  [w] {}",
            self.status_filter.label(),
            self.date_filter.label()
        );

        let inner_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(0)])
            .split(area);

        f.render_widget(
            Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
            inner_chunks[0],
        );

        let list_area = inner_chunks[1];

        if panel_len == 0 {
            f.render_widget(
                Paragraph::new("  Nothing here.").style(Style::default().fg(Color::DarkGray)),
                list_area,
            );
            return;
        }

        let list_width = list_area.width as usize;
        let theme_status_open = ctx.theme.status_open;
        let theme_status_done = ctx.theme.status_done;
        let theme_status_blocked = ctx.theme.status_blocked;
        let theme_status_cancelled = ctx.theme.status_cancelled;

        let panel_entries = self.panel_entries(date_filter);
        let items: Vec<ListItem> = panel_entries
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
                let body = truncate_str(e.body.as_str(), body_width);

                ListItem::new(Line::from(vec![
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::raw(body),
                    Span::styled(format!(" {priority}"), Style::default().fg(Color::DarkGray)),
                ]))
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        f.render_stateful_widget(list, list_area, &mut self.panel_state);
    }
}
