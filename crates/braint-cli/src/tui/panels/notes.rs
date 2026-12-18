//! Unified Notes panel — renders notes & #idea sparks filtered by Scope / Project / Category.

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
        "  [{triage_key}] triage scratch ({untriaged})  [{cap_key}] new note  [{sel_key}] select"
    );
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.note_indices.is_empty() {
        render_panel_empty(
            f,
            list_area,
            &format!("No notes in this view. Press [{cap_key}] to capture a note."),
        );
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
            let is_idea = e.has_tag("#idea");
            let proj = e.first_project().unwrap_or("");
            let first_cat = e.categories().into_iter().next().unwrap_or("");
            let ago = theme::time_ago(e.updated_hlc.physical_ms());

            let extra = (if is_pinned { 2 } else { 0 })
                + (if has_selection { 4 } else { 0 })
                + (if is_idea { 6 } else { 0 })
                + (if proj.is_empty() {
                    0
                } else {
                    proj.len().min(12) + 2
                })
                + (if first_cat.is_empty() {
                    0
                } else {
                    first_cat.len().min(10) + 2
                })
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
            let glyph = if is_idea { "✦ " } else { "✎ " };
            let glyph_color = if is_idea { accent } else { Color::Yellow };
            spans.push(Span::styled(glyph, Style::default().fg(glyph_color)));
            spans.push(Span::raw(truncate_str(&e.title, title_width)));

            if is_idea {
                spans.push(Span::styled(" #idea", Style::default().fg(accent)));
            }
            if !proj.is_empty() {
                spans.push(Span::styled(
                    format!(" {}", truncate_str(proj, 12)),
                    Style::default().fg(secondary),
                ));
            }
            if !first_cat.is_empty() {
                spans.push(Span::styled(
                    format!(" :{}", truncate_str(first_cat, 10)),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            spans.push(Span::styled(
                format!(" {ago}"),
                Style::default().fg(Color::DarkGray),
            ));

            ListItem::new(Line::from(spans))
        })
        .collect();

    let (hl_style, hl_sym) = list_highlight_style(app.pane_focus == PaneFocus::Main, &app.theme);
    let list = List::new(items)
        .highlight_style(hl_style)
        .highlight_symbol(hl_sym);

    f.render_stateful_widget(list, list_area, &mut app.notes_state);
}
