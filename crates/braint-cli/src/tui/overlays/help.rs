use crate::tui::app::App;
use crate::tui::effects::EffectId;
use crate::tui::overlays::trigger_open_effect;
use crate::tui::utils::centered_rect;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let popup = centered_rect(72, 26, area);
    f.render_widget(Clear, popup);
    trigger_open_effect(app, EffectId::HelpOpen, popup);

    let k = &app.keymap;
    let accent = app.theme.accent;
    let row = |key_label: String, desc: &str| {
        Line::from(vec![
            Span::styled(
                format!("  {key_label:<14}"),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::raw(desc.to_string()),
        ])
    };

    let help_text = vec![
        Line::from(Span::styled(
            " Navigation & Views (configurable via [tui.keybinds] in config.toml)",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        row(
            format!("{}-{}/Tabs", k.tab_tasks.label(), k.tab_docs.label()),
            "switch view: Tasks / Notes / Docs",
        ),
        row(
            format!("{}/{}", k.next_pane.label(), k.prev_pane.label()),
            "cycle focus pane (Organize ↔ [Activity] ↔ Main ↔ Preview)",
        ),
        row(
            k.cycle_scope.label(),
            "cycle life Scope filter (All / work / personal / hobbies)",
        ),
        row(
            k.activity.label(),
            "toggle Activity log below Organize sidebar",
        ),
        row(
            "j/k or ↑/↓".into(),
            "move selection / scroll preview or activity",
        ),
        row(
            "h / l".into(),
            "focus Sidebar/Main or move columns in Week Planner",
        ),
        row(k.week.label(), "toggle Week Planner view"),
        row(
            k.focus.label(),
            "toggle Focus Lens on selected/current project (pin:always stays visible)",
        ),
        Line::from(""),
        Line::from(Span::styled(
            " Capture, Triage & Filters",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        row(k.capture.label(), "open Quick Capture modal (or 'c')"),
        row(k.triage.label(), "start Interactive Scratch Triage wizard"),
        row(k.search.label(), "search text across entries & documents"),
        row(k.tag_filter.label(), "filter entries by tag substring"),
        row(
            k.command.label(),
            "command bar (:q, :theme <name>, :focus <proj>, verb ingest)",
        ),
        Line::from(""),
        Line::from(Span::styled(
            " Entry Actions & Multi-Select",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        row(
            k.select.label(),
            "toggle multi-select checkbox on current entry",
        ),
        row(
            format!(
                "{} / {} / {} / {}",
                k.done.label(),
                k.cancel.label(),
                k.block.label(),
                k.doing.label()
            ),
            "set done / cancelled / blocked / doing (batch if selected)",
        ),
        row(
            k.tag_add.label(),
            "add/remove tags (+tag / -tag) on current or batch",
        ),
        row(
            k.delete.label(),
            "delete current or selected entries (or selected doc ref)",
        ),
        row(
            k.link.label(),
            "link selected entry or document to another item",
        ),
        row(
            "Enter".into(),
            "open Detail modal / activate Sidebar project",
        ),
        row(k.review.label(), "review completed tasks (D/W/M/Q/Y)"),
        row(format!("{} / Ctrl+c", k.quit.label()), "quit braint TUI"),
    ];

    let help = Paragraph::new(help_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .title(" Help "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(help, popup);
}
