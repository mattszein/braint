use crate::tui::App;
use crate::tui::effects::{EffectId, overlay_open_effect};
use crate::tui::utils::centered_rect;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let popup = centered_rect(64, 26, area);
    f.render_widget(Clear, popup);

    if app.pending_effects.contains(&EffectId::HelpOpen) {
        app.pending_effects.retain(|k| *k != EffectId::HelpOpen);
        app.effects
            .add_unique_effect(EffectId::HelpOpen, overlay_open_effect().with_area(popup));
    }

    let help_text = vec![
        Line::from(vec![Span::styled(
            " Keybindings",
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(""),
        Line::from("  j / ↓       navigate down"),
        Line::from("  k / ↑       navigate up"),
        Line::from("  Tab / ]     cycle inspector tabs forward (left panel only)"),
        Line::from("  Shift+Tab / [  cycle inspector tabs backward"),
        Line::from("  Ctrl+h      focus left panel"),
        Line::from("  Ctrl+l      focus Today panel"),
        Line::from("  Ctrl+j      Today → Activity"),
        Line::from("  Ctrl+k      Activity → Today"),
        Line::from("  :           command mode"),
        Line::from("  /           search (filter by body text)"),
        Line::from("  #           tag filter"),
        Line::from("  *           global filter (body substring, all panels)"),
        Line::from("  Enter       open full detail overlay"),
        Line::from("  Esc         back / close"),
        Line::from("  ?           toggle this help"),
        Line::from("  :q          quit"),
        Line::from(""),
        Line::from("  Tasks panel"),
        Line::from("  d  mark done    c  cancel    b  block"),
        Line::from("  s  cycle status filter    w  cycle date filter"),
        Line::from(""),
        Line::from("  Detail overlay"),
        Line::from("  d/c/b  lifecycle   e  edit body   D  delete   L  link"),
        Line::from("  +  add tag   -  remove tags   K  cycle kind   Esc  close"),
        Line::from(""),
        Line::from("  Link overlay"),
        Line::from("  j/k  navigate target   h/l  change type   Enter  confirm   Esc  cancel"),
        Line::from(""),
        Line::from("  Week planner (Shift+W toggle)"),
        Line::from("  ^h  pool  ^l  week grid  j/k  navigate  r  remove from day  Enter  detail"),
        Line::from("  a  open day picker  h/l  pick day  Enter  confirm  Esc  back to inspector"),
        Line::from("  Shift+H  prev week  Shift+L  next week"),
    ];

    let help = Paragraph::new(help_text)
        .block(Block::default().borders(Borders::ALL).title(" Help "))
        .style(Style::default().bg(ratatui::style::Color::Black));
    f.render_widget(help, popup);
}
