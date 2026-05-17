//! braint-core — pure domain logic.
//!
//! No SQLite, no sockets, no tokio. Parse, validate, filter, clock.

pub mod clock;
pub mod error;
pub mod parse;
pub mod view;

pub use clock::Clock;
pub use error::{CoreError, Result};
pub use parse::{VerbInvocation, is_crud_verb, is_lifecycle_verb, parse_ingest, parse_verb};
pub use view::TaskView;
