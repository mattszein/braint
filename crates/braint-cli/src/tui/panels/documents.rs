//! Documents panel — indexed DocumentRefs from `local_fs` / `s3` providers.

use crate::tui::app::App;
use crate::tui::panels::render_panel_empty;
use crate::tui::theme;
use crate::tui::utils::truncate_str;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(area);

    let link_key = app.keymap.link.label();
    let del_key = app.keymap.delete.label();
    let hint = format!(
        "  [j/k] select doc   [{link_key}] link to entry   [{del_key}] remove ref   Preview →"
    );
    f.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        chunks[0],
    );

    let list_area = chunks[1];
    if app.cache.doc_indices.is_empty() {
        render_panel_empty(
            f,
            list_area,
            "No indexed documents in this view (use `braint doc save` or save .md files).",
        );
        return;
    }

    let list_width = list_area.width as usize;
    let secondary = app.theme.secondary;

    let items: Vec<ListItem> = app
        .cache
        .doc_indices
        .iter()
        .filter_map(|&idx| app.documents.get(idx))
        .map(|doc| {
            let ago = theme::time_ago(doc.updated_hlc.physical_ms());
            let prov_pill = format!(" {} ", doc.provider);
            let uri_max = list_width.saturating_sub(prov_pill.len() + ago.len() + 18);
            let title_str = if doc.title.is_empty() {
                doc.uri.as_str()
            } else {
                doc.title.as_str()
            };

            ListItem::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(prov_pill, Style::default().bg(secondary).fg(Color::Black)),
                Span::raw(" "),
                Span::raw(truncate_str(title_str, uri_max / 2 + 8)),
                Span::styled(
                    format!("  {}", truncate_str(&doc.uri, uri_max / 2 + 6)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(format!(" {ago}"), Style::default().fg(Color::DarkGray)),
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

    f.render_stateful_widget(list, list_area, &mut app.docs_state);
}
