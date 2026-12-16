pub mod detail;
pub mod help;
pub mod link;
pub mod review;

use crate::tui::app::App;
use ratatui::{Frame, layout::Rect};

/// Contract every overlay must satisfy.
pub trait Overlay {
    fn render(app: &mut App, f: &mut Frame, area: Rect);
}
