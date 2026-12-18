use crate::tui::app::App;
use crate::tui::app::overlay::{ReviewLens, ReviewState};
use crate::tui::utils::{centered_rect, truncate_str};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render(app: &mut App, state: &ReviewState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(70, 22, area);
    f.render_widget(Clear, popup);

    let lenses = [
        ReviewLens::Day,
        ReviewLens::Week,
        ReviewLens::Month,
        ReviewLens::Quarter,
        ReviewLens::Year,
    ];
    let accent = app.theme.accent;
    let mut lens_spans = vec![Span::styled(
        "  Lens: ",
        Style::default().fg(Color::DarkGray),
    )];
    for lens in lenses {
        let style = if lens == state.lens {
            Style::default()
                .fg(Color::Black)
                .bg(accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(accent)
        };
        lens_spans.push(Span::styled(format!("[{}]", lens.label()), style));
        lens_spans.push(Span::raw(" "));
    }

    let mut lines: Vec<Line> = vec![Line::from(""), Line::from(lens_spans), Line::from("")];

    if state.entries.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No done tasks in this window.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let w = popup.width.saturating_sub(6) as usize;
        for e in state
            .entries
            .iter()
            .take((popup.height as usize).saturating_sub(6))
        {
            lines.push(Line::from(vec![
                Span::styled("  ✓ ", Style::default().fg(app.theme.status_done)),
                Span::raw(truncate_str(&e.title, w)),
            ]));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  [D/W/M/Q/Y] change lens  [Esc] close",
        Style::default().fg(Color::DarkGray),
    )));

    let review = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Review Done Tasks "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(review, popup);
}
