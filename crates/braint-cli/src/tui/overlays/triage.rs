//! Interactive Scratch Triage wizard (`T`) — assign scope, project, categories, kind, or drop.

use crate::tui::app::App;
use crate::tui::app::overlay::{TriageState, TriageSubMode};
use crate::tui::effects::EffectId;
use crate::tui::overlays::trigger_open_effect;
use crate::tui::theme;
use crate::tui::utils::{centered_rect, truncate_str};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

pub fn render(app: &mut App, state: &TriageState, f: &mut Frame, area: Rect) {
    let popup = centered_rect(76, 23, area);
    f.render_widget(Clear, popup);
    trigger_open_effect(app, EffectId::OverlayOpen, popup);

    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let Some(entry_id) = state.current_id() else {
        let done = Paragraph::new(vec![
            Line::from(""),
            Line::from("  Scratch triage complete! All queued entries handled."),
            Line::from(""),
            Line::from(Span::styled(
                "  Press [Esc] or [Enter] to return.",
                Style::default().fg(Color::DarkGray),
            )),
        ])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Scratch Triage "),
        )
        .style(Style::default().bg(Color::Black));
        f.render_widget(done, popup);
        return;
    };

    let Some(entry) = app.entries.iter().find(|e| e.id == entry_id) else {
        return;
    };

    let total = state.queue.len();
    let pos = state.index + 1;
    let title_bar = format!(" Scratch Triage ({pos}/{total}) ");

    let scope_str = entry.scope().unwrap_or("—");
    let proj_str = entry.first_project().unwrap_or("scratch");
    let cats = entry.categories();
    let cat_str = if cats.is_empty() {
        "—".to_string()
    } else {
        cats.join(", ")
    };

    let mut lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::raw("  Kind: "),
            Span::styled(
                theme::kind_badge(entry.kind),
                Style::default()
                    .fg(app.theme.kind_color(entry.kind))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    " · scope:{scope_str} · proj:{proj_str} · cat:{cat_str} · {}",
                    theme::time_ago(entry.created_hlc.physical_ms())
                ),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Title: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                truncate_str(&entry.title, popup.width.saturating_sub(12) as usize),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
    ];

    if !entry.body.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(
                "  Body:  {}",
                truncate_str(&entry.body, popup.width.saturating_sub(12) as usize)
            ),
            Style::default().fg(Color::Gray),
        )));
    }

    let mut tag_spans = vec![Span::styled(
        "  Tags:  ",
        Style::default().fg(Color::DarkGray),
    )];
    if entry.tags.is_empty() {
        tag_spans.push(Span::styled("(none)", Style::default().fg(Color::DarkGray)));
    } else {
        for t in &entry.tags {
            let st = if t.contains(':') {
                Style::default().bg(secondary).fg(Color::Black)
            } else {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            };
            tag_spans.push(Span::styled(format!(" {t} "), st));
            tag_spans.push(Span::raw(" "));
        }
    }
    lines.push(Line::from(tag_spans));
    lines.push(Line::from(""));

    match &state.mode {
        TriageSubMode::Overview => {
            lines.push(Line::from(Span::styled(
                "  Actions:",
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(
                "    [s] set scope        [p] assign project    [c] add categories",
            ));
            lines.push(Line::from(
                "    [1] kind:task        [2] kind:note         [t] schedule when:today",
            ));
            lines.push(Line::from(
                "    [a] toggle pin:always [+] free tags        [n / → / Enter] next   [D] drop",
            ));
            lines.push(Line::from(Span::styled(
                "    [Esc] finish triage",
                Style::default().fg(Color::DarkGray),
            )));
        }
        TriageSubMode::PickScope { input, cursor } => {
            let existing = app.existing_scope_names();
            let q = input.trim().to_ascii_lowercase();
            let filtered: Vec<&String> = existing
                .iter()
                .filter(|s| q.is_empty() || s.to_ascii_lowercase().contains(&q))
                .collect();

            lines.push(Line::from(vec![
                Span::styled("  Assign scope: ", Style::default().fg(accent)),
                Span::raw(format!("{input}_")),
            ]));
            if filtered.is_empty() {
                lines.push(Line::from(Span::styled(
                    "    (type scope name e.g. work/personal/hobbies and press Enter)",
                    Style::default().fg(Color::DarkGray),
                )));
            } else {
                for (idx, name) in filtered.iter().take(6).enumerate() {
                    let style = if idx == *cursor {
                        Style::default().add_modifier(Modifier::BOLD).fg(accent)
                    } else {
                        Style::default()
                    };
                    let marker = if idx == *cursor { "▶" } else { " " };
                    lines.push(Line::from(Span::styled(
                        format!("    {marker} {name}"),
                        style,
                    )));
                }
            }
            lines.push(Line::from(Span::styled(
                "    [↑/↓] select  [Enter] set scope  [Esc] back",
                Style::default().fg(Color::DarkGray),
            )));
        }
        TriageSubMode::PickProject { input, cursor } => {
            let existing = app.existing_project_names();
            let q = input.trim().to_ascii_lowercase();
            let filtered: Vec<&String> = existing
                .iter()
                .filter(|p| q.is_empty() || p.to_ascii_lowercase().contains(&q))
                .collect();

            lines.push(Line::from(vec![
                Span::styled("  Assign project: ", Style::default().fg(accent)),
                Span::raw(format!("{input}_")),
            ]));
            if filtered.is_empty() {
                lines.push(Line::from(Span::styled(
                    "    (no existing match — press Enter to assign typed project)",
                    Style::default().fg(Color::DarkGray),
                )));
            } else {
                for (idx, name) in filtered.iter().take(6).enumerate() {
                    let style = if idx == *cursor {
                        Style::default().add_modifier(Modifier::BOLD).fg(accent)
                    } else {
                        Style::default()
                    };
                    let marker = if idx == *cursor { "▶" } else { " " };
                    lines.push(Line::from(Span::styled(
                        format!("    {marker} {name}"),
                        style,
                    )));
                }
            }
            lines.push(Line::from(Span::styled(
                "    [↑/↓] select  [Enter] assign & advance  [Esc] back",
                Style::default().fg(Color::DarkGray),
            )));
        }
        TriageSubMode::AddCategories(buf) => {
            lines.push(Line::from(vec![
                Span::styled("  Add categories: ", Style::default().fg(accent)),
                Span::raw(format!("{buf}_")),
            ]));
            lines.push(Line::from(Span::styled(
                "    (space/comma separated e.g. sound, apps -> category:sound category:apps)",
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(Span::styled(
                "    [Enter] apply categories  [Esc] back",
                Style::default().fg(Color::DarkGray),
            )));
        }
        TriageSubMode::AddTags(buf) => {
            lines.push(Line::from(vec![
                Span::styled("  Add tags: ", Style::default().fg(accent)),
                Span::raw(format!("{buf}_")),
            ]));
            lines.push(Line::from(Span::styled(
                "    [Enter] apply tags  [Esc] back",
                Style::default().fg(Color::DarkGray),
            )));
        }
        TriageSubMode::ConfirmDrop => {
            lines.push(Line::from(Span::styled(
                "  Soft-delete this scratch entry? [y] confirm drop   [n/Esc] cancel",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )));
        }
    }

    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(title_bar),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(widget, popup);
}
