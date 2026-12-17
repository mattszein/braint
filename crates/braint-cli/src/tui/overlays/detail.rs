//! Entry Detail modal powered by `DetailState` inside `Overlay::Detail`.

use crate::tui::app::App;
use crate::tui::app::overlay::{DetailState, DetailSubMode};
use crate::tui::effects::EffectId;
use crate::tui::overlays::trigger_open_effect;
use crate::tui::utils::{centered_rect, entry_status};
use braint_proto::{EntityId, EntryKind, LinkDirection};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

pub fn render(app: &mut App, state: &DetailState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(74, 24, area);
    f.render_widget(Clear, popup);
    trigger_open_effect(app, EffectId::OverlayOpen, popup);

    let entry = &state.entry;
    let status_str = entry_status(entry);
    let kind_str = entry.kind.as_str();
    let projs = entry.projects();
    let proj_str = if projs.is_empty() {
        "scratch".to_string()
    } else {
        projs.join(", ")
    };
    let scope_str = entry.scope().unwrap_or("—");
    let cats = entry.categories();
    let cat_str = if cats.is_empty() {
        "—".to_string()
    } else {
        cats.join(", ")
    };

    let mut tag_spans = vec![Span::styled(
        "  Tags:    ",
        Style::default().fg(Color::DarkGray),
    )];
    if entry.tags.is_empty() {
        tag_spans.push(Span::styled("—", Style::default().fg(Color::DarkGray)));
    } else {
        for t in &entry.tags {
            let style = if t.contains(':') {
                Style::default().bg(app.theme.secondary).fg(Color::Black)
            } else {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            };
            tag_spans.push(Span::styled(format!(" {t} "), style));
            tag_spans.push(Span::raw(" "));
        }
    }

    let title_line = match &state.sub_mode {
        DetailSubMode::EditTitle(buf) => format!("  Title:   [editing] {buf}_"),
        _ => format!("  Title:   {}", entry.title),
    };
    let body_line = match &state.sub_mode {
        DetailSubMode::EditBody(buf) => format!("  Body:    [editing] {buf}_"),
        _ if entry.body.is_empty() => "  Body:    (empty)".to_string(),
        _ => format!("  Body:    {}", entry.body),
    };

    let mut lines = vec![
        Line::from(""),
        Line::from(format!("  ID:       {}", entry.id)),
        Line::from(format!("  Kind:     {kind_str}   [K] toggle task/note")),
        Line::from(format!("  Scope:    {scope_str}")),
        Line::from(format!("  Project:  {proj_str}")),
        Line::from(format!("  Category: {cat_str}")),
        Line::from(format!("  Status:   {status_str}")),
        Line::from(tag_spans),
        Line::from(""),
        Line::from(title_line),
        Line::from(body_line),
        Line::from(""),
    ];

    if !state.links.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("  Links ({}):", state.links.len()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        let self_eid = EntityId::from(entry.id);
        for l in state.links.iter().take(4) {
            let out = l.from == self_eid;
            let dir = LinkDirection::from_link(l.link_type, out);
            let other = if out { l.to } else { l.from };
            lines.push(Line::from(format!(
                "    {} -> {}",
                dir.as_str(),
                other.short()
            )));
        }
        lines.push(Line::from(""));
    }

    match &state.sub_mode {
        DetailSubMode::DeleteConfirm => {
            lines.push(Line::from(Span::styled(
                "  Delete this entry? [y] confirm   [n / Esc] cancel",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )));
        }
        DetailSubMode::EditTitle(_) | DetailSubMode::EditBody(_) => {
            lines.push(Line::from(Span::styled(
                "  [Enter] save   [Esc] cancel edit",
                Style::default().fg(Color::Yellow),
            )));
        }
        DetailSubMode::TagAdd(input) => {
            lines.push(Line::from(format!("  [+] {input}_")));
            lines.push(Line::from("  [Enter] apply   [Esc] cancel"));
        }
        DetailSubMode::TagRemove {
            items,
            cursor,
            toggled,
        } => {
            lines.push(Line::from(Span::styled(
                "  Remove tags: [j/k] nav  [Space] toggle  [Enter] confirm  [Esc] cancel",
                Style::default().fg(Color::Yellow),
            )));
            for (i, tag_str) in items.iter().enumerate() {
                let check = if toggled.contains(&i) { "[x]" } else { "[ ]" };
                let style = if i == *cursor {
                    Style::default()
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                lines.push(Line::from(Span::styled(
                    format!("  {check} {tag_str}"),
                    style,
                )));
            }
        }
        DetailSubMode::View => {
            if entry.kind == EntryKind::Task {
                lines.push(Line::from(
                    "  [d] done  [x] cancel  [b] block  [o] doing  [e] title  [E] body",
                ));
                lines.push(Line::from(
                    "  [L] link  [+] add tag  [-] remove tag  [K] kind  [D] delete  [Esc] close",
                ));
            } else {
                lines.push(Line::from(
                    "  [e] edit title  [E] edit body  [L] link  [+] add tag  [-] remove tag",
                ));
                lines.push(Line::from("  [K] cycle kind  [D] delete  [Esc] close"));
            }
        }
    }

    let detail = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.accent))
                .title(" Entry Detail "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(detail, popup);
}
