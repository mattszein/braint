//! Structured client errors for `braint-api`.

use thiserror::Error;

/// Errors returned by [`crate::BraintClient`].
#[derive(Error, Debug)]
pub enum ApiError {
    /// Transport / HTTP error from `reqwest`.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// Structured API error returned by `braintd`.
    #[error("API error ({status} {code}): {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },

    /// WebSocket connection or protocol error.
    #[error("WebSocket error: {0}")]
    WebSocket(String),

    /// Invalid base URL or path input.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),

    /// JSON serialization or deserialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience result alias for `braint-api`.
pub type Result<T> = std::result::Result<T, ApiError>;
