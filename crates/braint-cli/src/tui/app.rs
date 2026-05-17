//! App state and rendering.

use std::collections::HashSet;

use braint_proto::{Entry, EntryChange, EntryKind, PrincipalTag};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Help,
    Search,
    TagFilter,
}

/// Top-level view — which panel layout is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppView {
    /// Default: Scratch + Recent Activity.
    Scratch,
    /// Tasks: Today tasks + All tasks.
    Tasks,
}

/// Which sub-panel has keyboard focus in the Tasks view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskFocus {
    Today,
    All,
}

/// Kind filter for the Scratch panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Idea,
    Todo,
    Note,
    Capture,
}

impl KindFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Idea,
            Self::Idea => Self::Todo,
            Self::Todo => Self::Note,
            Self::Note => Self::Capture,
            Self::Capture => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Idea => "idea",
            Self::Todo => "todo",
            Self::Note => "note",
            Self::Capture => "capture",
        }
    }

    pub fn matches(self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Idea => matches!(entry.kind, EntryKind::Idea),
            Self::Todo => matches!(entry.kind, EntryKind::Todo),
            Self::Note => matches!(entry.kind, EntryKind::Note),
            Self::Capture => matches!(entry.kind, EntryKind::Capture),
        }
    }
}

/// Status filter for the Tasks All panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    Open,
    Done,
    Blocked,
    Cancelled,
    All,
}

impl StatusFilter {
    pub fn next(self) -> Self {
        match self {
            Self::Open => Self::Done,
            Self::Done => Self::Blocked,
            Self::Blocked => Self::Cancelled,
            Self::Cancelled => Self::All,
            Self::All => Self::Open,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
            Self::All => "all",
        }
    }

    pub fn matches(self, entry: &Entry) -> bool {
        let status = entry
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
            .unwrap_or("open");
        match self {
            Self::All => true,
            Self::Open => status == "open",
            Self::Done => status == "done",
            Self::Blocked => status == "blocked",
            Self::Cancelled => status == "cancelled",
        }
    }
}

pub struct ScratchPanel {
    pub entries: Vec<Entry>,
    pub list_state: ListState,
}

impl Default for ScratchPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ScratchPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            list_state: ListState::default(),
        }
    }

    pub fn push(&mut self, entry: Entry) {
        self.entries.insert(0, entry);
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => self.push(entry),
            EntryChange::Updated => {
                if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
                    self.entries[pos] = entry;
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
            }
        }
    }

    pub fn next(&mut self) {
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

    pub fn prev(&mut self) {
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

pub struct ActivityPanel {
    pub lines: Vec<String>,
}

impl ActivityPanel {
    pub fn new() -> Self {
        Self { lines: Vec::new() }
    }

    pub fn push(&mut self, entry: &Entry, change: EntryChange) {
        let verb = match entry.kind {
            EntryKind::Idea | EntryKind::Capture => "idea",
            EntryKind::Todo => "todo",
            EntryKind::Note => "note",
        };
        let action = match change {
            EntryChange::Created => "+",
            EntryChange::Updated => "~",
            EntryChange::Deleted => "-",
        };
        let preview = if entry.body.len() > 50 {
            format!("{}…", &entry.body[..50])
        } else {
            entry.body.clone()
        };
        self.lines.insert(0, format!("{action} [{verb}] {preview}"));
        self.lines.truncate(200);
    }
}

/// Shared task cache — all todos, single subscription, filtered at render time.
pub struct TasksPanel {
    pub entries: Vec<Entry>,
    pub today_state: ListState,
    pub all_state: ListState,
    pub focus: TaskFocus,
    pub status_filter: StatusFilter,
}

impl Default for TasksPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl TasksPanel {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            today_state: ListState::default(),
            all_state: ListState::default(),
            focus: TaskFocus::Today,
            status_filter: StatusFilter::Open,
        }
    }

    pub fn on_change(&mut self, change: EntryChange, entry: Entry) {
        match change {
            EntryChange::Created => {
                self.entries.insert(0, entry);
            }
            EntryChange::Updated => {
                if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
                    self.entries[pos] = entry;
                }
            }
            EntryChange::Deleted => {
                self.entries.retain(|e| e.id != entry.id);
            }
        }
    }

    /// Todos that are open (or have no status) and tagged when:today.
    pub fn today_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                let status = e.tags.principal.iter().find_map(|t| {
                    if let PrincipalTag::Status(s) = t {
                        Some(s.as_str())
                    } else {
                        None
                    }
                });
                let is_open = status.map(|s| s == "open").unwrap_or(true);
                let when_today = e
                    .tags
                    .principal
                    .iter()
                    .any(|t| matches!(t, PrincipalTag::When(w) if w == "today"));
                is_open && when_today
            })
            .collect()
    }

    /// Todos filtered by status_filter (for the All panel).
    pub fn filtered_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| self.status_filter.matches(e))
            .collect()
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        match self.focus {
            TaskFocus::Today => {
                let today = self.today_entries();
                self.today_state
                    .selected()
                    .and_then(|i| today.get(i).copied())
            }
            TaskFocus::All => {
                let filtered = self.filtered_entries();
                self.all_state
                    .selected()
                    .and_then(|i| filtered.get(i).copied())
            }
        }
    }

    pub fn nav_next(&mut self) {
        match self.focus {
            TaskFocus::Today => {
                let len = self.today_entries().len();
                if len == 0 {
                    return;
                }
                let i = self
                    .today_state
                    .selected()
                    .map(|i| (i + 1) % len)
                    .unwrap_or(0);
                self.today_state.select(Some(i));
            }
            TaskFocus::All => {
                let len = self.filtered_entries().len();
                if len == 0 {
                    return;
                }
                let i = self
                    .all_state
                    .selected()
                    .map(|i| (i + 1) % len)
                    .unwrap_or(0);
                self.all_state.select(Some(i));
            }
        }
    }

    pub fn nav_prev(&mut self) {
        match self.focus {
            TaskFocus::Today => {
                let len = self.today_entries().len();
                if len == 0 {
                    return;
                }
                let i = self
                    .today_state
                    .selected()
                    .map(|i| if i == 0 { len - 1 } else { i - 1 })
                    .unwrap_or(0);
                self.today_state.select(Some(i));
            }
            TaskFocus::All => {
                let len = self.filtered_entries().len();
                if len == 0 {
                    return;
                }
                let i = self
                    .all_state
                    .selected()
                    .map(|i| if i == 0 { len - 1 } else { i - 1 })
                    .unwrap_or(0);
                self.all_state.select(Some(i));
            }
        }
    }

    pub fn toggle_focus(&mut self) {
        self.focus = match self.focus {
            TaskFocus::Today => TaskFocus::All,
            TaskFocus::All => TaskFocus::Today,
        };
    }
}

pub struct App {
    pub mode: Mode,
    pub view: AppView,
    pub scratch: ScratchPanel,
    pub activity: ActivityPanel,
    pub tasks: TasksPanel,
    pub command: String,
    pub status: String,
    /// Live search query — applied as case-insensitive body substring filter.
    pub search_query: String,
    /// Tag filter — applied as case-insensitive substring over all tag strings.
    pub tag_filter: String,
    /// Kind filter for the Scratch panel (`f` to cycle).
    pub kind_filter: KindFilter,
    /// Entry shown in the detail overlay (`Enter` to open, `Esc` to close).
    pub detail_entry: Option<Entry>,
    /// True when the delete confirm prompt is shown inside the detail overlay.
    pub delete_confirm: bool,
    /// Body edit buffer — `Some` while editing body in the detail overlay.
    pub edit_buffer: Option<String>,
    /// Tag-add input buffer — `Some` while `+` mode is active in the detail overlay.
    pub tag_input: Option<String>,
    /// True while tag-remove selection mode is active in the detail overlay.
    pub tag_remove_active: bool,
    /// Flattened list of all current entry tags as display strings (built when entering `-` mode).
    pub tag_remove_items: Vec<String>,
    /// Cursor row inside the tag-remove list.
    pub tag_remove_cursor: usize,
    /// Indices in `tag_remove_items` toggled for removal.
    pub tag_remove_toggled: HashSet<usize>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            mode: Mode::Normal,
            view: AppView::Scratch,
            scratch: ScratchPanel::new(),
            activity: ActivityPanel::new(),
            tasks: TasksPanel::new(),
            command: String::new(),
            status: String::new(),
            search_query: String::new(),
            tag_filter: String::new(),
            kind_filter: KindFilter::All,
            detail_entry: None,
            delete_confirm: false,
            edit_buffer: None,
            tag_input: None,
            tag_remove_active: false,
            tag_remove_items: Vec::new(),
            tag_remove_cursor: 0,
            tag_remove_toggled: HashSet::new(),
        }
    }

    /// Build the flat list of display strings for all tags on `entry`.
    /// Principal tags as "prefix:value", free tags as "#value".
    pub fn build_tag_remove_items(entry: &Entry) -> Vec<String> {
        let mut items: Vec<String> = entry
            .tags
            .principal
            .iter()
            .map(|t| format!("{}:{}", t.prefix(), t.value()))
            .collect();
        for f in &entry.tags.free {
            items.push(format!("#{f}"));
        }
        items
    }

    pub fn render(&mut self, f: &mut Frame) {
        let size = f.area();

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(size);

        self.render_header(f, outer[0]);

        match self.view {
            AppView::Scratch => {
                let body = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
                    .split(outer[1]);
                self.render_scratch(f, body[0]);
                self.render_activity(f, body[1]);
            }
            AppView::Tasks => {
                let body = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
                    .split(outer[1]);
                self.render_today(f, body[0]);
                self.render_all_tasks(f, body[1]);
            }
        }

        // Command / search / tag-filter bar
        let cmd_text = match self.mode {
            Mode::Command => format!(":{}", self.command),
            Mode::Help => " [q/?/Esc] close help  [j/k] nav  [:] command mode".to_string(),
            Mode::Search => format!("/{}", self.search_query),
            Mode::TagFilter => format!("#{}", self.tag_filter),
            Mode::Normal => String::new(),
        };
        let cmd_widget = Paragraph::new(cmd_text).style(Style::default().fg(Color::Yellow));
        f.render_widget(cmd_widget, outer[2]);

        let status = Paragraph::new(self.status.clone()).style(Style::default().fg(Color::Gray));
        f.render_widget(status, outer[3]);

        if self.mode == Mode::Help {
            self.render_help(f, size);
        }

        // Detail overlay renders on top of everything.
        if self.detail_entry.is_some() {
            self.render_detail(f, size);
        }
    }

    fn render_header(&self, f: &mut Frame, area: Rect) {
        let view_indicator = match self.view {
            AppView::Scratch => "Scratch",
            AppView::Tasks => "Tasks",
        };
        let search_indicator = if !self.search_query.is_empty() {
            format!("  /\"{}\"", self.search_query)
        } else {
            String::new()
        };
        let tag_indicator = if !self.tag_filter.is_empty() {
            format!("  #\"{}\"", self.tag_filter)
        } else {
            String::new()
        };
        let text = format!(
            " braint [{view_indicator}]{search_indicator}{tag_indicator}  [t] tasks  [/] search  [#] tag filter  [?] help  [q] quit"
        );
        let header =
            Paragraph::new(text).style(Style::default().bg(Color::DarkGray).fg(Color::White));
        f.render_widget(header, area);
    }

    fn render_scratch(&mut self, f: &mut Frame, area: Rect) {
        let query = self.search_query.to_lowercase();
        let tag_f = self.tag_filter.clone();
        let kf = self.kind_filter;
        let visible: Vec<&Entry> = self
            .scratch
            .entries
            .iter()
            .filter(|e| kf.matches(e))
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, &tag_f))
            .collect();

        let title = format!(
            " Scratch ({}/{}) [f: {}] ",
            visible.len(),
            self.scratch.entries.len(),
            kf.label()
        );
        let block = Block::default().borders(Borders::ALL).title(title);

        let items: Vec<ListItem> = visible
            .iter()
            .map(|e| {
                let preview = if e.body.len() > 60 {
                    format!("{}…", &e.body[..60])
                } else {
                    e.body.clone()
                };
                let proj = e
                    .project
                    .as_ref()
                    .map(|p| format!("[{}] ", p))
                    .unwrap_or_default();
                ListItem::new(Line::from(format!("• {proj}{preview}")))
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");

        f.render_stateful_widget(list, area, &mut self.scratch.list_state);
    }

    fn render_activity(&mut self, f: &mut Frame, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Recent Activity ");
        let items: Vec<ListItem> = self
            .activity
            .lines
            .iter()
            .map(|l| ListItem::new(Line::from(l.as_str())))
            .collect();
        let list = List::new(items).block(block);
        f.render_widget(list, area);
    }

    fn render_today(&mut self, f: &mut Frame, area: Rect) {
        let query = self.search_query.to_lowercase();
        let tag_f = self.tag_filter.clone();
        let today: Vec<&Entry> = self
            .tasks
            .today_entries()
            .into_iter()
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, &tag_f))
            .collect();

        let focused = self.tasks.focus == TaskFocus::Today;
        let title = format!(" Today ({}) ", today.len());
        let border_style = if focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(border_style);

        let items: Vec<ListItem> = today
            .iter()
            .map(|e| {
                let status = e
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
                    .unwrap_or("open");
                let id_short = format!("{}", e.id);
                let id_short = &id_short[..8];
                let proj = e
                    .project
                    .as_ref()
                    .map(|p| format!("[{}] ", p))
                    .unwrap_or_default();
                let preview = if e.body.len() > 55 {
                    format!("{}…", &e.body[..55])
                } else {
                    e.body.clone()
                };
                let text = format!("{id_short} {proj}{preview} [{status}]");
                ListItem::new(Line::from(text))
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");

        f.render_stateful_widget(list, area, &mut self.tasks.today_state);
    }

    fn render_all_tasks(&mut self, f: &mut Frame, area: Rect) {
        let query = self.search_query.to_lowercase();
        let tag_f = self.tag_filter.clone();
        let sf = self.tasks.status_filter;
        let filtered: Vec<&Entry> = self
            .tasks
            .filtered_entries()
            .into_iter()
            .filter(|e| query.is_empty() || e.body.to_lowercase().contains(&query))
            .filter(|e| entry_matches_tag_filter(e, &tag_f))
            .collect();

        let focused = self.tasks.focus == TaskFocus::All;
        let title = format!(
            " All Tasks ({}/{}) [s: {}] ",
            filtered.len(),
            self.tasks.entries.len(),
            sf.label()
        );
        let border_style = if focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(border_style);

        let items: Vec<ListItem> = filtered
            .iter()
            .map(|e| {
                let status = e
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
                    .unwrap_or("open");
                let id_short = format!("{}", e.id);
                let id_short = &id_short[..8];
                let proj = e
                    .project
                    .as_ref()
                    .map(|p| format!("[{}] ", p))
                    .unwrap_or_default();
                let preview = if e.body.len() > 55 {
                    format!("{}…", &e.body[..55])
                } else {
                    e.body.clone()
                };
                let text = format!("{id_short} {proj}{preview} [{status}]");
                ListItem::new(Line::from(text))
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");

        f.render_stateful_widget(list, area, &mut self.tasks.all_state);
    }

    fn render_help(&self, f: &mut Frame, area: Rect) {
        let popup = centered_rect(64, 26, area);
        f.render_widget(Clear, popup);
        let help_text = vec![
            Line::from(vec![Span::styled(
                " Keybindings",
                Style::default().add_modifier(Modifier::BOLD),
            )]),
            Line::from(""),
            Line::from("  j / ↓    navigate down"),
            Line::from("  k / ↑    navigate up"),
            Line::from("  Tab      switch panel focus (tasks view)"),
            Line::from("  t        switch to tasks view"),
            Line::from("  Esc      back to scratch / exit mode"),
            Line::from("  :        enter command mode"),
            Line::from("  /        search mode (filter by body text)"),
            Line::from("  #        tag filter mode (filter by tag substring)"),
            Line::from("  f        cycle kind filter (Scratch view)"),
            Line::from("  s        cycle status filter (Tasks view, All panel)"),
            Line::from("  Enter    open entry detail overlay"),
            Line::from("  ?        toggle this help"),
            Line::from("  q        quit"),
            Line::from(""),
            Line::from("  Tasks view"),
            Line::from("  d  mark done    c  cancel    b  block"),
            Line::from(""),
            Line::from("  Detail overlay"),
            Line::from("  d/c/b  lifecycle   e  edit body   D  delete"),
            Line::from("  +  add tags        -  remove tags  K  cycle kind"),
            Line::from("  Esc  close"),
        ];
        let help = Paragraph::new(help_text)
            .block(Block::default().borders(Borders::ALL).title(" Help "))
            .style(Style::default().bg(Color::DarkGray));
        f.render_widget(help, popup);
    }

    fn render_detail(&self, f: &mut Frame, area: Rect) {
        let entry = match &self.detail_entry {
            Some(e) => e,
            None => return,
        };

        let popup = centered_rect(70, 22, area);
        f.render_widget(Clear, popup);

        let status = entry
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
            .unwrap_or("open");

        let kind_str = match entry.kind {
            EntryKind::Idea => "idea",
            EntryKind::Todo => "todo",
            EntryKind::Note => "note",
            EntryKind::Capture => "capture",
        };

        let proj_str = entry.project.as_ref().map(|p| p.0.as_str()).unwrap_or("—");

        let tags_str = {
            let mut parts: Vec<String> = entry
                .tags
                .principal
                .iter()
                .map(|t| format!("{}:{}", t.prefix(), t.value()))
                .collect();
            for f in &entry.tags.free {
                parts.push(format!("#{f}"));
            }
            if parts.is_empty() {
                "—".to_string()
            } else {
                parts.join("  ")
            }
        };

        let body_display = if let Some(buf) = &self.edit_buffer {
            format!("  [editing] {buf}_")
        } else {
            format!("  {}", entry.body)
        };

        let mut lines = vec![
            Line::from(""),
            Line::from(format!("  ID:      {}", entry.id)),
            Line::from(format!("  Kind:    {kind_str}  [K] cycle")),
            Line::from(format!("  Project: {proj_str}")),
            Line::from(format!("  Status:  {status}")),
            Line::from(format!("  Tags:    {tags_str}")),
            Line::from(""),
            Line::from(body_display),
            Line::from(""),
        ];

        if self.delete_confirm {
            lines.push(Line::from(vec![Span::styled(
                "  Delete this entry? [y] confirm  [n] cancel",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )]));
        } else if self.edit_buffer.is_some() {
            lines.push(Line::from("  Enter: save  Esc: cancel edit"));
        } else if let Some(input) = &self.tag_input {
            lines.push(Line::from(format!("  [+] {input}_")));
            lines.push(Line::from("  Enter: apply  Esc: cancel"));
        } else if self.tag_remove_active {
            lines.push(Line::from(vec![Span::styled(
                "  Remove tags: [j/k] nav  [Space] toggle  [Enter] confirm  [Esc] cancel",
                Style::default().fg(Color::Yellow),
            )]));
            for (i, tag_str) in self.tag_remove_items.iter().enumerate() {
                let check = if self.tag_remove_toggled.contains(&i) {
                    "[x]"
                } else {
                    "[ ]"
                };
                let style = if i == self.tag_remove_cursor {
                    Style::default()
                        .bg(Color::Blue)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                lines.push(Line::from(vec![Span::styled(
                    format!("  {check} {tag_str}"),
                    style,
                )]));
            }
        } else {
            let is_todo = entry.kind == EntryKind::Todo;
            if is_todo {
                lines.push(Line::from(
                    "  [d] done  [c] cancel  [b] block  [e] edit  [+] add tag  [-] remove tag",
                ));
                lines.push(Line::from("  [D] delete  [Esc] close"));
            } else {
                lines.push(Line::from(
                    "  [e] edit body  [+] add tag  [-] remove tag  [D] delete  [Esc] close",
                ));
            }
        }

        let detail = Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Entry Detail "),
            )
            .style(Style::default().bg(Color::DarkGray));
        f.render_widget(detail, popup);
    }
}

fn entry_matches_tag_filter(entry: &Entry, filter: &str) -> bool {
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

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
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
