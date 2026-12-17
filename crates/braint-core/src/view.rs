//! Read-only task view derived from [`Entry`].

use braint_proto::{Entry, EntryId, EntryKind, TaskStatus};

/// Read-only view of a Task entry with status and scheduling fields resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskView {
    pub id: EntryId,
    pub title: String,
    pub projects: Vec<String>,
    /// Resolved status; defaults to `TaskStatus::Open` if unset.
    pub status: TaskStatus,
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

        let status = entry.status.unwrap_or(TaskStatus::Open);
        let projects = entry.projects().into_iter().map(str::to_string).collect();
        let priority = entry.tag_value("priority").map(str::to_string);
        let when_today = entry.has_tag("when:today");

        Some(Self {
            id: entry.id,
            title: entry.title.clone(),
            projects,
            status,
            priority,
            when_today,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use braint_proto::{EntryId, Hlc};

    fn make_task(status: Option<TaskStatus>, tags: Vec<&str>) -> Entry {
        let hlc = Hlc::pack(1_000, 0);
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Task,
            title: "test task".to_string(),
            body: String::new(),
            status,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: tags.into_iter().map(str::to_string).collect(),
        }
    }

    fn make_note() -> Entry {
        let hlc = Hlc::pack(1_000, 0);
        Entry {
            id: EntryId::generate(),
            kind: EntryKind::Note,
            title: "not a task".to_string(),
            body: String::new(),
            status: None,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: Vec::new(),
        }
    }

    #[test]
    fn non_task_returns_none() {
        assert!(TaskView::from_entry(&make_note()).is_none());
    }

    #[test]
    fn defaults_status_open() {
        let view = TaskView::from_entry(&make_task(None, vec![])).unwrap();
        assert_eq!(view.status, TaskStatus::Open);
    }

    #[test]
    fn reads_status_done() {
        let view = TaskView::from_entry(&make_task(Some(TaskStatus::Done), vec![])).unwrap();
        assert_eq!(view.status, TaskStatus::Done);
    }

    #[test]
    fn when_today_detected() {
        let view = TaskView::from_entry(&make_task(None, vec!["when:today"])).unwrap();
        assert!(view.when_today);
    }

    #[test]
    fn when_other_not_today() {
        let view = TaskView::from_entry(&make_task(None, vec!["when:tomorrow"])).unwrap();
        assert!(!view.when_today);
    }

    #[test]
    fn priority_and_projects_extracted() {
        let view = TaskView::from_entry(&make_task(
            None,
            vec!["priority:high", "project:braint", "project:homelab"],
        ))
        .unwrap();
        assert_eq!(view.priority.as_deref(), Some("high"));
        assert_eq!(view.projects, vec!["braint", "homelab"]);
    }

    #[test]
    fn cancelled_status_read() {
        let view = TaskView::from_entry(&make_task(Some(TaskStatus::Cancelled), vec![])).unwrap();
        assert_eq!(view.status, TaskStatus::Cancelled);
    }
}
