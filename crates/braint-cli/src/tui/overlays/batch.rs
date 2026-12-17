//! Batch operations (BatchTag, BatchDelete) & WeekAssign day-picker overlays.

use crate::tui::app::App;
use crate::tui::app::overlay::{AssignState, BatchTagState};
use crate::tui::panels::week::{current_week_dates, date_label};
use crate::tui::utils::{centered_rect, truncate_str};
use braint_proto::EntryId;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render_batch_tag(app: &mut App, state: &BatchTagState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(64, 9, area);
    f.render_widget(Clear, popup);

    let accent = app.theme.accent;
    let lines = vec![
        Line::from(""),
        Line::from(format!(
            "  Apply tag patch to {} selected entry(ies):",
            state.entry_ids.len()
        )),
        Line::from(Span::styled(
            "  Use +tag, -tag, project:<name>, when:today, or bare #tag tokens",
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Tags: ", Style::default().fg(accent)),
            Span::raw(format!("{}_", state.input)),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "  [Enter] apply   [Esc] cancel",
            Style::default().fg(Color::DarkGray),
        )),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Batch Tag "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(widget, popup);
}

pub fn render_batch_delete(app: &mut App, ids: &[EntryId], f: &mut Frame, area: Rect) {
    let popup = centered_rect(58, 9, area);
    f.render_widget(Clear, popup);

    let accent = app.theme.accent;
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  Soft-delete {} selected entry(ies)?", ids.len()),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("  This uses tombstone soft-delete (safe for multi-device sync)."),
        Line::from(""),
        Line::from(Span::styled(
            "  [y / Enter] confirm delete   [n / Esc] cancel",
            Style::default().fg(Color::DarkGray),
        )),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Confirm Delete "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(widget, popup);
}

pub fn render_week_assign(app: &mut App, state: &AssignState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(66, 9, area);
    f.render_widget(Clear, popup);

    let dates = current_week_dates(app.week_offset);
    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  Assign '{}':", truncate_str(&state.entry_title, 44)),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];

    let mut day_spans: Vec<Span> = vec![Span::raw("  ")];
    for (i, date) in dates.iter().enumerate() {
        let label = date_label(date);
        let style = if i == state.day_cursor {
            Style::default()
                .fg(Color::Black)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.accent)
        };
        day_spans.push(Span::styled(format!(" [{label}] "), style));
    }
    lines.push(Line::from(day_spans));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  [h/l or ←/→] pick day   [Enter] assign   [Esc] cancel",
        Style::default().fg(Color::DarkGray),
    )));

    let paragraph = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.accent))
                .title(" Assign Task to Day "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(paragraph, popup);
}

pub fn render_delete_doc_confirm(app: &mut App, title: &str, f: &mut Frame, area: Rect) {
    let popup = centered_rect(62, 9, area);
    f.render_widget(Clear, popup);

    let accent = app.theme.accent;
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  Remove document ref '{}'?", truncate_str(title, 40)),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("  Soft-deletes the DocumentRef index entry (sync tombstone)."),
        Line::from(""),
        Line::from(Span::styled(
            "  [y / Enter] confirm remove   [n / Esc] cancel",
            Style::default().fg(Color::DarkGray),
        )),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Confirm Document Delete "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(widget, popup);
}
