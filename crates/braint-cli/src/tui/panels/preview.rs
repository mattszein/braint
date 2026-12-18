//! Context preview cards — separate Info Header card and scrollable Content/Body card.

use crate::tui::app::{App, PaneFocus, SelectedItem};
use crate::tui::layout::pane_block;
use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};
use braint_proto::{DocumentRef, EntityId, Entry, EntryLink};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Wrap},
};

pub fn render(app: &App, f: &mut Frame, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    let focused = app.pane_focus == PaneFocus::Preview;
    match app.selected_item() {
        Some(SelectedItem::Entry(entry)) => render_entry_cards(app, entry, focused, f, area),
        Some(SelectedItem::Document(doc)) => render_document_cards(app, doc, focused, f, area),
        None => {
            let block = pane_block(" Preview ".to_string(), focused, &app.theme);
            let inner = block.inner(area);
            f.render_widget(block, area);
            f.render_widget(
                Paragraph::new("  Select an entry or document to inspect.")
                    .style(Style::default().fg(Color::DarkGray)),
                inner,
            );
        }
    }
}

fn render_entry_cards(app: &App, entry: &Entry, focused: bool, f: &mut Frame, area: Rect) {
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
    let scope_str = entry.scope().unwrap_or("—");
    let cats = entry.categories();
    let cat_str = if cats.is_empty() {
        String::new()
    } else {
        format!(" · cat:{}", cats.join(","))
    };

    let mut info_lines: Vec<Line> = vec![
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
                format!(" · scope:{scope_str} · proj:{proj_str}{cat_str}"),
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
        info_lines.push(Line::from(tag_spans));
    }

    let info_height = (info_lines.len() as u16 + 2)
        .min(area.height.saturating_sub(4).max(3))
        .max(3);
    let cards = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(info_height), Constraint::Min(0)])
        .split(area);

    let info_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(app.theme.border_dim))
        .title(format!(" Entry Info · {} ", entry.id.short()))
        .title_style(Style::default().fg(Color::Gray));
    f.render_widget(
        Paragraph::new(info_lines)
            .wrap(Wrap { trim: false })
            .block(info_block),
        cards[0],
    );

    let mut content_lines: Vec<Line> = Vec::new();
    if entry.body.is_empty() {
        content_lines.push(Line::from(Span::styled(
            " (no body — press Enter then [E] to add body)",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for b_line in entry.body.lines() {
            content_lines.push(Line::from(format!(" {b_line}")));
        }
    }

    if app.preview.loading {
        content_lines.push(Line::from(""));
        content_lines.push(Line::from(Span::styled(
            " Loading links...",
            Style::default().fg(Color::DarkGray),
        )));
    } else if !app.preview.links.is_empty() {
        content_lines.push(Line::from(""));
        content_lines.push(Line::from(Span::styled(
            format!(" Links ({})", app.preview.links.len()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        let self_eid = EntityId::from(entry.id);
        let w = cards[1].width.saturating_sub(4) as usize;
        for link in &app.preview.links {
            let (label, target_label) = describe_link(app, self_eid, link);
            content_lines.push(Line::from(vec![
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
        content_lines.push(Line::from(""));
        content_lines.push(Line::from(Span::styled(
            " Linked Document Snippets",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        for (doc, snippet) in &app.preview.linked_doc_snippets {
            content_lines.push(Line::from(Span::styled(
                format!("  [{}] {}", doc.provider, doc.title),
                Style::default().fg(Color::Yellow),
            )));
            if !snippet.is_empty() {
                for l in snippet.lines().take(3) {
                    content_lines.push(Line::from(Span::styled(
                        format!("    {l}"),
                        Style::default().fg(Color::DarkGray),
                    )));
                }
            }
        }
    }

    let scroll_suffix = if app.preview.scroll > 0 {
        format!(" (line {})", app.preview.scroll + 1)
    } else {
        String::new()
    };
    let content_block = pane_block(
        format!(" Body & Links{scroll_suffix} "),
        focused,
        &app.theme,
    );
    let scroll = app.preview.scroll.min(u16::MAX as usize) as u16;
    f.render_widget(
        Paragraph::new(content_lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0))
            .block(content_block),
        cards[1],
    );
}

fn render_document_cards(app: &App, doc: &DocumentRef, focused: bool, f: &mut Frame, area: Rect) {
    let mut info_lines = vec![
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
                format!(
                    "  {} · updated {}",
                    doc.mime_type,
                    theme::time_ago(doc.updated_hlc.physical_ms())
                ),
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
        let self_eid = EntityId::from(doc.id);
        let w = area.width.saturating_sub(6) as usize;
        info_lines.push(Line::from(Span::styled(
            format!(" Linked ({}):", app.preview.links.len()),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        for link in app.preview.links.iter().take(2) {
            let (label, target_label) = describe_link(app, self_eid, link);
            info_lines.push(Line::from(vec![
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

    let max_top = (area.height / 2).max(4);
    let info_height = (info_lines.len() as u16 + 2)
        .min(max_top)
        .min(area.height.saturating_sub(4).max(3));

    let cards = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(info_height), Constraint::Min(0)])
        .split(area);

    let info_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(app.theme.border_dim))
        .title(format!(" Document Info · {} ", doc.id.short()))
        .title_style(Style::default().fg(Color::Gray));
    f.render_widget(
        Paragraph::new(info_lines)
            .wrap(Wrap { trim: false })
            .block(info_block),
        cards[0],
    );

    let mut content_lines: Vec<Line> = Vec::new();
    if app.preview.loading {
        content_lines.push(Line::from(Span::styled(
            " Loading document content...",
            Style::default().fg(Color::DarkGray),
        )));
    } else if let Some(err) = &app.preview.error {
        content_lines.push(Line::from(Span::styled(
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
            content_lines.push(Line::from(Span::styled(format!(" {content_line}"), style)));
        }
    } else if !doc.summary.is_empty() {
        for sum_line in doc.summary.lines() {
            content_lines.push(Line::from(format!(" {sum_line}")));
        }
    } else {
        content_lines.push(Line::from(Span::styled(
            " (empty document)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let scroll_suffix = if app.preview.scroll > 0 {
        format!(" (line {})", app.preview.scroll + 1)
    } else {
        String::new()
    };
    let doc_label = truncate_str(&doc.title, cards[1].width.saturating_sub(20) as usize);
    let content_block = pane_block(
        format!(" Content · {doc_label}{scroll_suffix} "),
        focused,
        &app.theme,
    );
    let scroll = app.preview.scroll.min(u16::MAX as usize) as u16;
    f.render_widget(
        Paragraph::new(content_lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0))
            .block(content_block),
        cards[1],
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
