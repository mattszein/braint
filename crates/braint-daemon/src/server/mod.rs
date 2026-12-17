//! Axum HTTP/WebSocket server for `braintd`.

pub mod auth;
pub mod error;
pub mod routes;
pub mod state;

pub use routes::{build_router, build_router_with_shutdown};
pub use state::DaemonState;

use tokio::net::TcpListener;

/// Serve `axum` routes on `listener` until Ctrl-C shutdown signal.
pub async fn run(listener: TcpListener, state: DaemonState) -> anyhow::Result<()> {
    let (router, shutdown_mcp) = build_router_with_shutdown(state);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("shutdown signal received");
            shutdown_mcp();
        })
        .await?;
    Ok(())
}
