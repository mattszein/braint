//! Week panel — 7-column view (Mon–Sun) for task scheduling with ISO & legacy date matching.

use crate::tui::app::{App, PaneFocus};
use crate::tui::panels::list_highlight_style;
use crate::tui::theme;
use crate::tui::utils::{entry_status, parse_when_date, truncate_str};
use braint_proto::Entry;
use chrono::{Datelike, Local, NaiveDate, Weekday};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, List, ListItem, ListState},
};

/// Compute Mon–Sun `YYYY-MM-DD` strings for a given week offset (0 = this week).
pub fn current_week_dates(offset: isize) -> [String; 7] {
    let today = Local::now().naive_local().date();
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
        date.format("%Y-%m-%d").to_string()
    })
}

/// Returns the column index (0=Mon … 6=Sun) whose date matches `when_value` (ISO or `YYYYMMDD`).
pub fn date_col_index(when_value: &str, dates: &[String; 7]) -> Option<usize> {
    let today = Local::now().naive_local().date();
    let target = parse_when_date(when_value, today)?;
    let target_iso = target.format("%Y-%m-%d").to_string();
    dates.iter().position(|d| d == &target_iso)
}

/// Display label for a date: "Mon 22".
pub fn date_label(date_str: &str) -> String {
    let parsed = NaiveDate::parse_from_str(date_str, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(date_str, "%Y%m%d"));
    if let Ok(date) = parsed {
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

/// Title label for a week: `"22–28 May 2026"`.
pub fn week_title(dates: &[String; 7]) -> String {
    let parse = |s: &str| {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").or_else(|_| NaiveDate::parse_from_str(s, "%Y%m%d"))
    };
    let (Ok(first), Ok(last)) = (parse(&dates[0]), parse(&dates[6])) else {
        return "Week".to_string();
    };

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

pub fn position_of(entry: &Entry) -> i64 {
    entry
        .tag_value("position")
        .and_then(|n| n.parse::<i64>().ok())
        .unwrap_or(i64::MAX)
}

pub fn render(app: &App, f: &mut Frame, area: Rect) {
    let dates = current_week_dates(app.week_offset);
    let col_width = area.width / 7;
    for (idx, date) in dates.iter().enumerate() {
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
        let is_selected = idx == app.week_selected_col;
        let grid_focused = app.pane_focus == PaneFocus::WeekGrid;
        let border_color = if is_selected && grid_focused {
            app.theme.border_focus
        } else if is_selected {
            app.theme.accent
        } else {
            app.theme.border_dim
        };
        let border_type = if is_selected && grid_focused {
            BorderType::Thick
        } else {
            BorderType::Rounded
        };
        let title = format!(" {} ", date_label(date));
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(Style::default().fg(border_color))
            .title(title);
        let inner = block.inner(col_area);
        f.render_widget(block, col_area);

        let body_width = inner.width.saturating_sub(3) as usize;
        let items: Vec<ListItem> = app.cache.week_columns[idx]
            .iter()
            .filter_map(|&i| app.entries.get(i))
            .map(|e| {
                let s = entry_status(e);
                let glyph = theme::status_glyph(s);
                let glyph_color = app.theme.status_color(s);
                ListItem::new(Line::from(vec![
                    Span::styled(glyph, Style::default().fg(glyph_color)),
                    Span::raw(" "),
                    Span::raw(truncate_str(&e.title, body_width)),
                ]))
            })
            .collect();

        let mut col_state = ListState::default();
        if is_selected {
            col_state.select(app.week_selected_row);
        }
        let (hl_style, hl_sym) = list_highlight_style(grid_focused && is_selected, &app.theme);
        let list = List::new(items)
            .highlight_style(hl_style)
            .highlight_symbol(hl_sym);
        f.render_stateful_widget(list, inner, &mut col_state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{EntryId, EntryKind, Hlc};

    fn make_task(when: Option<&str>, position: Option<i64>) -> Entry {
        let hlc = Hlc::pack(1, 0);
        let mut tags = Vec::new();
        if let Some(w) = when {
            tags.push(format!("when:{w}"));
        }
        if let Some(p) = position {
            tags.push(format!("position:{p}"));
        }
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Task,
            title: "task".to_string(),
            body: String::new(),
            status: None,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags,
        }
    }

    #[test]
    fn current_week_dates_has_7_iso_entries() {
        let dates = current_week_dates(0);
        assert_eq!(dates.len(), 7);
        for d in &dates {
            assert_eq!(d.len(), 10);
        }
        let mon = NaiveDate::parse_from_str(&dates[0], "%Y-%m-%d").unwrap();
        let sun = NaiveDate::parse_from_str(&dates[6], "%Y-%m-%d").unwrap();
        assert_eq!((sun - mon).num_days(), 6);
    }

    #[test]
    fn date_col_index_matches_iso_and_legacy() {
        let dates = current_week_dates(0);
        assert_eq!(date_col_index(&dates[0], &dates), Some(0));
        let compact = dates[2].replace('-', "");
        assert_eq!(date_col_index(&compact, &dates), Some(2));
    }

    #[test]
    fn position_of_sorts_missing_last() {
        let a = make_task(None, Some(1));
        let b = make_task(None, None);
        assert!(position_of(&a) < position_of(&b));
    }
}
