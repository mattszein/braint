//! Key handling — dispatches to context-specific submodules.

pub mod edit;
pub mod normal;
pub mod overlay;

use crate::tui::app::{App, Mode};
use braint_api::BraintClient;
use crossterm::event::KeyEvent;

/// Returns `true` if the app should quit.
pub async fn handle(
    app: &mut App,
    key: KeyEvent,
    client: &mut BraintClient,
) -> crate::error::Result<bool> {
    // Priority order mirrors original event_loop::handle_key.
    if app.tag_input.is_some() {
        edit::handle_tag_input(app, key, client).await;
        return Ok(false);
    }
    if app.tag_remove_active {
        edit::handle_tag_remove(app, key, client).await;
        return Ok(false);
    }
    if app.edit_buffer.is_some() {
        edit::handle_edit_buffer(app, key, client).await;
        return Ok(false);
    }
    if app.delete_confirm {
        overlay::handle_delete_confirm(app, key, client).await;
        return Ok(false);
    }
    if app.link_overlay_open {
        overlay::handle_link_overlay(app, key, client).await;
        return Ok(false);
    }
    if app.assign_mode {
        normal::handle_assign_mode(app, key, client).await;
        return Ok(false);
    }
    if app.detail_entry.is_some() {
        overlay::handle_detail(app, key, client).await?;
        return Ok(false);
    }
    if app.review_open {
        overlay::handle_review(app, key, client).await;
        return Ok(false);
    }
    match app.mode {
        Mode::Normal => normal::handle(app, key, client).await,
        Mode::Help => {
            use crossterm::event::KeyCode;
            match key.code {
                KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Esc => {
                    app.mode = Mode::Normal;
                }
                _ => {}
            }
            Ok(false)
        }
        Mode::Command => normal::handle_command(app, key, client).await,
        Mode::Search => {
            normal::handle_search(app, key);
            Ok(false)
        }
        Mode::TagFilter => {
            normal::handle_tag_filter(app, key);
            Ok(false)
        }
        Mode::GlobalFilter => {
            normal::handle_global_filter(app, key);
            Ok(false)
        }
    }
}
