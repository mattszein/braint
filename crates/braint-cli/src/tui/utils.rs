//! Small pure helpers for TUI filtering, date parsing, document previewing, and layout geometry.

use base64::Engine as _;
use braint_proto::{DocumentContentResponse, Entry, TaskStatus};
use chrono::{Duration, NaiveDate};
use ratatui::layout::{Constraint, Direction, Layout, Rect};

const MAX_PREVIEW_BYTES: usize = 64 * 1024;
const MAX_PREVIEW_LINES: usize = 1000;

pub fn entry_status(entry: &Entry) -> &str {
    entry.status.unwrap_or(TaskStatus::Open).as_str()
}

/// Match an entry against an already-lowercased substring tag filter.
pub fn entry_matches_tag_filter_lower(entry: &Entry, filter_lower: &str) -> bool {
    if filter_lower.is_empty() {
        return true;
    }
    entry
        .tags
        .iter()
        .any(|t| t.to_ascii_lowercase().contains(filter_lower))
}

/// Parse a `when:` tag value relative to `today`.
///
/// Accepts `"today"`, `"tomorrow"`, `"YYYY-MM-DD"`, and legacy `"YYYYMMDD"`.
pub fn parse_when_date(when_val: &str, today: NaiveDate) -> Option<NaiveDate> {
    let trimmed = when_val.trim();
    if trimmed.eq_ignore_ascii_case("today") {
        return Some(today);
    }
    if trimmed.eq_ignore_ascii_case("tomorrow") {
        return today.checked_add_signed(Duration::days(1));
    }
    if let Ok(d) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Some(d);
    }
    if trimmed.len() == 8
        && trimmed.chars().all(|c| c.is_ascii_digit())
        && let Ok(d) = NaiveDate::parse_from_str(trimmed, "%Y%m%d")
    {
        return Some(d);
    }
    None
}

/// Return `true` when `entry` has a `when:` tag resolving to `today`.
pub fn matches_today(entry: &Entry, today: NaiveDate) -> bool {
    entry
        .tag_value("when")
        .and_then(|v| parse_when_date(v, today))
        == Some(today)
}

/// Return `true` when `entry` is pinned globally via `pin:always` (or legacy `scope:always`).
pub fn is_pinned_always(entry: &Entry) -> bool {
    entry.is_pinned_always()
}

/// Extract the project folder prefix from a document URI (e.g. `"braint/spec.md"` -> `Some("braint")`).
pub fn doc_project_prefix(uri: &str) -> Option<&str> {
    let (prefix, rest) = uri.split_once('/')?;
    if prefix.is_empty() || rest.is_empty() {
        None
    } else {
        Some(prefix)
    }
}

/// Decode document content into preview lines and a binary flag `(lines, is_binary)`.
pub fn decode_doc_preview(resp: &DocumentContentResponse) -> (Vec<String>, bool) {
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&resp.content_base64) else {
        return (vec!["[unable to decode base64 payload]".to_string()], true);
    };

    if bytes.is_empty() {
        return (vec!["(empty document)".to_string()], false);
    }

    let slice = &bytes[..bytes.len().min(MAX_PREVIEW_BYTES)];
    let truncated_bytes = bytes.len() > MAX_PREVIEW_BYTES;

    match std::str::from_utf8(slice) {
        Ok(text) => {
            let mut lines: Vec<String> = text
                .lines()
                .take(MAX_PREVIEW_LINES)
                .map(ToString::to_string)
                .collect();
            if truncated_bytes || text.lines().count() > MAX_PREVIEW_LINES {
                lines.push(format!(
                    "... (truncated preview; total {} bytes)",
                    bytes.len()
                ));
            }
            (lines, false)
        }
        Err(_) => (
            vec![
                format!("Binary document ({} bytes)", bytes.len()),
                format!("MIME type: {}", resp.doc.mime_type),
                format!("Provider:  {}", resp.doc.provider),
                format!("URI:       {}", resp.doc.uri),
                "Use `braint doc get <id> --out <path>` to save locally.".to_string(),
            ],
            true,
        ),
    }
}

pub fn truncate_str(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        let truncated: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{truncated}…")
    }
}

pub fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let clamped_h = height.min(r.height);
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(r.height.saturating_sub(clamped_h) / 2),
            Constraint::Length(clamped_h),
            Constraint::Min(0),
        ])
        .split(r);
    let px = percent_x.min(100);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - px) / 2),
            Constraint::Percentage(px),
            Constraint::Percentage((100 - px) / 2),
        ])
        .split(popup_layout[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{DocumentRef, DocumentRefId, Hlc};

    #[test]
    fn parses_various_when_formats() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        assert_eq!(parse_when_date("today", today), Some(today));
        assert_eq!(
            parse_when_date("tomorrow", today),
            NaiveDate::from_ymd_opt(2026, 12, 18)
        );
        assert_eq!(parse_when_date("2026-12-17", today), Some(today));
        assert_eq!(parse_when_date("20261217", today), Some(today));
        assert_eq!(parse_when_date("someday", today), None);
    }

    #[test]
    fn extracts_doc_project_prefix() {
        assert_eq!(doc_project_prefix("braint/spec.md"), Some("braint"));
        assert_eq!(doc_project_prefix("spec.md"), None);
        assert_eq!(doc_project_prefix("/spec.md"), None);
    }

    #[test]
    fn decodes_text_and_binary_previews() {
        let doc = DocumentRef {
            id: DocumentRefId::generate(),
            provider: "local_fs".into(),
            uri: "braint/spec.md".into(),
            title: "spec.md".into(),
            mime_type: "text/markdown".into(),
            content_hash: None,
            summary: String::new(),
            updated_hlc: Hlc::default(),
            deleted_at: None,
        };
        let text_resp = DocumentContentResponse {
            doc: doc.clone(),
            content_base64: base64::engine::general_purpose::STANDARD.encode("# Spec\n\nHello"),
        };
        let (lines, is_bin) = decode_doc_preview(&text_resp);
        assert!(!is_bin);
        assert_eq!(lines, vec!["# Spec", "", "Hello"]);

        let bin_resp = DocumentContentResponse {
            doc,
            content_base64: base64::engine::general_purpose::STANDARD.encode([0xff, 0x00, 0xfe]),
        };
        let (bin_lines, is_bin2) = decode_doc_preview(&bin_resp);
        assert!(is_bin2);
        assert!(bin_lines[0].contains("Binary document"));
    }
}
