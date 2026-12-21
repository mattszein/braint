//! braint-sync — peer watermarks, push/pull op exchange, and hybrid multi-device sync engine.

pub mod config;
pub mod engine;
pub mod error;
pub mod protocol;
pub mod transport;

pub use config::{PeerConfig, SyncConfig, sort_peers_by_priority};
pub use engine::{SyncEngine, SyncEngineEvent};
pub use error::{Result, SyncError};
pub use protocol::{
    DEFAULT_MAX_BATCH_OPS, ExchangeSummary, handle_exchange, sync_once_with_transport,
};
pub use transport::{HttpSyncTransport, SyncTransport, build_sync_ws_url};
