//! Quick Capture modal (`n` / `c`) — structured entry capture (kind, title, scope, project, categories, when, tags, body).

use crate::tui::app::App;
use crate::tui::app::overlay::{CaptureField, CaptureState};
use crate::tui::effects::EffectId;
use crate::tui::overlays::trigger_open_effect;
use crate::tui::utils::centered_rect;
use braint_proto::EntryKind;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

pub fn render(app: &mut App, state: &CaptureState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(76, 20, area);
    f.render_widget(Clear, popup);
    trigger_open_effect(app, EffectId::OverlayOpen, popup);

    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let kind_pills = [EntryKind::Task, EntryKind::Note]
        .into_iter()
        .map(|k| {
            let active = k == state.kind;
            let style = if active {
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.kind_color(k))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            Span::styled(format!(" [{}] ", k.as_str()), style)
        })
        .collect::<Vec<_>>();

    let field_row = |field: CaptureField, label: &str, value: &str, placeholder: &str| -> Line {
        let is_active = state.active_field == field;
        let label_style = if is_active {
            Style::default().fg(accent).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        let cursor = if is_active { "_" } else { "" };
        let val_span = if value.is_empty() && !is_active {
            Span::styled(
                placeholder.to_string(),
                Style::default().fg(Color::DarkGray),
            )
        } else {
            Span::styled(
                format!("{value}{cursor}"),
                Style::default().fg(Color::White),
            )
        };
        Line::from(vec![
            Span::styled(format!("  {label:<12}"), label_style),
            val_span,
        ])
    };

    let kind_label_style = if state.active_field == CaptureField::Kind {
        Style::default().fg(accent).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let mut kind_line = vec![Span::styled("  Kind:       ", kind_label_style)];
    kind_line.extend(kind_pills);
    if state.active_field == CaptureField::Kind {
        kind_line.push(Span::styled(
            "  (←/→)",
            Style::default().fg(Color::DarkGray),
        ));
    }

    let lines = vec![
        Line::from(""),
        field_row(
            CaptureField::Title,
            "Title:",
            &state.title,
            "(required short title)",
        ),
        Line::from(kind_line),
        field_row(
            CaptureField::Scope,
            "Scope:",
            &state.scope,
            "(optional arena e.g. work, personal, hobbies)",
        ),
        field_row(
            CaptureField::Project,
            "Project:",
            &state.project,
            "(blank -> Scratch)",
        ),
        field_row(
            CaptureField::Categories,
            "Categories:",
            &state.categories,
            "(comma/space e.g. sound, apps, health)",
        ),
        field_row(
            CaptureField::When,
            "When:",
            &state.when,
            "(today, tomorrow, YYYY-MM-DD)",
        ),
        field_row(
            CaptureField::Tags,
            "Tags:",
            &state.tags,
            "(e.g. #idea #urgent pin:always priority:high)",
        ),
        field_row(
            CaptureField::Body,
            "Body:",
            &state.body,
            "(optional details)",
        ),
        Line::from(""),
        Line::from(Span::styled(
            "  ────────────────────────────────────────────────────────────────────",
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(vec![
            Span::styled("  Tab/↓", Style::default().fg(secondary)),
            Span::raw(" next  "),
            Span::styled("Shift+Tab/↑", Style::default().fg(secondary)),
            Span::raw(" prev  "),
            Span::styled("Alt+1/2", Style::default().fg(secondary)),
            Span::raw(" task/note  "),
            Span::styled("Enter", Style::default().fg(accent)),
            Span::raw(" save  "),
            Span::styled("Esc", Style::default().fg(Color::DarkGray)),
            Span::raw(" cancel"),
        ]),
    ];

    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Quick Capture "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(widget, popup);
}
