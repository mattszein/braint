//! Notes & triaged Ideas panel backed by `ViewCache::note_indices`.

use crate::tui::app::App;
use crate::tui::panels::{render_entry_badges, render_panel_empty};
use crate::tui::theme;
use crate::tui::utils::truncate_str;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(area);

    let hint = format!(
        "  [m] kind: {}   [n] new note   [Enter] detail",
        app.notes_filter.label()
    );
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.note_indices.is_empty() {
        render_panel_empty(f, list_area, "No notes or ideas in this view.");
        return;
    }

    let list_width = list_area.width as usize;
    let has_selection = !app.selected_ids.is_empty();
    let pinned_count = app.cache.pinned_note_count;
    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let items: Vec<ListItem> = app
        .cache
        .note_indices
        .iter()
        .enumerate()
        .filter_map(|(pos, &idx)| app.entries.get(idx).map(|e| (pos < pinned_count, e)))
        .map(|(is_pinned, e)| {
            let badge = theme::kind_badge(e.kind);
            let badge_color = app.theme.kind_color(e.kind);
            let proj = e.first_project().unwrap_or("");
            let ago = theme::time_ago(e.updated_hlc.physical_ms());

            let extra = (if is_pinned { 2 } else { 0 })
                + (if has_selection { 4 } else { 0 })
                + (if proj.is_empty() {
                    0
                } else {
                    proj.len().min(10) + 2
                })
                + ago.len()
                + 10;
            let title_width = list_width.saturating_sub(extra);

            let mut spans = vec![Span::raw(" ")];
            spans.extend(render_entry_badges(
                e,
                is_pinned,
                app.selected_ids.contains(&e.id),
                has_selection,
                accent,
                secondary,
            ));
            spans.push(Span::styled(badge, Style::default().fg(badge_color)));
            spans.push(Span::raw("  "));
            spans.push(Span::raw(truncate_str(&e.title, title_width)));

            if !proj.is_empty() {
                spans.push(Span::styled(
                    format!(" {}", truncate_str(proj, 10)),
                    Style::default().fg(secondary),
                ));
            }
            spans.push(Span::styled(
                format!(" {ago}"),
                Style::default().fg(Color::DarkGray),
            ));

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

    f.render_stateful_widget(list, list_area, &mut app.notes_state);
}
