//! TUI entry point — terminal lifecycle, panic hook, event loop.

pub mod app;
pub mod effects;
mod event_loop;
pub mod input;
pub mod keybinds;
pub mod layout;
pub mod overlays;
pub mod panels;
pub mod theme;
pub mod utils;

use crate::config::TuiConfig;
use braint_api::BraintClient;
use crossterm::{
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use std::io;

pub use app::App;
pub use event_loop::apply_ws_event;

pub async fn run(client: BraintClient, tui_cfg: TuiConfig) -> crate::error::Result<()> {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stderr(), LeaveAlternateScreen);
        original_hook(info);
    }));

    enable_raw_mode().map_err(crate::error::CliError::Io)?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).map_err(crate::error::CliError::Io)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal =
        Terminal::new(backend).map_err(|e| crate::error::CliError::Daemon(e.to_string()))?;

    let result = event_loop::run(&mut terminal, client, tui_cfg).await;

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    terminal.show_cursor().ok();

    result
}
