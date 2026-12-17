//! Cached view models rebuilt only when dirty — eliminates per-frame filtering and lowercasing.

use super::{NotesKindFilter, SidebarFilter};
use crate::tui::panels::tasks::{DateFilter, StatusFilter};
use crate::tui::panels::week::{current_week_dates, date_col_index, position_of};
use crate::tui::utils::{
    doc_project_prefix, entry_matches_tag_filter_lower, is_scope_always, matches_today,
};
use braint_proto::{DocumentRef, DocumentRefId, Entry, EntryId, EntryKind, EntryLink, TaskStatus};
use chrono::NaiveDate;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarKind {
    All,
    Scratch,
    Project(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarEntry {
    pub kind: SidebarKind,
    pub label: String,
    pub count: usize,
}

impl SidebarEntry {
    pub fn matches_filter(&self, filter: &SidebarFilter) -> bool {
        match (&self.kind, filter) {
            (SidebarKind::All, SidebarFilter::All) => true,
            (SidebarKind::Scratch, SidebarFilter::Scratch) => true,
            (SidebarKind::Project(a), SidebarFilter::Project(b)) => a == b,
            _ => false,
        }
    }

    pub fn to_filter(&self) -> SidebarFilter {
        match &self.kind {
            SidebarKind::All => SidebarFilter::All,
            SidebarKind::Scratch => SidebarFilter::Scratch,
            SidebarKind::Project(name) => SidebarFilter::Project(name.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewTarget {
    #[default]
    None,
    Entry(EntryId),
    Document(DocumentRefId),
}

#[derive(Debug, Default)]
pub struct PreviewCache {
    pub target: PreviewTarget,
    pub dirty: bool,
    pub links: Vec<EntryLink>,
    pub linked_doc_snippets: Vec<(DocumentRef, String)>,
    pub doc_content_lines: Vec<String>,
    pub doc_is_binary: bool,
    pub scroll: usize,
    pub loading: bool,
    pub error: Option<String>,
}

impl PreviewCache {
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn reset(&mut self) {
        self.target = PreviewTarget::None;
        self.dirty = false;
        self.links.clear();
        self.linked_doc_snippets.clear();
        self.doc_content_lines.clear();
        self.doc_is_binary = false;
        self.scroll = 0;
        self.loading = false;
        self.error = None;
    }
}

#[derive(Debug)]
pub struct ViewCache {
    pub dirty: bool,
    pub rebuild_count: u64,
    pub projects: Vec<SidebarEntry>,
    pub scratch_indices: Vec<usize>,
    pub task_indices: Vec<usize>,
    pub pinned_task_count: usize,
    pub note_indices: Vec<usize>,
    pub pinned_note_count: usize,
    pub doc_indices: Vec<usize>,
    pub pool_indices: Vec<usize>,
    pub week_columns: [Vec<usize>; 7],
    pub tab_counts: [usize; 4],
}

impl Default for ViewCache {
    fn default() -> Self {
        Self {
            dirty: true,
            rebuild_count: 0,
            projects: Vec::new(),
            scratch_indices: Vec::new(),
            task_indices: Vec::new(),
            pinned_task_count: 0,
            note_indices: Vec::new(),
            pinned_note_count: 0,
            doc_indices: Vec::new(),
            pool_indices: Vec::new(),
            week_columns: Default::default(),
            tab_counts: [0; 4],
        }
    }
}

pub struct CacheInputs<'a> {
    pub entries: &'a [Entry],
    pub documents: &'a [DocumentRef],
    pub doc_linked_projects: &'a BTreeMap<DocumentRefId, HashSet<String>>,
    pub sidebar_filter: &'a SidebarFilter,
    pub focus_project: Option<&'a str>,
    pub status_filter: StatusFilter,
    pub date_filter: DateFilter,
    pub notes_filter: NotesKindFilter,
    pub search_query: &'a str,
    pub tag_filter: &'a str,
    pub week_offset: isize,
    pub today: NaiveDate,
}

impl ViewCache {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn rebuild(&mut self, input: CacheInputs<'_>) {
        self.dirty = false;
        self.rebuild_count = self.rebuild_count.saturating_add(1);

        let search_lower = input.search_query.trim().to_ascii_lowercase();
        let tag_lower = input.tag_filter.trim().to_ascii_lowercase();

        // 1. Discover projects and compute sidebar counts.
        let mut proj_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut scratch_total = 0usize;

        for e in input.entries {
            let projs = e.projects();
            if projs.is_empty() {
                scratch_total += 1;
            } else {
                for p in projs {
                    *proj_counts.entry(p.to_ascii_lowercase()).or_insert(0) += 1;
                }
            }
        }
        for d in input.documents {
            let mut seen_for_doc: HashSet<String> = HashSet::new();
            if let Some(p) = doc_project_prefix(&d.uri) {
                seen_for_doc.insert(p.to_ascii_lowercase());
            }
            if let Some(linked) = input.doc_linked_projects.get(&d.id) {
                for p in linked {
                    seen_for_doc.insert(p.to_ascii_lowercase());
                }
            }
            for p in seen_for_doc {
                *proj_counts.entry(p).or_insert(0) += 1;
            }
        }
        if let Some(focus) = input.focus_project
            && !focus.trim().is_empty()
        {
            proj_counts.entry(focus.to_ascii_lowercase()).or_insert(0);
        }

        self.projects.clear();
        self.projects.push(SidebarEntry {
            kind: SidebarKind::All,
            label: "All".to_string(),
            count: input.entries.len() + input.documents.len(),
        });
        self.projects.push(SidebarEntry {
            kind: SidebarKind::Scratch,
            label: "Scratch".to_string(),
            count: scratch_total,
        });
        for (name, count) in proj_counts {
            self.projects.push(SidebarEntry {
                label: name.clone(),
                kind: SidebarKind::Project(name),
                count,
            });
        }

        let entry_matches_text_and_tags = |e: &Entry| -> bool {
            if !search_lower.is_empty() {
                let title_hit = e.title.to_ascii_lowercase().contains(&search_lower);
                let body_hit =
                    !e.body.is_empty() && e.body.to_ascii_lowercase().contains(&search_lower);
                if !title_hit && !body_hit {
                    return false;
                }
            }
            entry_matches_tag_filter_lower(e, &tag_lower)
        };

        let entry_belongs_to_project = |e: &Entry, proj: &str| -> bool {
            e.projects().iter().any(|p| p.eq_ignore_ascii_case(proj))
        };

        // 2. Scratch: truly untriaged entries (no project: tag).
        self.scratch_indices.clear();
        for (idx, e) in input.entries.iter().enumerate() {
            if e.first_project().is_none() && entry_matches_text_and_tags(e) {
                self.scratch_indices.push(idx);
            }
        }

        // 3. Tasks: filtered by status, date, sidebar, with `scope:always` pinned when viewing a project.
        self.task_indices.clear();
        self.pinned_task_count = 0;
        let mut regular_tasks = Vec::new();
        for (idx, e) in input.entries.iter().enumerate() {
            if e.kind != EntryKind::Task {
                continue;
            }
            if !input.status_filter.matches(e) {
                continue;
            }
            if input.date_filter == DateFilter::Today && !matches_today(e, input.today) {
                continue;
            }
            if !entry_matches_text_and_tags(e) {
                continue;
            }
            match input.sidebar_filter {
                SidebarFilter::All => regular_tasks.push(idx),
                SidebarFilter::Scratch => {
                    if e.first_project().is_none() {
                        regular_tasks.push(idx);
                    }
                }
                SidebarFilter::Project(proj) => {
                    if entry_belongs_to_project(e, proj) {
                        regular_tasks.push(idx);
                    } else if is_scope_always(e) {
                        self.task_indices.push(idx);
                    }
                }
            }
        }
        self.pinned_task_count = self.task_indices.len();
        self.task_indices.extend(regular_tasks);

        // 4. Notes & Triaged Ideas.
        self.note_indices.clear();
        self.pinned_note_count = 0;
        let mut regular_notes = Vec::new();
        for (idx, e) in input.entries.iter().enumerate() {
            let kind_ok = match input.notes_filter {
                NotesKindFilter::All => e.kind == EntryKind::Note || e.kind == EntryKind::Idea,
                NotesKindFilter::Notes => e.kind == EntryKind::Note,
                NotesKindFilter::Ideas => e.kind == EntryKind::Idea,
            };
            if !kind_ok || !entry_matches_text_and_tags(e) {
                continue;
            }
            match input.sidebar_filter {
                SidebarFilter::All => regular_notes.push(idx),
                SidebarFilter::Scratch => {
                    if e.first_project().is_none() {
                        regular_notes.push(idx);
                    }
                }
                SidebarFilter::Project(proj) => {
                    if entry_belongs_to_project(e, proj) {
                        regular_notes.push(idx);
                    } else if is_scope_always(e) {
                        self.note_indices.push(idx);
                    }
                }
            }
        }
        self.pinned_note_count = self.note_indices.len();
        self.note_indices.extend(regular_notes);

        // 5. Documents filtered by sidebar & search.
        self.doc_indices.clear();
        for (idx, d) in input.documents.iter().enumerate() {
            if !search_lower.is_empty() {
                let title_hit = d.title.to_ascii_lowercase().contains(&search_lower);
                let uri_hit = d.uri.to_ascii_lowercase().contains(&search_lower);
                let sum_hit = d.summary.to_ascii_lowercase().contains(&search_lower);
                if !title_hit && !uri_hit && !sum_hit {
                    continue;
                }
            }
            let sidebar_ok = match input.sidebar_filter {
                SidebarFilter::All => true,
                SidebarFilter::Scratch => {
                    doc_project_prefix(&d.uri).is_none()
                        && input
                            .doc_linked_projects
                            .get(&d.id)
                            .is_none_or(|set| set.is_empty())
                }
                SidebarFilter::Project(proj) => {
                    doc_project_prefix(&d.uri).is_some_and(|p| p.eq_ignore_ascii_case(proj))
                        || input
                            .doc_linked_projects
                            .get(&d.id)
                            .is_some_and(|set| set.iter().any(|p| p.eq_ignore_ascii_case(proj)))
                }
            };
            if sidebar_ok {
                self.doc_indices.push(idx);
            }
        }

        // 6. Week Planner Pool & 7-day grid.
        let week_dates = current_week_dates(input.week_offset);
        self.pool_indices.clear();
        for col in &mut self.week_columns {
            col.clear();
        }
        for (idx, e) in input.entries.iter().enumerate() {
            if e.kind != EntryKind::Task {
                continue;
            }
            let sidebar_ok = match input.sidebar_filter {
                SidebarFilter::All => true,
                SidebarFilter::Scratch => e.first_project().is_none(),
                SidebarFilter::Project(proj) => {
                    entry_belongs_to_project(e, proj) || is_scope_always(e)
                }
            };
            if !sidebar_ok {
                continue;
            }

            let scheduled_col = e.tag_value("when").and_then(|w| {
                if w.eq_ignore_ascii_case("today") {
                    let today_iso = input.today.format("%Y-%m-%d").to_string();
                    date_col_index(&today_iso, &week_dates)
                } else {
                    date_col_index(w, &week_dates)
                }
            });

            if let Some(col_idx) = scheduled_col {
                self.week_columns[col_idx].push(idx);
            } else {
                let st = e.status.unwrap_or(TaskStatus::Open);
                if matches!(st, TaskStatus::Open | TaskStatus::Doing) {
                    self.pool_indices.push(idx);
                }
            }
        }
        for col in &mut self.week_columns {
            col.sort_by_key(|&i| position_of(&input.entries[i]));
        }

        self.tab_counts = [
            self.scratch_indices.len(),
            self.task_indices.len(),
            self.note_indices.len(),
            self.doc_indices.len(),
        ];
    }
}
