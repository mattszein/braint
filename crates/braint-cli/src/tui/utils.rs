use braint_proto::{Entry, PrincipalTag};
use ratatui::layout::{Constraint, Direction, Layout, Rect};

pub fn entry_status(entry: &Entry) -> &str {
    entry
        .tags
        .principal
        .iter()
        .find_map(|t| {
            if let PrincipalTag::Status(s) = t {
                Some(s.as_str())
            } else {
                None
            }
        })
        .unwrap_or("open")
}

pub fn entry_matches_tag_filter(entry: &Entry, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let lower = filter.to_lowercase();
    entry.tags.principal.iter().any(|t| {
        format!("{}:{}", t.prefix(), t.value())
            .to_lowercase()
            .contains(&lower)
    }) || entry.tags.free.iter().any(|f| {
        format!("#{f}").to_lowercase().contains(&lower) || f.to_lowercase().contains(&lower)
    })
}

pub fn truncate_str(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_string()
    } else {
        let truncated: String = chars[..max.saturating_sub(1)].iter().collect();
        format!("{truncated}…")
    }
}

pub fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(r.height.saturating_sub(height) / 2),
            Constraint::Length(height),
            Constraint::Min(0),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
