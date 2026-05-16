//! App state and rendering.

use braint_proto::{Entry, EntryChange, EntryKind, PrincipalTag};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Help,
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

    pub fn selected_entry(&self) -> Option<&Entry> {
        match self.focus {
            TaskFocus::Today => {
                let today = self.today_entries();
                self.today_state
                    .selected()
                    .and_then(|i| today.get(i).copied())
            }
            TaskFocus::All => self.all_state.selected().and_then(|i| self.entries.get(i)),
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
                let len = self.entries.len();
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
                let len = self.entries.len();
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
        }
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

        let cmd_text = match self.mode {
            Mode::Command => format!(":{}", self.command),
            Mode::Help => " [q/?/Esc] close help  [j/k] nav  [:] command mode".to_string(),
            Mode::Normal => String::new(),
        };
        let cmd_widget = Paragraph::new(cmd_text).style(Style::default().fg(Color::Yellow));
        f.render_widget(cmd_widget, outer[2]);

        let status = Paragraph::new(self.status.clone()).style(Style::default().fg(Color::Gray));
        f.render_widget(status, outer[3]);

        if self.mode == Mode::Help {
            self.render_help(f, size);
        }
    }

    fn render_header(&self, f: &mut Frame, area: Rect) {
        let view_indicator = match self.view {
            AppView::Scratch => "Scratch",
            AppView::Tasks => "Tasks",
        };
        let text = format!(
            " braint [{view_indicator}]  [t] tasks  [?] help  [q] quit  [j/k] nav  [:] cmd"
        );
        let header =
            Paragraph::new(text).style(Style::default().bg(Color::DarkGray).fg(Color::White));
        f.render_widget(header, area);
    }

    fn render_scratch(&mut self, f: &mut Frame, area: Rect) {
        let title = format!(" Scratch ({}) ", self.scratch.entries.len());
        let block = Block::default().borders(Borders::ALL).title(title);

        let items: Vec<ListItem> = self
            .scratch
            .entries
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
        let today = self.tasks.today_entries();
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
        let focused = self.tasks.focus == TaskFocus::All;
        let title = format!(" All Tasks ({}) ", self.tasks.entries.len());
        let border_style = if focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(border_style);

        let items: Vec<ListItem> = self
            .tasks
            .entries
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
        use ratatui::widgets::Clear;
        let popup = centered_rect(60, 18, area);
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
            Line::from("  Esc      back to scratch / exit command mode"),
            Line::from("  :        enter command mode"),
            Line::from("  ?        toggle this help"),
            Line::from("  q        quit"),
            Line::from(""),
            Line::from("  Tasks view (d/c/b on selected)"),
            Line::from("  d  mark done    c  cancel    b  block"),
            Line::from(""),
            Line::from("  Command mode (:)"),
            Line::from("  :todo <text>    create a task"),
            Line::from("  :idea <text>    capture an idea"),
            Line::from("  Enter           send command"),
        ];
        let help = Paragraph::new(help_text)
            .block(Block::default().borders(Borders::ALL).title(" Help "))
            .style(Style::default().bg(Color::DarkGray));
        f.render_widget(help, popup);
    }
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
