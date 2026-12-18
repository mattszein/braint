//! 3-axis Left Sidebar: Scope switcher, Scratch/Projects, and Categories.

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
        .sidebar_items
        .iter()
        .map(|entry| match &entry.kind {
            SidebarKind::ScopeHeader => {
                let scope_val = app.scope_filter.as_deref().unwrap_or("All");
                let text = format!(" Scope: [{scope_val}]");
                ListItem::new(Line::from(vec![
                    Span::styled(
                        truncate_str(&text, width.saturating_sub(6)),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" [S]", Style::default().fg(Color::DarkGray)),
                ]))
            }
            SidebarKind::All => {
                let active = entry.matches_project_filter(&app.sidebar_filter);
                let count_str = format!(" ({})", entry.count);
                let label_style = if active {
                    Style::default().fg(accent).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled("◆ ", Style::default().fg(secondary)),
                    Span::styled("All", label_style),
                    Span::styled(count_str, Style::default().fg(Color::DarkGray)),
                ]))
            }
            SidebarKind::Scratch => {
                let active = entry.matches_project_filter(&app.sidebar_filter);
                let count_str = format!(" ({})", entry.count);
                let label_style = if active {
                    Style::default().fg(accent).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled("◇ ", Style::default().fg(Color::Yellow)),
                    Span::styled("Scratch", label_style),
                    Span::styled(count_str, Style::default().fg(Color::DarkGray)),
                ]))
            }
            SidebarKind::Project(name) => {
                let is_focused_lens = app
                    .focus_project
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(name));
                let active = entry.matches_project_filter(&app.sidebar_filter);
                let prefix = if is_focused_lens {
                    Span::styled(
                        "★ ",
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled("· ", Style::default().fg(Color::DarkGray))
                };
                let count_str = format!(" ({})", entry.count);
                let label_max = width.saturating_sub(count_str.len() + 5);
                let label_style = if active {
                    Style::default().fg(accent).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    prefix,
                    Span::styled(truncate_str(name, label_max), label_style),
                    Span::styled(count_str, Style::default().fg(Color::DarkGray)),
                ]))
            }
            SidebarKind::Category(cat) => {
                let active = app
                    .category_filter
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(cat));
                let prefix = if active {
                    Span::styled(
                        "● ",
                        Style::default().fg(accent).add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled("◎ ", Style::default().fg(secondary))
                };
                let count_str = format!(" ({})", entry.count);
                let label_max = width.saturating_sub(count_str.len() + 5);
                let label_style = if active {
                    Style::default().fg(accent).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray)
                };
                ListItem::new(Line::from(vec![
                    prefix,
                    Span::styled(truncate_str(cat, label_max), label_style),
                    Span::styled(count_str, Style::default().fg(Color::DarkGray)),
                ]))
            }
        })
        .collect();

    let (hl_style, hl_sym) = list_highlight_style(focused, &app.theme);
    let list = List::new(items)
        .highlight_style(hl_style)
        .highlight_symbol(hl_sym);

    f.render_stateful_widget(list, area, &mut app.sidebar_state);
}
