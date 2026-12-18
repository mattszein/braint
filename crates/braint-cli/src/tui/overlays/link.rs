//! Link-creation overlay — links an Entry or DocumentRef to any target Entry or DocumentRef.

use crate::tui::app::App;
use crate::tui::app::overlay::LinkState;
use crate::tui::utils::{centered_rect, truncate_str};
use braint_proto::LinkDirection;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub const LINK_TYPES: [LinkDirection; 5] = [
    LinkDirection::RelatesTo,
    LinkDirection::ParentOf,
    LinkDirection::ChildOf,
    LinkDirection::Blocks,
    LinkDirection::BlockedBy,
];

pub fn render(app: &mut App, state: &LinkState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(72, 22, area);
    f.render_widget(Clear, popup);

    let header = format!(" Link '{}' to: ", truncate_str(&state.from_title, 40));

    let mut lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  Filter: ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{}_", state.query)),
        ]),
        Line::from(""),
    ];

    if state.targets.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No matching targets.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let w = popup.width.saturating_sub(14) as usize;
        let max_rows = (popup.height as usize).saturating_sub(9).max(1);
        let scroll = state
            .target_cursor
            .saturating_sub(max_rows.saturating_sub(1));
        for (i, cand) in state.targets.iter().enumerate().skip(scroll).take(max_rows) {
            let prefix = if i == state.target_cursor {
                "▶ "
            } else {
                "  "
            };
            let style = if i == state.target_cursor {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            lines.push(Line::from(vec![
                Span::styled(prefix, style),
                Span::styled(
                    format!("[{}] ", cand.badge),
                    Style::default().fg(app.theme.secondary),
                ),
                Span::styled(truncate_str(&cand.title, w), style),
            ]));
        }
    }

    lines.push(Line::from(""));

    let mut type_line: Vec<Span> = vec![Span::styled(
        "  Type: ",
        Style::default().fg(Color::DarkGray),
    )];
    for (i, lt) in LINK_TYPES.iter().enumerate() {
        let label = format!("[{lt}]");
        let span = if i == state.type_cursor {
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
        "  [↑/↓ or j/k] target  [←/→ or h/l] type  [type] filter  [Enter] confirm  [Esc] cancel",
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
