//! Read-only task view derived from Entry.

use braint_proto::{Entry, EntryId, EntryKind, PrincipalTag, ProjectId};

/// Read-only view of a Task entry with status and scheduling fields resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskView {
    pub id: EntryId,
    pub body: String,
    pub project: Option<ProjectId>,
    /// Resolved status; defaults to "open" if not tagged.
    pub status: String,
    pub priority: Option<String>,
    /// True if tagged `when:today`.
    pub when_today: bool,
}

impl TaskView {
    /// Returns `None` if `entry` is not a `Task`.
    pub fn from_entry(entry: &Entry) -> Option<Self> {
        if entry.kind != EntryKind::Task {
            return None;
        }
        let status = entry
            .tags
            .principal
            .iter()
            .find_map(|t| {
                if let PrincipalTag::Status(s) = t {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "open".to_string());

        let priority = entry.tags.principal.iter().find_map(|t| {
            if let PrincipalTag::Priority(p) = t {
                Some(p.clone())
            } else {
                None
            }
        });

        let when_today = entry
            .tags
            .principal
            .iter()
            .any(|t| matches!(t, PrincipalTag::When(w) if w == "today"));

        Some(Self {
            id: entry.id,
            body: entry.body.clone(),
            project: entry.project.clone(),
            status,
            priority,
            when_today,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{DeviceId, EntryId, HybridLogicalClock, TagSet};

    fn make_todo(status: Option<&str>, when: Option<&str>, priority: Option<&str>) -> Entry {
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        let mut principal = Vec::new();
        if let Some(s) = status {
            principal.push(PrincipalTag::Status(s.to_string()));
        }
        if let Some(w) = when {
            principal.push(PrincipalTag::When(w.to_string()));
        }
        if let Some(p) = priority {
            principal.push(PrincipalTag::Priority(p.to_string()));
        }
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Task,
            body: "test task".to_string(),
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

    fn make_idea() -> Entry {
        let device = DeviceId::generate();
        let hlc = HybridLogicalClock {
            physical_ms: 1,
            logical: 0,
            device_id: device,
        };
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            body: "not a todo".to_string(),
            created_at: hlc,
            created_on_device: device,
            last_modified_at: hlc,
            last_modified_on_device: device,
            project: None,
            tags: Default::default(),
        }
    }

    #[test]
    fn non_todo_returns_none() {
        assert!(TaskView::from_entry(&make_idea()).is_none());
    }

    #[test]
    fn defaults_status_open() {
        let view = TaskView::from_entry(&make_todo(None, None, None)).unwrap();
        assert_eq!(view.status, "open");
    }

    #[test]
    fn reads_status_done() {
        let view = TaskView::from_entry(&make_todo(Some("done"), None, None)).unwrap();
        assert_eq!(view.status, "done");
    }

    #[test]
    fn when_today_detected() {
        let view = TaskView::from_entry(&make_todo(None, Some("today"), None)).unwrap();
        assert!(view.when_today);
    }

    #[test]
    fn when_other_not_today() {
        let view = TaskView::from_entry(&make_todo(None, Some("tomorrow"), None)).unwrap();
        assert!(!view.when_today);
    }

    #[test]
    fn priority_extracted() {
        let view = TaskView::from_entry(&make_todo(None, None, Some("high"))).unwrap();
        assert_eq!(view.priority, Some("high".to_string()));
    }

    #[test]
    fn cancelled_status_read() {
        let view = TaskView::from_entry(&make_todo(Some("cancelled"), None, None)).unwrap();
        assert_eq!(view.status, "cancelled");
    }
}
