//! Scratch panel — renders truly untriaged entries (without `project:` tags) from `ViewCache`.

use crate::tui::app::App;
use crate::tui::panels::{render_entry_badges, render_panel_empty};
use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};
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

    let triage_key = app.keymap.triage.label();
    let cap_key = app.keymap.capture.label();
    let sel_key = app.keymap.select.label();
    let hint =
        format!("  [{triage_key}] triage untriaged  [{cap_key}] capture  [{sel_key}] select");
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.scratch_indices.is_empty() {
        render_panel_empty(
            f,
            list_area,
            &format!("Scratch is empty. Press [{cap_key}] to capture an idea."),
        );
        return;
    }

    let list_width = list_area.width as usize;
    let has_selection = !app.selected_ids.is_empty();
    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let items: Vec<ListItem> = app
        .cache
        .scratch_indices
        .iter()
        .filter_map(|&idx| app.entries.get(idx))
        .map(|e| {
            let status_str = entry_status(e);
            let glyph = theme::status_glyph(status_str);
            let glyph_color = app.theme.status_color(status_str);
            let badge = theme::kind_badge(e.kind);
            let badge_color = app.theme.kind_color(e.kind);

            let first_tag = e.tags.first();
            let tag_reserve = first_tag.map_or(0, |t| t.len() + 3);
            let sel_reserve = if has_selection { 4 } else { 0 };
            let fixed = 18 + tag_reserve + sel_reserve;
            let title_width = list_width.saturating_sub(fixed);
            let title_preview = truncate_str(&e.title, title_width);
            let ago = theme::time_ago(e.created_hlc.physical_ms());

            let mut spans = vec![Span::raw(" ")];
            spans.extend(render_entry_badges(
                e,
                false,
                app.selected_ids.contains(&e.id),
                has_selection,
                accent,
                secondary,
            ));
            spans.push(Span::styled(glyph, Style::default().fg(glyph_color)));
            spans.push(Span::raw(" "));
            spans.push(Span::styled(badge, Style::default().fg(badge_color)));
            spans.push(Span::raw(" "));
            spans.push(Span::raw(title_preview));

            if let Some(t) = first_tag {
                let chip_style = if t.contains(':') {
                    Style::default().bg(secondary).fg(Color::Black)
                } else {
                    Style::default().bg(Color::DarkGray).fg(Color::White)
                };
                spans.push(Span::raw(" "));
                spans.push(Span::styled(format!(" {t} "), chip_style));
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

    f.render_stateful_widget(list, list_area, &mut app.scratch_state);
}
