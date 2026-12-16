use crate::tui::App;
use crate::tui::effects::{EffectId, overlay_open_effect};
use crate::tui::utils::{centered_rect, entry_status, truncate_str};
use braint_proto::EntryKind;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let entry = match &app.detail_entry {
        Some(e) => e,
        None => return,
    };
    let entry = entry.clone();
    let entry = &entry;

    let popup = centered_rect(70, 22, area);
    f.render_widget(Clear, popup);

    if app.pending_effects.contains(&EffectId::OverlayOpen) {
        app.pending_effects.retain(|k| *k != EffectId::OverlayOpen);
        app.effects.add_unique_effect(
            EffectId::OverlayOpen,
            overlay_open_effect().with_area(popup),
        );
    }

    let status_str = entry_status(entry);
    let kind_str = match entry.kind {
        EntryKind::Idea => "idea",
        EntryKind::Task => "task",
        EntryKind::Note => "note",
    };
    let proj_str = entry.project.as_ref().map(|p| p.0.as_str()).unwrap_or("—");

    let tag_chips: Vec<Span> = {
        let mut spans: Vec<Span> = vec![Span::styled(
            "  Tags:    ",
            Style::default().fg(Color::DarkGray),
        )];
        let secondary = app.theme.secondary;
        let mut any = false;
        if let Some(p) = &entry.project {
            spans.push(Span::styled(
                format!(" project:{} ", p.0),
                Style::default().bg(secondary).fg(Color::Black),
            ));
            spans.push(Span::raw(" "));
            any = true;
        }
        for t in &entry.tags.principal {
            spans.push(Span::styled(
                format!(" {}:{} ", t.prefix(), t.value()),
                Style::default().bg(secondary).fg(Color::Black),
            ));
            spans.push(Span::raw(" "));
            any = true;
        }
        for ft in &entry.tags.free {
            spans.push(Span::styled(
                format!(" #{ft} "),
                Style::default().bg(Color::DarkGray).fg(Color::White),
            ));
            spans.push(Span::raw(" "));
            any = true;
        }
        if !any {
            spans.push(Span::styled("—", Style::default().fg(Color::DarkGray)));
        }
        spans
    };

    let body_display = if let Some(buf) = &app.edit_buffer {
        format!("  [editing] {buf}_")
    } else {
        format!("  {}", entry.body)
    };

    let _ = truncate_str; // suppress unused import warning if body_width not needed here

    let mut lines = vec![
        Line::from(""),
        Line::from(format!("  ID:      {}", entry.id)),
        Line::from(format!("  Kind:    {kind_str}  [K] cycle")),
        Line::from(format!("  Project: {proj_str}")),
        Line::from(format!("  Status:  {status_str}")),
        Line::from(tag_chips),
        Line::from(""),
        Line::from(body_display),
        Line::from(""),
    ];

    if app.delete_confirm {
        lines.push(Line::from(vec![Span::styled(
            "  Delete this entry? [y] confirm  [n] cancel",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )]));
    } else if app.edit_buffer.is_some() {
        lines.push(Line::from("  Enter: save  Esc: cancel edit"));
    } else if let Some(input) = &app.tag_input {
        lines.push(Line::from(format!("  [+] {input}_")));
        lines.push(Line::from("  Enter: apply  Esc: cancel"));
    } else if app.tag_remove_active {
        lines.push(Line::from(vec![Span::styled(
            "  Remove tags: [j/k] nav  [Space] toggle  [Enter] confirm  [Esc] cancel",
            Style::default().fg(Color::Yellow),
        )]));
        for (i, tag_str) in app.tag_remove_items.iter().enumerate() {
            let check = if app.tag_remove_toggled.contains(&i) {
                "[x]"
            } else {
                "[ ]"
            };
            let style = if i == app.tag_remove_cursor {
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            lines.push(Line::from(vec![Span::styled(
                format!("  {check} {tag_str}"),
                style,
            )]));
        }
    } else {
        let is_todo = entry.kind == EntryKind::Task;
        if is_todo {
            lines.push(Line::from(
                "  [d] done  [c] cancel  [b] block  [e] edit  [L] link  [+] add tag  [-] remove tag",
            ));
            lines.push(Line::from("  [D] delete  [K] cycle kind  [Esc] close"));
        } else {
            lines.push(Line::from(
                "  [e] edit body  [+] add tag  [-] remove tag  [K] cycle kind",
            ));
            lines.push(Line::from("  [D] delete  [Esc] close"));
        }
    }

    let detail = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.accent))
                .title(" Entry Detail "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(detail, popup);
}
