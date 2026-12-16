//! Server-side subscription filter evaluation.

use braint_core::normalize_tag;
use braint_proto::{Entry, EntryFilter};

/// Returns `true` if `entry` matches all constraints in `filter`.
pub fn filter_matches(filter: &EntryFilter, entry: &Entry) -> bool {
    if let Some(kind) = filter.kind
        && entry.kind != kind
    {
        return false;
    }
    if let Some(ref proj) = filter.project {
        let proj_lower = proj.to_ascii_lowercase();
        if !entry.projects().iter().any(|p| *p == proj_lower) {
            return false;
        }
    }
    if let Some(status) = filter.status
        && entry.status != Some(status)
    {
        return false;
    }
    for tag in &filter.tags {
        let norm = normalize_tag(tag).unwrap_or_else(|| tag.to_ascii_lowercase());
        if !entry.has_tag(&norm) {
            return false;
        }
    }
    if filter.untriaged && !entry.projects().is_empty() {
        return false;
    }
    if let Some(since_ms) = filter.since_ms
        && entry.created_hlc.physical_ms() < since_ms
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{EntryFilter, EntryId, EntryKind, Hlc, TaskStatus};

    fn make_entry(
        kind: EntryKind,
        status: Option<TaskStatus>,
        tags: &[&str],
        physical_ms: u64,
    ) -> Entry {
        let hlc = Hlc::pack(physical_ms, 0);
        Entry {
            id: EntryId::generate(),
            kind,
            title: "title".to_string(),
            body: String::new(),
            status,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn empty_filter_matches_everything() {
        let e = make_entry(EntryKind::Idea, None, &[], 1000);
        assert!(filter_matches(&EntryFilter::default(), &e));
    }

    #[test]
    fn kind_and_project_and_tag_filters_match() {
        let with_proj = make_entry(
            EntryKind::Task,
            Some(TaskStatus::Open),
            &["project:braint", "#rust", "#async", "priority:high"],
            2000,
        );
        let f = EntryFilter {
            kind: Some(EntryKind::Task),
            project: Some("braint".to_string()),
            status: Some(TaskStatus::Open),
            tags: vec!["rust".to_string(), "priority:high".to_string()],
            untriaged: false,
            since_ms: Some(1000),
        };
        assert!(filter_matches(&f, &with_proj));

        let wrong_proj = make_entry(
            EntryKind::Task,
            Some(TaskStatus::Open),
            &["project:other", "#rust", "priority:high"],
            2000,
        );
        assert!(!filter_matches(&f, &wrong_proj));
    }

    #[test]
    fn since_ms_filter() {
        let old = make_entry(EntryKind::Idea, None, &[], 500);
        let new = make_entry(EntryKind::Idea, None, &[], 1500);
        let f = EntryFilter {
            since_ms: Some(1000),
            ..Default::default()
        };
        assert!(!filter_matches(&f, &old));
        assert!(filter_matches(&f, &new));
    }
}
