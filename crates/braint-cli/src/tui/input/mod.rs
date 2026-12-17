//! Top-level key event dispatcher — routes exclusively to active overlay, footer prompt, or normal mode.

pub mod normal;
pub mod overlay;

use crate::tui::app::{App, FooterMode};
use braint_api::BraintClient;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Returns `true` if the application should exit.
pub async fn handle(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    // Allow Ctrl+C to exit cleanly from anywhere.
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
        return Ok(true);
    }

    // 1. Exclusive modal overlay takes full priority.
    if app.active_overlay.is_some() {
        overlay::handle(app, key, client).await;
        return Ok(false);
    }

    // 2. Footer input bars (command `:`, search `/`, tag filter `#`).
    if app.footer_mode != FooterMode::Normal {
        return normal::handle_footer_input(app, key, client).await;
    }

    // 3. Normal workspace navigation & actions.
    normal::handle(app, key, client).await
}
