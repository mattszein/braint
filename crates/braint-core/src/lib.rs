//! braint-core — pure domain logic.
//!
//! No SQLite, no sockets, no tokio. Clock, verb parser, CRDT merge, recurrence, and views.

pub mod clock;
pub mod error;
pub mod merge;
pub mod parse;
pub mod recurrence;
pub mod view;

pub use clock::{DEFAULT_MAX_DRIFT_MS, HlcClock};
pub use error::{CoreError, Result};
pub use parse::{
    BuiltinVerb, VerbInvocation, normalize_tag, parse_ingest, parse_shorthand, parse_verb,
};
pub use view::TaskView;
