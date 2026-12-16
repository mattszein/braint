//! Optional bearer-token authentication middleware for `/api/v1/*`.

use crate::server::{error::ApiError, state::DaemonState};
use axum::{
    extract::{Request, State},
    http::header,
    middleware::Next,
    response::Response,
};

/// Constant-time byte comparison to avoid trivial timing side-channels.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_query_token(query: Option<&str>) -> Option<&str> {
    let query = query?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("token=") {
            return Some(val);
        }
    }
    None
}

/// Enforce bearer token authentication when `state.config.auth_token` is configured.
///
/// Accepts `Authorization: Bearer <token>` on all `/api/v1/*` routes, and also
/// `?token=<token>` on `/api/v1/events` WebSocket upgrades.
pub async fn require_bearer_auth(
    State(state): State<DaemonState>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let Some(ref expected) = state.config.auth_token else {
        return Ok(next.run(req).await);
    };

    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.strip_prefix("Bearer ")
                .or_else(|| s.strip_prefix("bearer "))
        });

    let query_tok = if matches!(req.uri().path(), "/events" | "/api/v1/events") {
        extract_query_token(req.uri().query())
    } else {
        None
    };

    let provided = bearer.or(query_tok).unwrap_or("");
    if constant_time_eq(expected.as_bytes(), provided.as_bytes()) {
        Ok(next.run(req).await)
    } else {
        Err(ApiError::unauthorized("missing or invalid bearer token"))
    }
}
