pub mod activity;
pub mod pool;
pub mod scratch;
pub mod tasks;
pub mod week;

use crate::tui::theme::Theme;
use ratatui::{Frame, layout::Rect};

/// Read-only context passed to every panel's render fn.
pub struct PanelCtx<'a> {
    pub theme: &'a Theme,
    pub focused: bool,
    /// Active tab index in the left panel (0=all 1=ideas 2=notes 3=tasks 4=week).
    pub inspector_tab: usize,
    pub search_query: &'a str,
    pub tag_filter: &'a str,
    pub global_filter: &'a str,
}

/// Contract every main panel must satisfy.
pub trait Panel {
    fn render(&mut self, f: &mut Frame, area: Rect, ctx: &PanelCtx);
}
