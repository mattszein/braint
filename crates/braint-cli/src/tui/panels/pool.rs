//! Unassigned task pool — renders cached `pool_indices` from `App`.

use crate::tui::app::App;
use crate::tui::panels::render_panel_empty;
use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    if app.cache.pool_indices.is_empty() {
        render_panel_empty(f, area, "No unscheduled open tasks.");
        return;
    }

    let list_width = area.width as usize;
    let items: Vec<ListItem> = app
        .cache
        .pool_indices
        .iter()
        .filter_map(|&idx| app.entries.get(idx))
        .map(|e| {
            let status_str = entry_status(e);
            let glyph = theme::status_glyph(status_str);
            let glyph_color = app.theme.status_color(status_str);
            let body_width = list_width.saturating_sub(5);
            let body = truncate_str(e.title.as_str(), body_width);
            ListItem::new(Line::from(vec![
                Span::styled(glyph, Style::default().fg(glyph_color)),
                Span::raw(" "),
                Span::raw(body),
            ]))
        })
        .collect();

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");

    f.render_stateful_widget(list, area, &mut app.pool_state);
}
