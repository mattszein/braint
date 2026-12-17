pub mod activity;
pub mod documents;
pub mod notes;
pub mod pool;
pub mod preview;
pub mod scratch;
pub mod sidebar;
pub mod tasks;
pub mod week;

use crate::tui::app::App;
use ratatui::{Frame, layout::Rect};

/// Render a view panel directly against the authoritative [`App`] and its cached indices.
pub fn render_entry_badges<'a>(
    entry: &'a braint_proto::Entry,
    pinned: bool,
    selected: bool,
    has_selection: bool,
    accent: ratatui::style::Color,
    secondary: ratatui::style::Color,
) -> Vec<ratatui::text::Span<'a>> {
    use crate::tui::theme;
    use crate::tui::utils::entry_status;
    use ratatui::style::{Color, Modifier, Style};
    use ratatui::text::Span;

    let mut spans = Vec::new();
    if has_selection {
        let box_str = if selected { "[✓] " } else { "[ ] " };
        let style = if selected {
            Style::default().fg(accent).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        spans.push(Span::styled(box_str, style));
    }
    if pinned {
        spans.push(Span::styled(
            "★ ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let st = entry_status(entry);
    let _ = (st, theme::status_glyph(st), secondary);
    spans
}

pub fn render_panel_empty(f: &mut Frame, area: Rect, msg: &str) {
    use ratatui::{style::Color, style::Style, widgets::Paragraph};
    f.render_widget(
        Paragraph::new(format!("  {msg}")).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

pub fn _assert_app_ref(_: &App) {}
