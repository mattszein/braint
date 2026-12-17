//! Projects & Focus Lens sidebar panel.

use crate::tui::app::cache::SidebarKind;
use crate::tui::app::{App, PaneFocus};
use crate::tui::panels::list_highlight_style;
use crate::tui::utils::truncate_str;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    let width = area.width as usize;
    let accent = app.theme.accent;
    let secondary = app.theme.secondary;
    let focused = app.pane_focus == PaneFocus::Sidebar;

    let items: Vec<ListItem> = app
        .cache
        .projects
        .iter()
        .map(|entry| {
            let is_focused_lens = match (&entry.kind, &app.focus_project) {
                (SidebarKind::Project(p), Some(focus)) => p.eq_ignore_ascii_case(focus),
                _ => false,
            };
            let is_active_filter = entry.matches_filter(&app.sidebar_filter);

            let prefix = if is_focused_lens {
                Span::styled(
                    "★ ",
                    Style::default().fg(accent).add_modifier(Modifier::BOLD),
                )
            } else {
                match entry.kind {
                    SidebarKind::All => Span::styled("◆ ", Style::default().fg(secondary)),
                    SidebarKind::Scratch => Span::styled("◇ ", Style::default().fg(Color::Yellow)),
                    SidebarKind::Project(_) => {
                        Span::styled("· ", Style::default().fg(Color::DarkGray))
                    }
                }
            };

            let count_str = format!(" ({})", entry.count);
            let label_max = width.saturating_sub(count_str.len() + 5);
            let label = truncate_str(&entry.label, label_max);
            let label_style = if is_active_filter {
                Style::default().fg(accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };

            ListItem::new(Line::from(vec![
                prefix,
                Span::styled(label, label_style),
                Span::styled(count_str, Style::default().fg(Color::DarkGray)),
            ]))
        })
        .collect();

    let (hl_style, hl_sym) = list_highlight_style(focused, &app.theme);
    let list = List::new(items)
        .highlight_style(hl_style)
        .highlight_symbol(hl_sym);

    f.render_stateful_widget(list, area, &mut app.sidebar_state);
}
