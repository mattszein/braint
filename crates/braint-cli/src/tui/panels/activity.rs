use braint_proto::ActivityRecord;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{List, ListItem},
};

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

    pub fn replace_records(&mut self, records: &[ActivityRecord]) {
        self.lines.clear();
        self.scroll = 0;
        for rec in records {
            self.push_record(rec, false);
        }
    }

    pub fn push_record(&mut self, rec: &ActivityRecord, prepend: bool) {
        let (action, color) = match rec.change_type.as_str() {
            ct if ct.contains("created") || ct.contains("added") || ct.contains("upserted") => {
                ("+", ratatui::style::Color::Green)
            }
            ct if ct.contains("deleted") || ct.contains("removed") => {
                ("-", ratatui::style::Color::Red)
            }
            _ => ("~", ratatui::style::Color::Yellow),
        };
        let id_short: String = rec.entity_id.to_string().chars().take(8).collect();
        let preview: String = rec.summary.chars().take(60).collect();
        let line = format!("{action} [{}] {preview}  {id_short}", rec.change_type);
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

    pub fn render(&self, f: &mut Frame, area: Rect) {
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
