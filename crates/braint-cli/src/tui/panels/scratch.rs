use braint_proto::{Entry, EntryChange, EntryKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState},
};

use crate::tui::theme;
use crate::tui::utils::{entry_matches_tag_filter, truncate_str};

use super::{Panel, PanelCtx};

pub struct ScratchPanel {
    pub entries: Vec<Entry>,
    pub list_state: ListState,
}

impl Default for ScratchPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ScratchPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            list_state: ListState::default(),
        }
    }

    pub fn push(&mut self, entry: Entry) {
        self.entries.insert(0, entry);
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => self.push(entry),
            EntryChange::Updated => {
                if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
                    self.entries[pos] = entry;
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
            }
        }
    }

    pub fn next_filtered(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let i = self
            .list_state
            .selected()
            .map(|i| (i + 1) % count)
            .unwrap_or(0);
        self.list_state.select(Some(i));
    }

    pub fn prev_filtered(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let i = self
            .list_state
            .selected()
            .map(|i| if i == 0 { count - 1 } else { i - 1 })
            .unwrap_or(0);
        self.list_state.select(Some(i));
    }
}

impl Panel for ScratchPanel {
    fn render(&mut self, f: &mut Frame, area: Rect, ctx: &PanelCtx) {
        let query = ctx.search_query.to_lowercase();
        let global_f = ctx.global_filter.to_lowercase();

        let visible: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| match ctx.inspector_tab {
                1 => matches!(e.kind, EntryKind::Idea),
                2 => matches!(e.kind, EntryKind::Note),
                3 => matches!(e.kind, EntryKind::Task),
                _ => true,
            })
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, ctx.tag_filter))
            .filter(|e| global_f.is_empty() || e.body.to_lowercase().contains(&global_f))
            .collect();

        let list_width = area.width as usize;
        let theme_accent = ctx.theme.accent;
        let theme_secondary = ctx.theme.secondary;
        let theme_status_open = ctx.theme.status_open;
        let theme_status_done = ctx.theme.status_done;
        let theme_status_blocked = ctx.theme.status_blocked;
        let theme_status_cancelled = ctx.theme.status_cancelled;

        let items: Vec<ListItem> = visible
            .iter()
            .map(|e| {
                let status_str = crate::tui::utils::entry_status(e);
                let glyph = theme::status_glyph(status_str);
                let glyph_color = match status_str {
                    "done" => theme_status_done,
                    "blocked" => theme_status_blocked,
                    "cancelled" => theme_status_cancelled,
                    _ => theme_status_open,
                };
                let badge = theme::kind_badge(e.kind);
                let badge_color = match e.kind {
                    EntryKind::Idea => theme_accent,
                    EntryKind::Task => theme_secondary,
                    EntryKind::Note => Color::Yellow,
                };

                let fixed = 26usize;
                let body_width = list_width.saturating_sub(fixed);
                let body_preview = truncate_str(&e.body, body_width);

                let proj = e
                    .project
                    .as_ref()
                    .map(|p| format!(" {}", truncate_str(&p.0, 9)))
                    .unwrap_or_default();
                let ago = theme::time_ago(e.created_at.physical_ms);

                let first_tag: Option<Span> = e
                    .tags
                    .principal
                    .first()
                    .map(|t| {
                        Span::styled(
                            format!(" {}:{} ", t.prefix(), t.value()),
                            Style::default().bg(theme_secondary).fg(Color::Black),
                        )
                    })
                    .or_else(|| {
                        e.tags.free.first().map(|f| {
                            Span::styled(
                                format!(" #{f} "),
                                Style::default().bg(Color::DarkGray).fg(Color::White),
                            )
                        })
                    });

                let mut spans = vec![
                    Span::raw(" "),
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::styled(badge, Style::default().fg(badge_color)),
                    Span::raw(" "),
                    Span::raw(body_preview),
                ];
                if let Some(chip) = first_tag {
                    spans.push(Span::raw(" "));
                    spans.push(chip);
                }
                spans.push(Span::styled(proj, Style::default().fg(theme_secondary)));
                spans.push(Span::styled(
                    format!(" {ago}"),
                    Style::default().fg(Color::DarkGray),
                ));
                ListItem::new(Line::from(spans))
            })
            .collect();

        let list = List::new(items)
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");

        f.render_stateful_widget(list, area, &mut self.list_state);
    }
}
