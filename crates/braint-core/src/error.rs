use thiserror::Error;

/// Errors returned by `braint-core` pure domain operations.
#[derive(Error, Debug, PartialEq, Eq)]
pub enum CoreError {
    #[error("parse error: {0}")]
    Parse(String),
    #[error("unknown verb: {0}")]
    Verb(String),
    #[error("malformed tag: {0}")]
    MalformedTag(String),
    #[error(
        "remote clock physical ms {remote_ms} exceeds local ms {local_ms} by more than max drift {max_drift_ms}ms"
    )]
    ClockDrift {
        remote_ms: u64,
        local_ms: u64,
        max_drift_ms: u64,
    },
    #[error("merge error: {0}")]
    Merge(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
