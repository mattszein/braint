//! Tasks & Today panel — renders cached tasks including pinned `scope:always` items.

use crate::tui::app::App;
use crate::tui::panels::{render_entry_badges, render_panel_empty};
use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};
use braint_proto::Entry;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateFilter {
    #[default]
    Today,
    All,
}

impl DateFilter {
    pub const fn label(self) -> &'static str {
        match self {
            DateFilter::Today => "today",
            DateFilter::All => "all",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            DateFilter::Today => DateFilter::All,
            DateFilter::All => DateFilter::Today,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusFilter {
    #[default]
    Open,
    Doing,
    Blocked,
    Done,
    Cancelled,
    All,
}

impl StatusFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::Open => Self::Doing,
            Self::Doing => Self::Blocked,
            Self::Blocked => Self::Done,
            Self::Done => Self::Cancelled,
            Self::Cancelled => Self::All,
            Self::All => Self::Open,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Doing => "doing",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
            Self::All => "all",
        }
    }

    pub fn matches(self, entry: &Entry) -> bool {
        let status = entry_status(entry);
        match self {
            Self::All => true,
            Self::Open => status == "open",
            Self::Doing => status == "doing" || status == "in_progress",
            Self::Blocked => status == "blocked",
            Self::Done => status == "done",
            Self::Cancelled => status == "cancelled",
        }
    }
}

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(area);

    let pin_note = if app.cache.pinned_task_count > 0 {
        format!("  ·  ★ {} pinned", app.cache.pinned_task_count)
    } else {
        String::new()
    };
    let hint = format!(
        "  [s] status: {}   [w] date: {}{pin_note}",
        app.tasks_status_filter.label(),
        app.tasks_date_filter.label()
    );
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.task_indices.is_empty() {
        render_panel_empty(
            f,
            list_area,
            "No matching tasks. Press [w] for all dates or [s] for all statuses.",
        );
        return;
    }

    let list_width = list_area.width as usize;
    let has_selection = !app.selected_ids.is_empty();
    let pinned_count = app.cache.pinned_task_count;
    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let items: Vec<ListItem> = app
        .cache
        .task_indices
        .iter()
        .enumerate()
        .filter_map(|(pos, &idx)| app.entries.get(idx).map(|e| (pos < pinned_count, e)))
        .map(|(is_pinned, e)| {
            let status_str = entry_status(e);
            let glyph = theme::status_glyph(status_str);
            let glyph_color = app.theme.status_color(status_str);
            let priority = e.tag_value("priority").unwrap_or("");
            let proj = e.first_project().unwrap_or("");

            let extra = (if is_pinned { 2 } else { 0 })
                + (if has_selection { 4 } else { 0 })
                + (if proj.is_empty() {
                    0
                } else {
                    proj.len().min(10) + 2
                })
                + (if priority.is_empty() {
                    0
                } else {
                    priority.len() + 1
                });

            let title_width = list_width.saturating_sub(8 + extra);
            let title = truncate_str(&e.title, title_width);

            let mut spans = vec![Span::raw(" ")];
            spans.extend(render_entry_badges(
                e,
                is_pinned,
                app.selected_ids.contains(&e.id),
                has_selection,
                accent,
                secondary,
            ));
            spans.push(Span::styled(glyph, Style::default().fg(glyph_color)));
            spans.push(Span::raw(" "));
            spans.push(Span::raw(title));

            if !proj.is_empty() {
                spans.push(Span::styled(
                    format!(" {}", truncate_str(proj, 10)),
                    Style::default().fg(secondary),
                ));
            }
            if !priority.is_empty() {
                spans.push(Span::styled(
                    format!(" !{priority}"),
                    Style::default().fg(Color::Yellow),
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");

    f.render_stateful_widget(list, list_area, &mut app.tasks_state);
}
