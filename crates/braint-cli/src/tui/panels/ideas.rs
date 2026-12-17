//! Ideas panel — renders `EntryKind::Idea` entries filtered by the active Sidebar scope.

use crate::tui::app::{App, PaneFocus};
use crate::tui::panels::{list_highlight_style, render_entry_badges, render_panel_empty};
use crate::tui::theme;
use crate::tui::utils::truncate_str;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{List, ListItem, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(area);

    let triage_key = app.keymap.triage.label();
    let cap_key = app.keymap.capture.label();
    let sel_key = app.keymap.select.label();
    let untriaged = app.cache.untriaged_count;
    let hint = format!(
        "  [{triage_key}] triage scratch ({untriaged})  [{cap_key}] capture  [{sel_key}] select"
    );
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.idea_indices.is_empty() {
        render_panel_empty(
            f,
            list_area,
            &format!("No ideas in this scope. Press [{cap_key}] to capture an idea."),
        );
        return;
    }

    let list_width = list_area.width as usize;
    let has_selection = !app.selected_ids.is_empty();
    let pinned_count = app.cache.pinned_idea_count;
    let accent = app.theme.accent;
    let secondary = app.theme.secondary;
    let focused = app.pane_focus == PaneFocus::Main;

    let items: Vec<ListItem> = app
        .cache
        .idea_indices
        .iter()
        .enumerate()
        .filter_map(|(pos, &idx)| app.entries.get(idx).map(|e| (pos < pinned_count, e)))
        .map(|(is_pinned, e)| {
            let projs = e.projects();
            let proj_badge = if projs.is_empty() {
                "scratch".to_string()
            } else {
                projs.join(",")
            };
            let ago = theme::time_ago(e.updated_hlc.physical_ms());
            let extra = (if is_pinned { 2 } else { 0 })
                + (if has_selection { 4 } else { 0 })
                + proj_badge.len().min(16)
                + ago.len()
                + 8;
            let title_width = list_width.saturating_sub(extra);

            let mut spans = vec![Span::raw(" ")];
            spans.extend(render_entry_badges(
                app.selected_ids.contains(&e.id),
                is_pinned,
                has_selection,
                accent,
            ));
            spans.push(Span::styled("✦ ", Style::default().fg(accent)));
            spans.push(Span::raw(truncate_str(&e.title, title_width)));
            let proj_color = if projs.is_empty() {
                Color::Yellow
            } else {
                secondary
            };
            spans.push(Span::styled(
                format!(" {}", truncate_str(&proj_badge, 16)),
                Style::default().fg(proj_color),
            ));
            spans.push(Span::styled(
                format!(" {ago}"),
                Style::default().fg(Color::DarkGray),
            ));

            ListItem::new(Line::from(spans))
        })
        .collect();

    let (hl_style, hl_sym) = list_highlight_style(focused, &app.theme);
    let list = List::new(items)
        .highlight_style(hl_style)
        .highlight_symbol(hl_sym);

    f.render_stateful_widget(list, list_area, &mut app.ideas_state);
}
