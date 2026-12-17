//! Context preview panel — shows full Entry details + Links OR Document content preview.

use crate::tui::app::{App, SelectedItem};
use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};
use braint_proto::{EntityId, Entry, EntryLink};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

pub fn render(app: &App, f: &mut Frame, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    match app.selected_item() {
        Some(SelectedItem::Entry(entry)) => render_entry_preview(app, entry, f, area),
        Some(SelectedItem::Document(doc)) => render_document_preview(app, doc, f, area),
        None => {
            f.render_widget(
                Paragraph::new("  Select an entry or document to inspect.")
                    .style(Style::default().fg(Color::DarkGray)),
                area,
            );
        }
    }
}

fn render_entry_preview(app: &App, entry: &Entry, f: &mut Frame, area: Rect) {
    let status_str = entry_status(entry);
    let glyph = theme::status_glyph(status_str);
    let glyph_color = app.theme.status_color(status_str);
    let badge = theme::kind_badge(entry.kind);
    let badge_color = app.theme.kind_color(entry.kind);
    let projs = entry.projects();
    let proj_str = if projs.is_empty() {
        "scratch".to_string()
    } else {
        projs.join(", ")
    };

    let mut lines: Vec<Line> = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(glyph, Style::default().fg(glyph_color)),
            Span::raw(" "),
            Span::styled(
                badge,
                Style::default()
                    .fg(badge_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {} · {}", entry.id.short(), proj_str),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(Span::styled(
            format!(" {}", entry.title),
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];

    if !entry.tags.is_empty() {
        let mut tag_spans = vec![Span::raw(" ")];
        for t in &entry.tags {
            let style = if t.contains(':') {
                Style::default().bg(app.theme.secondary).fg(Color::Black)
            } else {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            };
            tag_spans.push(Span::styled(format!(" {t} "), style));
            tag_spans.push(Span::raw(" "));
        }
        lines.push(Line::from(tag_spans));
    }

    if !entry.body.is_empty() {
        lines.push(Line::from(""));
        for b_line in entry.body.lines() {
            lines.push(Line::from(format!(" {b_line}")));
        }
    }

    if app.preview.loading {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            " Loading links...",
            Style::default().fg(Color::DarkGray),
        )));
    } else if !app.preview.links.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" Links ({})", app.preview.links.len()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        let self_eid = EntityId::from(entry.id);
        let w = area.width.saturating_sub(4) as usize;
        for link in &app.preview.links {
            let (label, target_label) = describe_link(app, self_eid, link);
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {label} "),
                    Style::default().fg(app.theme.secondary),
                ),
                Span::raw(truncate_str(
                    &target_label,
                    w.saturating_sub(label.len() + 3),
                )),
            ]));
        }
    }

    if !app.preview.linked_doc_snippets.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            " Linked Document Snippets",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        for (doc, snippet) in &app.preview.linked_doc_snippets {
            lines.push(Line::from(Span::styled(
                format!("  [{}] {}", doc.provider, doc.title),
                Style::default().fg(Color::Yellow),
            )));
            if !snippet.is_empty() {
                for l in snippet.lines().take(3) {
                    lines.push(Line::from(Span::styled(
                        format!("    {l}"),
                        Style::default().fg(Color::DarkGray),
                    )));
                }
            }
        }
    }

    let scroll = app.preview.scroll.min(u16::MAX as usize) as u16;
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        area,
    );
}

fn render_document_preview(app: &App, doc: &braint_proto::DocumentRef, f: &mut Frame, area: Rect) {
    let mut lines = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(
                format!(" {} ", doc.provider),
                Style::default()
                    .bg(app.theme.secondary)
                    .fg(Color::Black)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {} · {}", doc.id.short(), doc.mime_type),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(Span::styled(
            format!(" {}", doc.title),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!(" URI: {}", doc.uri),
            Style::default().fg(Color::DarkGray),
        )),
    ];

    if !app.preview.links.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" Linked Entries ({})", app.preview.links.len()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        let self_eid = EntityId::from(doc.id);
        let w = area.width.saturating_sub(4) as usize;
        for link in &app.preview.links {
            let (label, target_label) = describe_link(app, self_eid, link);
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {label} "),
                    Style::default().fg(app.theme.secondary),
                ),
                Span::raw(truncate_str(
                    &target_label,
                    w.saturating_sub(label.len() + 3),
                )),
            ]));
        }
    }

    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    if app.preview.loading {
        lines.push(Line::from(Span::styled(
            " Loading document content...",
            Style::default().fg(Color::DarkGray),
        )));
    } else if let Some(err) = &app.preview.error {
        lines.push(Line::from(Span::styled(
            format!(" Preview error: {err}"),
            Style::default().fg(Color::Red),
        )));
    } else if !app.preview.doc_content_lines.is_empty() {
        for content_line in &app.preview.doc_content_lines {
            let style = if content_line.starts_with('#') {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else if app.preview.doc_is_binary {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            };
            lines.push(Line::from(Span::styled(format!(" {content_line}"), style)));
        }
    } else if !doc.summary.is_empty() {
        for sum_line in doc.summary.lines() {
            lines.push(Line::from(format!(" {sum_line}")));
        }
    } else {
        lines.push(Line::from(Span::styled(
            " (no content preview loaded)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let scroll = app.preview.scroll.min(u16::MAX as usize) as u16;
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        area,
    );
}

fn describe_link(app: &App, self_id: EntityId, link: &EntryLink) -> (String, String) {
    let is_outgoing = link.from == self_id;
    let dir = braint_proto::LinkDirection::from_link(link.link_type, is_outgoing);
    let other_id = if is_outgoing { link.to } else { link.from };

    if let Some(entry) = app.entries.iter().find(|e| e.id.0 == other_id.0) {
        return (
            dir.as_str().to_string(),
            format!(
                "[{}] {} ({})",
                entry.kind.as_str(),
                entry.title,
                entry.id.short()
            ),
        );
    }
    if let Some(doc) = app.documents.iter().find(|d| d.id.0 == other_id.0) {
        return (
            dir.as_str().to_string(),
            format!("[doc:{}] {} ({})", doc.provider, doc.title, doc.id.short()),
        );
    }
    (dir.as_str().to_string(), other_id.short())
}
