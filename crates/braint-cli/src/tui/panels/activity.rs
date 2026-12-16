use braint_proto::{ActivityNotification, EntryChange, EntryKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{List, ListItem},
};

use super::{Panel, PanelCtx};

pub struct ActivityPanel {
    pub lines: Vec<(String, ratatui::style::Color)>,
    pub scroll: usize,
}

impl Default for ActivityPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityPanel {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            scroll: 0,
        }
    }

    pub fn push_notification(&mut self, n: &ActivityNotification, prepend: bool) {
        let kind_str = match n.kind {
            EntryKind::Idea => "idea",
            EntryKind::Task => "task",
            EntryKind::Note => "note",
        };
        let (action, color) = match n.change {
            EntryChange::Created => ("+", ratatui::style::Color::Green),
            EntryChange::Updated => ("~", ratatui::style::Color::Yellow),
            EntryChange::Deleted => ("-", ratatui::style::Color::Red),
        };
        let id_short = n.entry_id.to_string();
        let id_short = &id_short[..8];
        let line = format!("{action} [{kind_str}] {}  {id_short}", n.body_preview);
        if prepend {
            self.lines.insert(0, (line, color));
        } else {
            self.lines.push((line, color));
        }
        self.lines.truncate(200);
        if prepend && self.scroll > 0 {
            self.scroll = self.scroll.saturating_add(1).min(self.lines.len() - 1);
        }
    }

    pub fn scroll_down(&mut self) {
        if self.scroll + 1 < self.lines.len() {
            self.scroll += 1;
        }
    }

    pub fn scroll_up(&mut self) {
        self.scroll = self.scroll.saturating_sub(1);
    }
}

impl Panel for ActivityPanel {
    fn render(&mut self, f: &mut Frame, area: Rect, _ctx: &PanelCtx) {
        let visible_h = area.height as usize;
        let items: Vec<ListItem> = self
            .lines
            .iter()
            .skip(self.scroll)
            .take(visible_h)
            .map(|(line, color)| {
                ListItem::new(Line::from(Span::styled(
                    line.as_str(),
                    Style::default().fg(*color),
                )))
            })
            .collect();

        f.render_widget(List::new(items), area);
    }
}
