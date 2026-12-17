pub mod activity;
pub mod documents;
pub mod ideas;
pub mod notes;
pub mod pool;
pub mod preview;
pub mod sidebar;
pub mod tasks;
pub mod week;

use crate::tui::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Span,
    widgets::Paragraph,
};

/// Render multi-select checkbox and `scope:always` pin badges without allocating per-frame Strings.
pub fn render_entry_badges<'a>(
    selected: bool,
    pinned: bool,
    has_selection: bool,
    accent: Color,
) -> Vec<Span<'a>> {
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
    spans
}

/// Consistent list cursor styling with no solid gray background block.
pub fn list_highlight_style(focused: bool, theme: &Theme) -> (Style, &'static str) {
    if focused {
        (
            Style::default()
                .fg(theme.border_focus)
                .add_modifier(Modifier::BOLD),
            "▶ ",
        )
    } else {
        (
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
            "▸ ",
        )
    }
}

pub fn render_panel_empty(f: &mut Frame, area: Rect, msg: &str) {
    f.render_widget(
        Paragraph::new(format!("  {msg}")).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}
