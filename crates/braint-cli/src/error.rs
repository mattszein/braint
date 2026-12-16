use thiserror::Error;

/// Structured CLI errors.
#[derive(Error, Debug)]
pub enum CliError {
    /// HTTP/WebSocket error from `braint-api`.
    #[error("{0}")]
    Api(#[from] braint_api::ApiError),

    /// Core domain/parsing error.
    #[error("{0}")]
    Core(#[from] braint_core::CoreError),

    /// Invalid CLI flag, argument, or focus name.
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Daemon / TUI runtime error.
    #[error("daemon error: {0}")]
    Daemon(String),

    /// External `$EDITOR` failed.
    #[error("editor error: {0}")]
    Editor(String),

    /// Local filesystem / stdio I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, CliError>;
