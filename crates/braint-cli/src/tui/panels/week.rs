//! Week panel — 7-column view (Mon–Sun) for task scheduling with actual calendar dates.

use braint_proto::{Entry, EntryChange, EntryKind, PrincipalTag};
use chrono::{Datelike, Local, NaiveDate, Weekday};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState},
};

use crate::tui::theme;
use crate::tui::utils::{entry_status, truncate_str};

use super::{Panel, PanelCtx};

/// Compute Mon–Sun YYYYMMDD strings for a given week offset (0 = this week).
pub fn current_week_dates(offset: isize) -> [String; 7] {
    let today = Local::now().naive_local().date();
    // Days since Monday (Mon=0 … Sun=6).
    let days_since_mon = match today.weekday() {
        Weekday::Mon => 0,
        Weekday::Tue => 1,
        Weekday::Wed => 2,
        Weekday::Thu => 3,
        Weekday::Fri => 4,
        Weekday::Sat => 5,
        Weekday::Sun => 6,
    };
    let monday =
        today - chrono::Duration::days(days_since_mon) + chrono::Duration::weeks(offset as i64);
    std::array::from_fn(|i| {
        let date = monday + chrono::Duration::days(i as i64);
        format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
    })
}

/// Returns the column index (0=Mon … 6=Sun) whose date matches `when_value`.
pub fn date_col_index(when_value: &str, dates: &[String; 7]) -> Option<usize> {
    dates.iter().position(|d| d == when_value)
}

/// Display label for a date: "Mon 22".
pub fn date_label(date_str: &str) -> String {
    if let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y%m%d") {
        let w = match date.weekday() {
            Weekday::Mon => "Mon",
            Weekday::Tue => "Tue",
            Weekday::Wed => "Wed",
            Weekday::Thu => "Thu",
            Weekday::Fri => "Fri",
            Weekday::Sat => "Sat",
            Weekday::Sun => "Sun",
        };
        format!("{} {:02}", w, date.day())
    } else {
        date_str.to_string()
    }
}

/// Month abbreviation.
fn month_abbr(m: u32) -> &'static str {
    match m {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

/// Title label for a week: "22–28 May 2026", "28 May–3 Jun 2026", "28 Dec 2026–3 Jan 2027".
pub fn week_title(dates: &[String; 7]) -> String {
    let first = NaiveDate::parse_from_str(&dates[0], "%Y%m%d").unwrap();
    let last = NaiveDate::parse_from_str(&dates[6], "%Y%m%d").unwrap();

    let fd = first.day();
    let ld = last.day();
    let fm = first.month();
    let lm = last.month();
    let fy = first.year();
    let ly = last.year();

    if fy != ly {
        format!(
            "{fd} {fmo} {fy}–{ld} {lmo} {ly}",
            fmo = month_abbr(fm),
            lmo = month_abbr(lm),
        )
    } else if fm != lm {
        format!(
            "{fd} {fmo}–{ld} {lmo} {ly}",
            fmo = month_abbr(fm),
            lmo = month_abbr(lm),
        )
    } else {
        format!("{fd}–{ld} {fmo} {ly}", fmo = month_abbr(fm))
    }
}

pub struct WeekPanel {
    /// Entries bucketed by day column (0=Mon … 6=Sun).
    pub columns: [Vec<Entry>; 7],
    /// Currently selected column.
    pub selected_col: usize,
    /// Selected row within `selected_col`.
    pub selected_row: Option<usize>,
    /// Week offset from the current week (0 = this week, -1 = prev, 1 = next).
    pub week_offset: isize,
}

impl Default for WeekPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl WeekPanel {
    pub fn new() -> Self {
        Self {
            columns: Default::default(),
            selected_col: 0,
            selected_row: None,
            week_offset: 0,
        }
    }

    pub fn dates(&self) -> [String; 7] {
        current_week_dates(self.week_offset)
    }

    pub fn load(&mut self, entries: Vec<Entry>) {
        for col in &mut self.columns {
            col.clear();
        }
        let dates = self.dates();
        for entry in entries {
            if entry.kind != EntryKind::Task {
                continue;
            }
            if let Some(idx) = self.when_col(&entry, &dates) {
                self.columns[idx].push(entry);
            }
        }
        for col in &mut self.columns {
            col.sort_by_key(position_of);
        }
        self.clamp_row();
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        for col in &mut self.columns {
            col.retain(|e| e.id != entry.id);
        }
        if matches!(change, EntryChange::Deleted) {
            return;
        }
        if entry.kind != EntryKind::Task {
            return;
        }
        let dates = self.dates();
        if let Some(idx) = self.when_col(&entry, &dates) {
            self.columns[idx].push(entry);
            self.columns[idx].sort_by_key(position_of);
        }
    }

    fn when_col(&self, entry: &Entry, dates: &[String; 7]) -> Option<usize> {
        entry.tags.principal.iter().find_map(|t| {
            if let PrincipalTag::When(w) = t {
                if w.len() == 8 && w.chars().all(|c| c.is_ascii_digit()) {
                    date_col_index(w, dates)
                } else {
                    None
                }
            } else {
                None
            }
        })
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        let row = self.selected_row?;
        self.columns[self.selected_col].get(row)
    }

    pub fn selected_date(&self) -> String {
        self.dates()[self.selected_col].clone()
    }

    pub fn nav_left(&mut self) {
        if self.selected_col > 0 {
            self.selected_col -= 1;
        }
        self.reset_to_first_or_clamp();
    }

    pub fn nav_right(&mut self) {
        if self.selected_col < 6 {
            self.selected_col += 1;
        }
        self.reset_to_first_or_clamp();
    }

    pub fn nav_down(&mut self) {
        let len = self.columns[self.selected_col].len();
        if len == 0 {
            return;
        }
        self.selected_row = Some(self.selected_row.map(|r| (r + 1) % len).unwrap_or(0));
    }

    pub fn nav_up(&mut self) {
        let len = self.columns[self.selected_col].len();
        if len == 0 {
            return;
        }
        self.selected_row = Some(
            self.selected_row
                .map(|r| if r == 0 { len - 1 } else { r - 1 })
                .unwrap_or(0),
        );
    }

    pub fn nav_prev_week(&mut self) {
        self.week_offset -= 1;
        self.selected_row = None;
        self.selected_col = 0;
    }

    pub fn nav_next_week(&mut self) {
        self.week_offset += 1;
        self.selected_row = None;
        self.selected_col = 0;
    }

    pub fn clamp_row(&mut self) {
        let len = self.columns[self.selected_col].len();
        match self.selected_row {
            Some(r) if r >= len => {
                self.selected_row = if len == 0 { None } else { Some(len - 1) };
            }
            None if len > 0 => {
                self.selected_row = Some(0);
            }
            _ => {}
        }
    }

    /// Reset selection to the first item of the current column, or clamp if already selected.
    fn reset_to_first_or_clamp(&mut self) {
        let len = self.columns[self.selected_col].len();
        self.selected_row = if len == 0 { None } else { Some(0) };
    }
}

impl Panel for WeekPanel {
    fn render(&mut self, f: &mut Frame, area: Rect, ctx: &PanelCtx) {
        let dates = self.dates();
        let col_width = area.width / 7;
        for (i, date) in dates.iter().enumerate() {
            let idx = i;
            let x = area.x + idx as u16 * col_width;
            let width = if idx == 6 {
                area.width.saturating_sub(6 * col_width)
            } else {
                col_width
            };
            let col_area = Rect {
                x,
                y: area.y,
                width,
                height: area.height,
            };
            let is_selected = idx == self.selected_col;
            let border_color = if is_selected {
                ctx.theme.accent
            } else {
                ctx.theme.border_dim
            };
            let title = format!(" {} ", date_label(date));
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(title);
            let inner = block.inner(col_area);
            f.render_widget(block, col_area);

            let body_width = inner.width.saturating_sub(3) as usize;
            let theme_status_open = ctx.theme.status_open;
            let theme_status_done = ctx.theme.status_done;
            let theme_status_blocked = ctx.theme.status_blocked;
            let theme_status_cancelled = ctx.theme.status_cancelled;
            let theme_status_in_progress = ctx.theme.status_in_progress;
            let items: Vec<ListItem> = self.columns[idx]
                .iter()
                .map(|e| {
                    let s = entry_status(e);
                    let glyph = theme::status_glyph(s);
                    let glyph_color = match s {
                        "done" => theme_status_done,
                        "blocked" => theme_status_blocked,
                        "cancelled" => theme_status_cancelled,
                        "in_progress" => theme_status_in_progress,
                        _ => theme_status_open,
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(glyph, Style::default().fg(glyph_color)),
                        Span::raw(" "),
                        Span::raw(truncate_str(&e.body, body_width)),
                    ]))
                })
                .collect();

            let mut col_state = ListState::default();
            if is_selected {
                col_state.select(self.selected_row);
            }
            let list = List::new(items)
                .highlight_style(
                    Style::default()
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD),
                )
                .highlight_symbol("▶ ");
            f.render_stateful_widget(list, inner, &mut col_state);
        }
    }
}

fn position_of(entry: &Entry) -> i64 {
    entry
        .tags
        .free
        .iter()
        .find_map(|f| {
            f.strip_prefix("position:")
                .and_then(|n| n.parse::<i64>().ok())
        })
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{DeviceId, EntryId, HybridLogicalClock, TagSet};

    fn make_task(when: Option<&str>, position: Option<i64>) -> Entry {
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        let mut principal = Vec::new();
        if let Some(w) = when {
            principal.push(PrincipalTag::When(w.to_string()));
        }
        let mut free = Vec::new();
        if let Some(p) = position {
            free.push(format!("position:{p}"));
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
            tags: TagSet { principal, free },
        }
    }

    #[test]
    fn current_week_dates_has_7_entries() {
        let dates = current_week_dates(0);
        assert_eq!(dates.len(), 7);
        for d in &dates {
            assert_eq!(d.len(), 8);
        }
        // Monday should be before Sunday.
        let mon = NaiveDate::parse_from_str(&dates[0], "%Y%m%d").unwrap();
        let sun = NaiveDate::parse_from_str(&dates[6], "%Y%m%d").unwrap();
        assert_eq!((sun - mon).num_days(), 6);
    }

    #[test]
    fn week_offset_shifts_dates() {
        let this_week = current_week_dates(0);
        let next_week = current_week_dates(1);
        let this_mon = NaiveDate::parse_from_str(&this_week[0], "%Y%m%d").unwrap();
        let next_mon = NaiveDate::parse_from_str(&next_week[0], "%Y%m%d").unwrap();
        assert_eq!((next_mon - this_mon).num_days(), 7);
    }

    #[test]
    fn load_buckets_by_date() {
        let mut panel = WeekPanel::new();
        let dates = panel.dates();
        let mut mon = make_task(Some(&dates[0]), None);
        mon.body = "mon task".to_string();
        let mut wed = make_task(Some(&dates[2]), None);
        wed.body = "wed task".to_string();
        let no_when = make_task(None, None);
        panel.load(vec![mon.clone(), wed.clone(), no_when]);

        assert_eq!(panel.columns[0].len(), 1);
        assert_eq!(panel.columns[2].len(), 1);
        assert_eq!(panel.columns[0][0].body, "mon task");
        for i in [1, 3, 4, 5, 6] {
            assert!(panel.columns[i].is_empty());
        }
    }

    #[test]
    fn position_sorting() {
        let mut panel = WeekPanel::new();
        let dates = panel.dates();
        let a = {
            let mut e = make_task(Some(&dates[0]), Some(2));
            e.body = "second".to_string();
            e
        };
        let b = {
            let mut e = make_task(Some(&dates[0]), Some(1));
            e.body = "first".to_string();
            e
        };
        panel.load(vec![a, b]);
        assert_eq!(panel.columns[0][0].body, "first");
        assert_eq!(panel.columns[0][1].body, "second");
    }

    #[test]
    fn on_change_delete_removes_entry() {
        let mut panel = WeekPanel::new();
        let dates = panel.dates();
        let t = make_task(Some(&dates[1]), None);
        panel.load(vec![t.clone()]);
        assert_eq!(panel.columns[1].len(), 1);
        panel.on_change(EntryChange::Deleted, t);
        assert!(panel.columns[1].is_empty());
    }
}
