//! Top-level Phase 4 frame layout — ensures cached views and delegates to panels & overlays.

use std::time::Instant;

use super::app::{App, FooterMode, MainTab, PaneFocus, SidebarFilter, WorkspaceView};
use super::overlays;
use super::panels;
use super::theme::Theme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
};
use throbber_widgets_tui::Throbber;

/// Consistent outer pane border: bright static neon (`BorderType::Thick`) when focused,
/// muted `Rounded` border when unfocused. Zero animated border effects.
pub fn pane_block(title: String, focused: bool, theme: &Theme) -> Block<'static> {
    if focused {
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Thick)
            .border_style(
                Style::default()
                    .fg(theme.border_focus)
                    .add_modifier(Modifier::BOLD),
            )
            .title(title)
            .title_style(
                Style::default()
                    .fg(theme.border_focus)
                    .add_modifier(Modifier::BOLD),
            )
    } else {
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_dim))
            .title(title)
            .title_style(Style::default().fg(Color::Gray))
    }
}

pub fn render(app: &mut App, f: &mut Frame) {
    let elapsed = app.last_frame.elapsed();
    app.last_frame = Instant::now();

    app.ensure_cache();

    let size = f.area();
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(size);

    render_topbar(app, f, outer[0]);
    match app.view {
        WorkspaceView::Core => render_core_workspace(app, f, outer[1]),
        WorkspaceView::WeekPlanner => render_week_planner(app, f, outer[1]),
    }
    render_footer(app, f, outer[2]);

    overlays::render(app, f, size);

    if app.effects_enabled {
        let fx_elapsed = tachyonfx::Duration::from_millis(elapsed.as_millis() as u32);
        app.effects
            .process_effects(fx_elapsed, f.buffer_mut(), size);
    }
}

fn render_topbar(app: &mut App, f: &mut Frame, area: Rect) {
    let right_width: u16 = if app.sync_status.total_peers > 0 {
        let label_len = if app.sync_status.syncing {
            9
        } else {
            format!(
                "⇄ {}/{}",
                app.sync_status.connected_peers, app.sync_status.total_peers
            )
            .chars()
            .count() as u16
                + 3
        };
        label_len + 3
    } else {
        3
    };

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(0), Constraint::Length(right_width)])
        .split(area);

    let accent = app.theme.accent;
    let secondary = app.theme.secondary;

    let mut spans = vec![
        Span::raw(" "),
        Span::styled(
            "braint",
            Style::default().fg(accent).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
    ];

    let tabs = [
        (
            MainTab::Tasks,
            app.keymap.tab_tasks.label(),
            app.cache.tab_counts[0],
        ),
        (
            MainTab::Notes,
            app.keymap.tab_notes.label(),
            app.cache.tab_counts[1],
        ),
        (
            MainTab::Documents,
            app.keymap.tab_docs.label(),
            app.cache.tab_counts[2],
        ),
    ];

    for (tab, key_lbl, count) in tabs {
        let active = app.view == WorkspaceView::Core && app.main_tab == tab;
        let label = format!(" [{key_lbl}] {}({count}) ", tab.label());
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
    }

    let week_active = app.view == WorkspaceView::WeekPlanner;
    let week_style = if week_active {
        Style::default()
            .fg(Color::Black)
            .bg(secondary)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    spans.push(Span::styled(
        format!(" [{}] Week ", app.keymap.week.label()),
        week_style,
    ));
    spans.push(Span::raw(" "));

    let act_style = if app.show_activity {
        Style::default()
            .fg(Color::Black)
            .bg(secondary)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    spans.push(Span::styled(
        format!(" [{}] Activity ", app.keymap.activity.label()),
        act_style,
    ));

    if let Some(ref sc) = app.scope_filter {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!(" scope:{sc} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if let Some(ref proj) = app.focus_project {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!(" ◉ focus:{proj} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    } else if let SidebarFilter::Project(ref proj) = app.sidebar_filter {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!(" proj:{proj} "),
            Style::default().fg(secondary),
        ));
    } else if app.sidebar_filter == SidebarFilter::Scratch {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            " ◇ Scratch ",
            Style::default().fg(Color::Yellow),
        ));
    }

    if let Some(ref cat) = app.category_filter {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!(" cat:{cat} "),
            Style::default()
                .fg(Color::Black)
                .bg(secondary)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if !app.search_query.is_empty() {
        spans.push(Span::styled(
            format!("  /\"{}\"", app.search_query),
            Style::default().fg(accent),
        ));
    }
    if !app.tag_filter.is_empty() {
        spans.push(Span::styled(
            format!("  #\"{}\"", app.tag_filter),
            Style::default().fg(secondary),
        ));
    }
    if !app.selected_ids.is_empty() {
        spans.push(Span::styled(
            format!("  [{} sel]", app.selected_ids.len()),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    f.render_widget(Paragraph::new(Line::from(spans)), chunks[0]);

    if app.sync_status.total_peers > 0 {
        let sync_span = if app.sync_status.syncing {
            Span::styled(
                "⟳ sync ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            let color = if app.sync_status.connected_peers == app.sync_status.total_peers {
                Color::Green
            } else if app.sync_status.connected_peers > 0 {
                Color::Yellow
            } else {
                Color::DarkGray
            };
            Span::styled(
                format!(
                    "⇄ {}/{} ",
                    app.sync_status.connected_peers, app.sync_status.total_peers
                ),
                Style::default().fg(color),
            )
        };
        let dot_span = if app.daemon_ok {
            Span::styled("●", Style::default().fg(Color::Green))
        } else {
            Span::styled("○", Style::default().fg(Color::Yellow))
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![sync_span, dot_span])),
            chunks[1],
        );
    } else if app.daemon_ok {
        f.render_widget(
            Paragraph::new(" ●").style(Style::default().fg(Color::Green)),
            chunks[1],
        );
    } else {
        let throbber = Throbber::default().throbber_style(Style::default().fg(Color::Yellow));
        f.render_stateful_widget(throbber, chunks[1], &mut app.throbber_state);
    }
}

fn render_core_workspace(app: &mut App, f: &mut Frame, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(22),
            Constraint::Percentage(44),
            Constraint::Percentage(34),
        ])
        .split(area);

    if app.show_activity {
        let left = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(cols[0]);
        render_sidebar_pane(app, f, left[0]);
        render_activity_pane(app, f, left[1]);
    } else {
        render_sidebar_pane(app, f, cols[0]);
    }

    render_main_pane(app, f, cols[1]);
    panels::preview::render(app, f, cols[2]);
}

fn render_sidebar_pane(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.pane_focus == PaneFocus::Sidebar;
    let focus_tag = app
        .focus_project
        .as_ref()
        .map(|p| format!(" ★ {p} "))
        .unwrap_or_default();
    let block = pane_block(format!(" Organize{focus_tag}"), focused, &app.theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    panels::sidebar::render(app, f, inner);
}

fn render_main_pane(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.pane_focus == PaneFocus::Main;
    let scope_part = app
        .scope_filter
        .as_deref()
        .map(|s| format!("scope:{s} · "))
        .unwrap_or_default();
    let proj_part = match &app.sidebar_filter {
        SidebarFilter::All => "All".to_string(),
        SidebarFilter::Scratch => "Scratch".to_string(),
        SidebarFilter::Project(p) => format!("project:{p}"),
    };
    let cat_part = app
        .category_filter
        .as_deref()
        .map(|c| format!(" · cat:{c}"))
        .unwrap_or_default();
    let count = app.cache.tab_counts[app.main_tab.index()];
    let block = pane_block(
        format!(
            " {} ({count}) · {scope_part}{proj_part}{cat_part} ",
            app.main_tab.label()
        ),
        focused,
        &app.theme,
    );

    let inner = block.inner(area);
    f.render_widget(block, area);
    app.materialize_pane_effects(area, focused);

    match app.main_tab {
        MainTab::Tasks => panels::tasks::render(app, f, inner),
        MainTab::Notes => panels::notes::render(app, f, inner),
        MainTab::Documents => panels::documents::render(app, f, inner),
    }
}

fn render_activity_pane(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.pane_focus == PaneFocus::Activity;
    let block = pane_block(" Activity ".to_string(), focused, &app.theme);
    let inner = block.inner(area);
    f.render_widget(block, area);
    app.activity.render(f, inner);
}

fn render_week_planner(app: &mut App, f: &mut Frame, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
        .split(area);

    render_pool_pane(app, f, cols[0]);
    render_week_grid_pane(app, f, cols[1]);
}

fn render_pool_pane(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.pane_focus == PaneFocus::Pool;
    let count = app.cache.pool_indices.len();
    let block = pane_block(
        format!(" Unscheduled Tasks ({count}) "),
        focused,
        &app.theme,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    panels::pool::render(app, f, inner);
}

fn render_week_grid_pane(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.pane_focus == PaneFocus::WeekGrid;
    let dates = panels::week::current_week_dates(app.week_offset);
    let week_label = panels::week::week_title(&dates);
    let block = pane_block(
        format!(" {week_label}   [H/L] prev/next week "),
        focused,
        &app.theme,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    panels::week::render(app, f, inner);
}

fn render_footer(app: &App, f: &mut Frame, area: Rect) {
    match app.footer_mode {
        FooterMode::Command => {
            f.render_widget(
                Paragraph::new(format!(" :{}_", app.command))
                    .style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                area,
            );
            return;
        }
        FooterMode::Search => {
            f.render_widget(
                Paragraph::new(format!(" /{}_", app.search_query))
                    .style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                area,
            );
            return;
        }
        FooterMode::TagFilter => {
            f.render_widget(
                Paragraph::new(format!(" #{}_", app.tag_filter))
                    .style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                area,
            );
            return;
        }
        FooterMode::Normal => {}
    }

    if !app.status.is_empty() {
        f.render_widget(
            Paragraph::new(format!("  {}", app.status)).style(
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            area,
        );
        return;
    }

    let k = &app.keymap;
    let text = if !app.selected_ids.is_empty() {
        format!(
            " Batch ({}): [{}] done  [{}] tag  [{}] delete  [{}] toggle  [Esc] clear selection",
            app.selected_ids.len(),
            k.done.label(),
            k.tag_add.label(),
            k.delete.label(),
            k.select.label()
        )
    } else {
        match app.pane_focus {
            PaneFocus::Sidebar => format!(
                " j/k select  Enter filter  [{}] Scope  [{}] Focus  [{}] Activity  [1-3] tabs  [{}] help",
                k.cycle_scope.label(),
                k.focus.label(),
                k.activity.label(),
                k.help.label()
            ),
            PaneFocus::Main => match app.main_tab {
                MainTab::Tasks => format!(
                    " [{}] done [{}] cancel [{}] block [{}] doing  [s] status [w] date  [{}] cap  [{}] scope  [{}] help",
                    k.done.label(),
                    k.cancel.label(),
                    k.block.label(),
                    k.doing.label(),
                    k.capture.label(),
                    k.cycle_scope.label(),
                    k.help.label()
                ),
                MainTab::Notes => format!(
                    " [{}] triage scratch  [{}] capture  [{}] select  [{}] tag  [{}] link  Enter detail  [{}] help",
                    k.triage.label(),
                    k.capture.label(),
                    k.select.label(),
                    k.tag_add.label(),
                    k.link.label(),
                    k.help.label()
                ),
                MainTab::Documents => format!(
                    " j/k select  [{}] link  [{}] rm ref  [{}] preview pane  [{}] focus  [{}] activity  [{}] help",
                    k.link.label(),
                    k.delete.label(),
                    k.next_pane.label(),
                    k.focus.label(),
                    k.activity.label(),
                    k.help.label()
                ),
            },
            PaneFocus::Preview => format!(
                " j/k scroll content  [{}] next pane  [{}] main  [{}] activity  [{}] help",
                k.next_pane.label(),
                k.prev_pane.label(),
                k.activity.label(),
                k.help.label()
            ),
            PaneFocus::Activity => format!(
                " j/k scroll activity  [{}] hide activity  [{}] pane  [{}] help  [{}] quit",
                k.activity.label(),
                k.next_pane.label(),
                k.help.label(),
                k.quit.label()
            ),
            PaneFocus::Pool => format!(
                " j/k nav  [a] assign day  [{}] week grid  [H/L] prev/next week  [Esc] core  [{}] help",
                k.next_pane.label(),
                k.help.label()
            ),
            PaneFocus::WeekGrid => format!(
                " h/l day  j/k task  [r] unschedule  [H/L] week  [{}] pool  [Esc] core  [{}] help",
                k.next_pane.label(),
                k.help.label()
            ),
        }
    };

    f.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::Black).bg(app.theme.accent)),
        area,
    );
}
