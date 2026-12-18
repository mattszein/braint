//! Transport abstraction and default `reqwest` + WebSocket peer transport.

use crate::error::{Result, SyncError};
use async_trait::async_trait;
use braint_proto::{ApiErrorResponse, SyncExchangeRequest, SyncExchangeResponse};
use std::time::Duration;

/// Abstract peer-to-peer batch exchange transport (enables deterministic in-memory simulation).
#[async_trait]
pub trait SyncTransport: Send + Sync {
    async fn exchange(&self, req: SyncExchangeRequest) -> Result<SyncExchangeResponse>;
}

/// HTTP transport targeting `POST {base_url}/sync/v1/exchange`.
#[derive(Debug, Clone)]
pub struct HttpSyncTransport {
    http: reqwest::Client,
    base_url: String,
    auth_token: Option<String>,
}

impl HttpSyncTransport {
    pub fn new(base_url: impl Into<String>, auth_token: Option<String>) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(15));
        if is_loopback_url(&base_url) {
            builder = builder.no_proxy();
        }
        let http = builder.build().unwrap_or_else(|_| reqwest::Client::new());
        let auth_token = auth_token.filter(|t| !t.trim().is_empty());
        Self {
            http,
            base_url,
            auth_token,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn auth_token(&self) -> Option<&str> {
        self.auth_token.as_deref()
    }
}

#[async_trait]
impl SyncTransport for HttpSyncTransport {
    async fn exchange(&self, req: SyncExchangeRequest) -> Result<SyncExchangeResponse> {
        let url = format!("{}/sync/v1/exchange", self.base_url);
        let mut http_req = self.http.post(&url).json(&req);
        if let Some(ref token) = self.auth_token {
            http_req = http_req.bearer_auth(token);
        }
        let resp = http_req.send().await?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp.json::<SyncExchangeResponse>().await?);
        }
        let status_code = status.as_u16();
        let body = resp.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<ApiErrorResponse>(&body)
            .map(|e| format!("{}: {}", e.code, e.message))
            .unwrap_or_else(|_| {
                if body.is_empty() {
                    status.to_string()
                } else {
                    body
                }
            });
        Err(SyncError::RemoteStatus {
            status: status_code,
            message: msg,
        })
    }
}

/// Derive `ws://.../sync/v1/stream` or `wss://.../sync/v1/stream` from an HTTP(S) peer base URL.
pub fn build_sync_ws_url(base_url: &str) -> Result<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Some(rest) = trimmed.strip_prefix("https://") {
        Ok(format!("wss://{rest}/sync/v1/stream"))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        Ok(format!("ws://{rest}/sync/v1/stream"))
    } else if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
        Ok(format!("{trimmed}/sync/v1/stream"))
    } else {
        Err(SyncError::InvalidUrl(
            base_url.to_string(),
            "expected http://, https://, ws://, or wss:// scheme".to_string(),
        ))
    }
}

fn is_loopback_url(base_url: &str) -> bool {
    let without_scheme = base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("https://"))
        .unwrap_or(base_url);
    let authority = without_scheme.split('/').next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}
