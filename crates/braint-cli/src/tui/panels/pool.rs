//! Unassigned task pool — tasks that are open or in-progress and have no `when:YYYYMMDD` date tag.

use braint_proto::{Entry, EntryChange, EntryKind, PrincipalTag};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState},
};

use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};

use super::{Panel, PanelCtx};

pub struct PoolPanel {
    pub entries: Vec<Entry>,
    pub list_state: ListState,
}

impl Default for PoolPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl PoolPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            list_state: ListState::default(),
        }
    }

    pub fn load(&mut self, all: &[Entry]) {
        self.entries = all
            .iter()
            .filter(|e| e.kind == EntryKind::Task)
            .filter(|e| {
                let status = entry_status(e);
                status == "open" || status == "in_progress"
            })
            .filter(|e| {
                !e.tags.principal.iter().any(|t| {
                    if let PrincipalTag::When(w) = t {
                        w.len() == 8 && w.chars().all(|c| c.is_ascii_digit())
                    } else {
                        false
                    }
                })
            })
            .cloned()
            .collect();
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => {
                if Self::is_pool_candidate(&entry) {
                    self.entries.insert(0, entry);
                }
            }
            EntryChange::Updated => {
                let pos = self.entries.iter().position(|e| e.id == entry.id);
                if Self::is_pool_candidate(&entry) {
                    if let Some(i) = pos {
                        self.entries[i] = entry;
                    } else {
                        self.entries.insert(0, entry);
                    }
                } else if pos.is_some() {
                    self.entries.retain(|e| e.id != entry.id);
                    if self.entries.is_empty() {
                        self.list_state.select(None);
                    }
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
                if self.entries.is_empty() {
                    self.list_state.select(None);
                }
            }
        }
    }

    fn is_pool_candidate(entry: &Entry) -> bool {
        if entry.kind != EntryKind::Task {
            return false;
        }
        let status = entry_status(entry);
        if status != "open" && status != "in_progress" {
            return false;
        }
        !entry.tags.principal.iter().any(|t| {
            if let PrincipalTag::When(w) = t {
                w.len() == 8 && w.chars().all(|c| c.is_ascii_digit())
            } else {
                false
            }
        })
    }

    pub fn nav_next(&mut self) {
        let len = self.entries.len();
        if len == 0 {
            return;
        }
        let i = self
            .list_state
            .selected()
            .map(|i| (i + 1) % len)
            .unwrap_or(0);
        self.list_state.select(Some(i));
    }

    pub fn nav_prev(&mut self) {
        let len = self.entries.len();
        if len == 0 {
            return;
        }
        let i = self
            .list_state
            .selected()
            .map(|i| if i == 0 { len - 1 } else { i - 1 })
            .unwrap_or(0);
        self.list_state.select(Some(i));
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.list_state.selected().and_then(|i| self.entries.get(i))
    }
}

impl Panel for PoolPanel {
    fn render(&mut self, f: &mut Frame, area: Rect, ctx: &PanelCtx) {
        let list_width = area.width as usize;
        let theme_status_open = ctx.theme.status_open;
        let theme_status_done = ctx.theme.status_done;
        let theme_status_blocked = ctx.theme.status_blocked;
        let theme_status_cancelled = ctx.theme.status_cancelled;
        let theme_status_in_progress = ctx.theme.status_in_progress;

        let items: Vec<ListItem> = self
            .entries
            .iter()
            .map(|e| {
                let status_str = entry_status(e);
                let glyph = theme::status_glyph(status_str);
                let glyph_color = match status_str {
                    "done" => theme_status_done,
                    "blocked" => theme_status_blocked,
                    "cancelled" => theme_status_cancelled,
                    "in_progress" => theme_status_in_progress,
                    _ => theme_status_open,
                };
                let body_width = list_width.saturating_sub(5);
                let body = truncate_str(e.body.as_str(), body_width);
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

        f.render_stateful_widget(list, area, &mut self.list_state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{DeviceId, EntryId, HybridLogicalClock, TagSet};

    fn make_task(status: &str, when: Option<&str>) -> Entry {
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        let mut principal = vec![PrincipalTag::Status(status.to_string())];
        if let Some(w) = when {
            principal.push(PrincipalTag::When(w.to_string()));
        }
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Task,
            body: "task".to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: TagSet {
                principal,
                free: vec![],
            },
        }
    }

    #[test]
    fn load_filters_unassigned_open() {
        let mut panel = PoolPanel::new();
        let open_no_when = make_task("open", None);
        let done = make_task("done", None);
        let assigned = make_task("open", Some("20260522"));
        let old_style = make_task("open", Some("monday"));
        panel.load(&[open_no_when.clone(), done, assigned, old_style]);

        assert_eq!(panel.entries.len(), 2);
        assert_eq!(panel.entries[0].id, open_no_when.id);
    }

    #[test]
    fn on_change_adds_new_pool_candidate() {
        let mut panel = PoolPanel::new();
        let e = make_task("open", None);
        panel.on_change(EntryChange::Created, e.clone());
        assert_eq!(panel.entries.len(), 1);
        assert_eq!(panel.entries[0].id, e.id);
    }

    #[test]
    fn on_change_removes_when_assigned() {
        let mut panel = PoolPanel::new();
        let mut e = make_task("open", None);
        panel.on_change(EntryChange::Created, e.clone());
        assert_eq!(panel.entries.len(), 1);

        e.tags
            .principal
            .push(PrincipalTag::When("20260522".to_string()));
        panel.on_change(EntryChange::Updated, e);
        assert!(panel.entries.is_empty());
    }
}
