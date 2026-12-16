//! Top-level frame layout: splits the terminal area and delegates to domain modules.

use std::time::Instant;

use super::app::{App, AppView, Mode, PanelFocus};
use super::overlays;
use super::panels::{Panel, PanelCtx};
use super::theme;
use super::utils::{entry_status, truncate_str};
use braint_proto::EntryKind;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Tabs},
};
use throbber_widgets_tui::Throbber;

pub fn render(app: &mut App, f: &mut Frame) {
    let elapsed = app.last_frame.elapsed();
    app.last_frame = Instant::now();

    let size = f.area();

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(6),
            Constraint::Length(1),
        ])
        .split(size);

    render_topbar(app, f, outer[0]);
    match app.view {
        AppView::Inspector => render_inspector(app, f, outer[1]),
        AppView::WeekPlanner => render_week_planner(app, f, outer[1]),
    }
    render_detail_strip(app, f, outer[2]);
    render_footer(app, f, outer[3]);

    if app.mode == Mode::Help {
        overlays::help::render(app, f, size);
    }
    if app.detail_entry.is_some() {
        overlays::detail::render(app, f, size);
    }
    if app.review_open {
        overlays::review::render(app, f, size);
    }
    if app.link_overlay_open {
        overlays::link::render(app, f, size);
    }
    if app.assign_mode {
        render_assign_overlay(app, f, size);
    }

    let fx_elapsed = tachyonfx::Duration::from_millis(elapsed.as_millis() as u32);
    app.effects
        .process_effects(fx_elapsed, f.buffer_mut(), size);
}

fn render_topbar(app: &mut App, f: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(0), Constraint::Length(3)])
        .split(area);

    let view_label = match app.view {
        AppView::Inspector => "inspector",
        AppView::WeekPlanner => "week planner",
    };
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(
            "braint",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" · {view_label}"),
            Style::default().fg(Color::DarkGray),
        ),
    ];

    if !app.search_query.is_empty() {
        spans.push(Span::styled(
            format!("  /\"{}\"", app.search_query),
            Style::default().fg(app.theme.accent),
        ));
    }
    if !app.tag_filter.is_empty() {
        spans.push(Span::styled(
            format!("  #\"{}\"", app.tag_filter),
            Style::default().fg(app.theme.secondary),
        ));
    }
    if !app.global_filter.is_empty() {
        spans.push(Span::styled(
            format!("  *\"{}\"", app.global_filter),
            Style::default().fg(Color::Yellow),
        ));
    }

    f.render_widget(Paragraph::new(Line::from(spans)), chunks[0]);

    if app.daemon_ok {
        f.render_widget(
            Paragraph::new(" ●").style(Style::default().fg(Color::Green)),
            chunks[1],
        );
    } else {
        let throbber = Throbber::default().throbber_style(Style::default().fg(Color::Yellow));
        f.render_stateful_widget(throbber, chunks[1], &mut app.throbber_state);
    }
}

fn render_inspector(app: &mut App, f: &mut Frame, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(cols[1]);

    render_left_panel(app, f, cols[0]);
    render_tasks_panel(app, f, right[0]);
    render_activity_panel(app, f, right[1]);
}

fn render_week_planner(app: &mut App, f: &mut Frame, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(30), Constraint::Percentage(70)])
        .split(area);

    render_pool_panel(app, f, cols[0]);
    render_week_grid_panel(app, f, cols[1]);
}

fn render_pool_panel(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.panel_focus == PanelFocus::Pool;
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border_dim
    };

    let count = app.pool.entries.len();
    let title = format!(" Unassigned ({count}) ");

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(title);

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.materialize_pane_effects(area, focused);

    let ctx = PanelCtx {
        theme: &app.theme,
        focused,
        inspector_tab: app.inspector_tab,
        search_query: &app.search_query,
        tag_filter: &app.tag_filter,
        global_filter: &app.global_filter,
    };
    app.pool.render(f, inner, &ctx);
}

fn render_week_grid_panel(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.panel_focus == PanelFocus::WeekGrid;
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border_dim
    };

    let dates = app.week.dates();
    let week_label = crate::tui::panels::week::week_title(&dates);
    let title = format!(" {week_label} ");

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(title);

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.materialize_pane_effects(area, focused);

    let ctx = PanelCtx {
        theme: &app.theme,
        focused,
        inspector_tab: app.inspector_tab,
        search_query: &app.search_query,
        tag_filter: &app.tag_filter,
        global_filter: &app.global_filter,
    };
    app.week.render(f, inner, &ctx);
}

fn render_left_panel(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.panel_focus == PanelFocus::Left;
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border_dim
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(" Entry ");

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.materialize_pane_effects(area, focused);

    let inner_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(inner);

    let (all_c, ideas_tab_c, notes_c, tasks_c) = app.tab_counts();
    let tab_titles = vec![
        format!(" all({all_c}) "),
        format!(" ideas({ideas_tab_c}) "),
        format!(" notes({notes_c}) "),
        format!(" tasks({tasks_c}) "),
    ];
    let accent = app.theme.accent;
    let tabs = Tabs::new(tab_titles)
        .select(app.inspector_tab)
        .style(Style::default().fg(Color::DarkGray))
        .highlight_style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .divider("│");
    f.render_widget(tabs, inner_chunks[0]);

    let ctx = PanelCtx {
        theme: &app.theme,
        focused,
        inspector_tab: app.inspector_tab,
        search_query: &app.search_query,
        tag_filter: &app.tag_filter,
        global_filter: &app.global_filter,
    };

    app.scratch.render(f, inner_chunks[1], &ctx);
}

fn render_tasks_panel(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.panel_focus == PanelFocus::Today;
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border_dim
    };

    let date_filter = app.tasks.date_filter;
    let panel_len = app.tasks.panel_entries(date_filter).len();
    let title = format!(
        " Tasks ({}) [{} · {}] ",
        panel_len,
        app.tasks.status_filter.label(),
        app.tasks.date_filter.label()
    );

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(title);

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.materialize_pane_effects(area, focused);

    let ctx = PanelCtx {
        theme: &app.theme,
        focused,
        inspector_tab: app.inspector_tab,
        search_query: &app.search_query,
        tag_filter: &app.tag_filter,
        global_filter: &app.global_filter,
    };
    app.tasks.render(f, inner, &ctx);
}

fn render_activity_panel(app: &mut App, f: &mut Frame, area: Rect) {
    let focused = app.panel_focus == PanelFocus::Activity;
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border_dim
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(" Activity ");

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.materialize_pane_effects(area, focused);

    let ctx = PanelCtx {
        theme: &app.theme,
        focused,
        inspector_tab: app.inspector_tab,
        search_query: &app.search_query,
        tag_filter: &app.tag_filter,
        global_filter: &app.global_filter,
    };
    app.activity.render(f, inner, &ctx);
}

fn render_detail_strip(app: &App, f: &mut Frame, area: Rect) {
    let title = match app.cursor_entry() {
        Some(e) => {
            let id_str = e.id.to_string();
            format!(" {} · {} ", theme::kind_badge(e.kind), &id_str[..8])
        }
        None => " Detail ".to_string(),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border_dim))
        .title(title);

    let inner = block.inner(area);
    f.render_widget(block, area);

    let entry = match app.cursor_entry() {
        Some(e) => e,
        None => {
            f.render_widget(
                Paragraph::new("  Navigate to an entry to see details.")
                    .style(Style::default().fg(Color::DarkGray)),
                inner,
            );
            return;
        }
    };

    let status_str = entry_status(entry);
    let glyph = theme::status_glyph(status_str);
    let glyph_color = app.theme.status_color(status_str);
    let badge = theme::kind_badge(entry.kind);
    let badge_color = app.theme.kind_color(entry.kind);
    let proj = entry.project.as_ref().map(|p| p.0.as_str()).unwrap_or("—");
    let id_str = entry.id.to_string();
    let id_short = &id_str[..8];
    let created_ago = theme::time_ago(entry.created_at.physical_ms);
    let modified_ago = theme::time_ago(entry.last_modified_at.physical_ms);

    let body_width = inner.width.saturating_sub(8) as usize;
    let body_preview = truncate_str(&entry.body, body_width);

    let is_todo = entry.kind == EntryKind::Task;
    let hint = if is_todo {
        "  [d] done  [c] cancel  [b] block  [L] link  [Enter] detail  [^h/l] panel"
    } else {
        "  [Enter] detail  [Tab] tabs  [^h/l] panel  [/] filter  [#] tags"
    };

    let mut tag_spans: Vec<Span> = vec![Span::styled(
        "  Tags: ",
        Style::default().fg(Color::DarkGray),
    )];
    if entry.tags.principal.is_empty() && entry.tags.free.is_empty() {
        tag_spans.push(Span::styled("—", Style::default().fg(Color::DarkGray)));
    } else {
        let secondary = app.theme.secondary;
        for t in &entry.tags.principal {
            let text = format!(" {}:{} ", t.prefix(), t.value());
            tag_spans.push(Span::styled(
                text,
                Style::default().bg(secondary).fg(Color::Black),
            ));
            tag_spans.push(Span::raw(" "));
        }
        for ft in &entry.tags.free {
            let text = format!(" #{ft} ");
            tag_spans.push(Span::styled(
                text,
                Style::default().bg(Color::DarkGray).fg(Color::White),
            ));
            tag_spans.push(Span::raw(" "));
        }
    }

    let lines = vec![
        Line::from(vec![
            Span::raw("  "),
            Span::styled(glyph, Style::default().fg(glyph_color)),
            Span::raw(" "),
            Span::styled(
                badge,
                Style::default()
                    .fg(badge_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {proj} · {id_short} · created {created_ago} · modified {modified_ago}"),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Body: ", Style::default().fg(Color::DarkGray)),
            Span::raw(body_preview),
        ]),
        Line::from(tag_spans),
        Line::from(Span::styled(hint, Style::default().fg(Color::DarkGray))),
    ];

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_footer(app: &App, f: &mut Frame, area: Rect) {
    match app.mode {
        Mode::Command | Mode::TagFilter => {
            let text = match app.mode {
                Mode::Command => format!(" :{}_", app.command),
                Mode::TagFilter => format!(" #{}_", app.tag_filter),
                _ => unreachable!(),
            };
            f.render_widget(
                Paragraph::new(text).style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                area,
            );
            return;
        }
        Mode::GlobalFilter => {
            let text = format!("  *\"{}_\"", app.global_filter);
            f.render_widget(
                Paragraph::new(text).style(Style::default().fg(Color::Yellow).bg(Color::Black)),
                area,
            );
            return;
        }
        _ => {}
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

    let text = match app.panel_focus {
        PanelFocus::Left => " j/k  Tab/] tabs  / search  * global  ^h/l panel  ? help  :q quit",
        PanelFocus::Today => {
            " j/k  d done  c cancel  b block  s status  w when  ^h left  ^j activity  Esc back"
        }
        PanelFocus::Activity => " j/k scroll  ^k today  ^h left  Esc back  :q quit",
        PanelFocus::Pool => {
            " j/k  a assign  ^l week  <H prev week  >L next week  Esc inspector  ? help"
        }
        PanelFocus::WeekGrid => {
            " h/l day  j/k task  ^h pool  <H prev week  >L next week  Esc inspector  ? help"
        }
    };

    f.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::Black).bg(app.theme.accent)),
        area,
    );
}

fn render_assign_overlay(app: &mut App, f: &mut Frame, area: Rect) {
    use crate::tui::panels::week::{current_week_dates, date_label};
    use crate::tui::utils::centered_rect;

    let popup = centered_rect(60, 9, area);
    f.render_widget(Clear, popup);

    let dates = current_week_dates(app.week.week_offset);
    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            "  Assign to day:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];

    let mut day_spans: Vec<Span> = vec![Span::raw("  ")];
    for (i, date) in dates.iter().enumerate() {
        let label = date_label(date);
        let style = if i == app.assign_day_cursor {
            Style::default()
                .fg(Color::Black)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.accent)
        };
        day_spans.push(Span::styled(format!(" [{label}] "), style));
    }
    lines.push(Line::from(day_spans));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  [h/l] navigate  [Enter] confirm  [Esc] cancel",
        Style::default().fg(Color::DarkGray),
    )));

    let paragraph = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.accent))
                .title(" Assign Task "),
        )
        .style(Style::default().bg(Color::Black));
    f.render_widget(paragraph, popup);
}
