//! Link-creation overlay — pick a target entry and a link type, then confirm.

use crate::tui::App;
use crate::tui::utils::{centered_rect, truncate_str};
use braint_proto::{Entry, LinkDirection};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

const LINK_TYPES: [LinkDirection; 5] = [
    LinkDirection::RelatesTo,
    LinkDirection::ParentOf,
    LinkDirection::ChildOf,
    LinkDirection::Blocks,
    LinkDirection::BlockedBy,
];

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let popup = centered_rect(70, 22, area);
    f.render_widget(Clear, popup);

    let detail_id = app.detail_entry.as_ref().map(|e| e.id);
    let query = app.link_target_query.to_lowercase();
    let candidates: Vec<&Entry> = app
        .scratch
        .entries
        .iter()
        .filter(|e| Some(e.id) != detail_id)
        .filter(|e| query.is_empty() || e.title.to_lowercase().contains(&query))
        .take(50)
        .collect();

    let header = match &app.detail_entry {
        Some(e) => format!(" Link '{}' to: ", truncate_str(&e.title, 40)),
        None => " Link to: ".to_string(),
    };

    let mut lines = vec![Line::from("")];

    if candidates.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No matching entries.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let w = popup.width.saturating_sub(8) as usize;
        for (i, e) in candidates.iter().enumerate() {
            let prefix = if i == app.link_target_cursor {
                "▶ "
            } else {
                "  "
            };
            let style = if i == app.link_target_cursor {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            lines.push(Line::from(vec![
                Span::styled(prefix, style),
                Span::styled(truncate_str(&e.title, w), style),
            ]));
        }
    }

    lines.push(Line::from(""));

    // Link type selector
    let mut type_line: Vec<Span> = vec![Span::styled(
        "  Type: ",
        Style::default().fg(Color::DarkGray),
    )];
    for (i, lt) in LINK_TYPES.iter().enumerate() {
        let label = format!("[{}]", lt);
        let span = if i == app.link_type_cursor {
            Span::styled(
                label,
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(label, Style::default().fg(app.theme.accent))
        };
        type_line.push(span);
        type_line.push(Span::raw(" "));
    }
    lines.push(Line::from(type_line));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  [j/k] navigate  [h/l] type  [Enter] confirm  [Esc] cancel",
        Style::default().fg(Color::DarkGray),
    )));

    let paragraph = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.accent))
                .title(header),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(paragraph, popup);
}
