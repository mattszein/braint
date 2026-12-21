//! Typed async HTTP and reconnecting WebSocket client for `braintd`.

use crate::error::{ApiError, Result};
use braint_proto::{
    ActivityRecord, ApiErrorResponse, CreateEntryRequest, CreateLinkRequest,
    DeleteDocumentResponse, DeleteEntryResponse, DocumentContentResponse, DocumentRef, Entry,
    EntryLink, HealthResponse, IngestOutcome, IngestTextRequest, ListActivityQuery,
    ListDocumentsQuery, SaveDocumentRequest, SearchQuery, SearchResponse, SyncNowResponse,
    SyncStatusResponse, TagPatchRequest, UnlinkResponse, UpdateEntryRequest, WsEvent,
};
use futures::{SinkExt, StreamExt};
use reqwest::{Method, RequestBuilder, header};
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

/// Receiver of live [`WsEvent`]s streamed over `/api/v1/events`.
pub type EventStream = mpsc::Receiver<WsEvent>;

/// Item emitted by [`BraintClient::subscribe_events_with_status`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsStreamItem {
    /// WebSocket connected (`reconnected == false` on initial connect, `true` after a disconnect).
    Connected { reconnected: bool },
    /// WebSocket disconnected or failed to connect; automatic reconnect is underway.
    Disconnected,
    /// Live domain event pushed by `braintd`.
    Event(WsEvent),
}

/// Receiver of [`WsStreamItem`]s including connection lifecycle transitions.
pub type StatusEventStream = mpsc::Receiver<WsStreamItem>;

/// Typed async HTTP/WebSocket client for talking to `braintd`.
#[derive(Debug, Clone)]
pub struct BraintClient {
    http: reqwest::Client,
    base_url: String,
    auth_token: Option<String>,
    actor: String,
}

impl BraintClient {
    /// Create a new client targeting `base_url` (e.g. `http://127.0.0.1:7432`).
    pub fn new(base_url: impl Into<String>) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        let http = if is_loopback_url(&base_url) {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        } else {
            reqwest::Client::new()
        };
        Self {
            http,
            base_url,
            auth_token: None,
            actor: "api".to_string(),
        }
    }

    /// Attach a bearer token for authenticating against non-loopback or token-protected daemons.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        let t = token.into();
        self.auth_token = if t.trim().is_empty() { None } else { Some(t) };
        self
    }

    /// Set the optional `X-Braint-Actor` identity attached to mutations (e.g. `"cli"`, `"tui"`).
    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        let a = actor.into();
        if !a.trim().is_empty() {
            self.actor = a;
        }
        self
    }

    /// Normalized daemon base URL (without trailing slash).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn prepare(&self, method: Method, path: &str) -> RequestBuilder {
        let mut req = self
            .http
            .request(method, self.url(path))
            .header("X-Braint-Actor", &self.actor);
        if let Some(ref token) = self.auth_token {
            req = req.bearer_auth(token);
        }
        req
    }

    async fn send_json<Resp: DeserializeOwned>(&self, req: RequestBuilder) -> Result<Resp> {
        let resp = req.send().await?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp.json::<Resp>().await?);
        }

        let status_code = status.as_u16();
        let body_text = resp.text().await.unwrap_or_default();
        if let Ok(api_err) = serde_json::from_str::<ApiErrorResponse>(&body_text) {
            return Err(ApiError::Api {
                status: status_code,
                code: api_err.code,
                message: api_err.message,
            });
        }

        Err(ApiError::Api {
            status: status_code,
            code: status
                .canonical_reason()
                .unwrap_or("http_error")
                .to_ascii_lowercase()
                .replace(' ', "_"),
            message: if body_text.is_empty() {
                status.to_string()
            } else {
                body_text
            },
        })
    }

    /// `GET /health`
    pub async fn health(&self) -> Result<HealthResponse> {
        self.send_json(self.prepare(Method::GET, "/health")).await
    }

    /// `POST /api/v1/entries`
    pub async fn create_entry(&self, req: &CreateEntryRequest) -> Result<Entry> {
        self.send_json(self.prepare(Method::POST, "/api/v1/entries").json(req))
            .await
    }

    /// `GET /api/v1/entries/{id}` (accepts full UUID or unique short hex prefix)
    pub async fn get_entry(&self, id_or_prefix: &str) -> Result<Entry> {
        self.send_json(self.prepare(Method::GET, &format!("/api/v1/entries/{id_or_prefix}")))
            .await
    }

    /// `GET /api/v1/entries`
    pub async fn list_entries(&self, query: &SearchQuery) -> Result<Vec<Entry>> {
        let params = search_query_params(query);
        self.send_json(self.prepare(Method::GET, "/api/v1/entries").query(&params))
            .await
    }

    /// `PATCH /api/v1/entries/{id}`
    pub async fn update_entry(
        &self,
        id_or_prefix: &str,
        patch: &UpdateEntryRequest,
    ) -> Result<Entry> {
        self.send_json(
            self.prepare(Method::PATCH, &format!("/api/v1/entries/{id_or_prefix}"))
                .json(patch),
        )
        .await
    }

    /// `PATCH /api/v1/entries/{id}/tags`
    pub async fn patch_tags(&self, id_or_prefix: &str, patch: &TagPatchRequest) -> Result<Entry> {
        self.send_json(
            self.prepare(
                Method::PATCH,
                &format!("/api/v1/entries/{id_or_prefix}/tags"),
            )
            .json(patch),
        )
        .await
    }

    /// `DELETE /api/v1/entries/{id}`
    pub async fn delete_entry(&self, id_or_prefix: &str) -> Result<DeleteEntryResponse> {
        self.send_json(self.prepare(Method::DELETE, &format!("/api/v1/entries/{id_or_prefix}")))
            .await
    }

    /// `GET /api/v1/entries/{id}/links`
    pub async fn list_links(&self, id_or_prefix: &str) -> Result<Vec<EntryLink>> {
        self.send_json(self.prepare(
            Method::GET,
            &format!("/api/v1/entries/{id_or_prefix}/links"),
        ))
        .await
    }

    /// `POST /api/v1/links`
    pub async fn add_link(&self, req: &CreateLinkRequest) -> Result<EntryLink> {
        self.send_json(self.prepare(Method::POST, "/api/v1/links").json(req))
            .await
    }

    /// `DELETE /api/v1/links`
    pub async fn remove_link(&self, req: &CreateLinkRequest) -> Result<UnlinkResponse> {
        self.send_json(self.prepare(Method::DELETE, "/api/v1/links").json(req))
            .await
    }

    /// `POST /api/v1/documents`
    pub async fn save_document(&self, req: &SaveDocumentRequest) -> Result<DocumentRef> {
        self.send_json(self.prepare(Method::POST, "/api/v1/documents").json(req))
            .await
    }

    /// `GET /api/v1/documents/{id}` (accepts full UUID or unique short hex prefix)
    pub async fn get_document(&self, id_or_prefix: &str) -> Result<DocumentRef> {
        self.send_json(self.prepare(Method::GET, &format!("/api/v1/documents/{id_or_prefix}")))
            .await
    }

    /// `GET /api/v1/documents/{id}/content`
    pub async fn get_document_content(
        &self,
        id_or_prefix: &str,
    ) -> Result<DocumentContentResponse> {
        self.send_json(self.prepare(
            Method::GET,
            &format!("/api/v1/documents/{id_or_prefix}/content"),
        ))
        .await
    }

    /// `GET /api/v1/documents`
    pub async fn list_documents(&self, query: &ListDocumentsQuery) -> Result<Vec<DocumentRef>> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(ref provider) = query.provider {
            params.push(("provider", provider.clone()));
        }
        if let Some(ref project) = query.project {
            params.push(("project", project.clone()));
        }
        if let Some(ref q) = query.q {
            params.push(("q", q.clone()));
        }
        self.send_json(
            self.prepare(Method::GET, "/api/v1/documents")
                .query(&params),
        )
        .await
    }

    /// `DELETE /api/v1/documents/{id}`
    pub async fn delete_document(&self, id_or_prefix: &str) -> Result<DeleteDocumentResponse> {
        self.send_json(self.prepare(Method::DELETE, &format!("/api/v1/documents/{id_or_prefix}")))
            .await
    }

    /// `GET /api/v1/documents/{id}/links`
    pub async fn list_document_links(&self, id_or_prefix: &str) -> Result<Vec<EntryLink>> {
        self.send_json(self.prepare(
            Method::GET,
            &format!("/api/v1/documents/{id_or_prefix}/links"),
        ))
        .await
    }

    /// `POST /api/v1/ingest`
    pub async fn ingest(&self, req: &IngestTextRequest) -> Result<IngestOutcome> {
        self.send_json(self.prepare(Method::POST, "/api/v1/ingest").json(req))
            .await
    }

    /// `GET /api/v1/search`
    pub async fn search(&self, query: &SearchQuery) -> Result<SearchResponse> {
        let params = search_query_params(query);
        self.send_json(self.prepare(Method::GET, "/api/v1/search").query(&params))
            .await
    }

    /// `GET /api/v1/activity`
    pub async fn list_activity(&self, query: &ListActivityQuery) -> Result<Vec<ActivityRecord>> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(limit) = query.limit {
            params.push(("limit", limit.to_string()));
        }
        if let Some(before) = query.before_seq {
            params.push(("before_seq", before.to_string()));
        }
        self.send_json(self.prepare(Method::GET, "/api/v1/activity").query(&params))
            .await
    }

    /// `GET /api/v1/sync/status`
    pub async fn sync_status(&self) -> Result<SyncStatusResponse> {
        self.send_json(self.prepare(Method::GET, "/api/v1/sync/status"))
            .await
    }

    /// `POST /api/v1/sync/now`
    pub async fn sync_now(&self) -> Result<SyncNowResponse> {
        self.send_json(self.prepare(Method::POST, "/api/v1/sync/now"))
            .await
    }

    /// Open a reconnecting WebSocket subscription to `/api/v1/events`.
    ///
    /// Returns a bounded [`EventStream`] receiver. The background task automatically
    /// reconnects with exponential backoff (`500ms` → `10s`) and stops when the receiver is dropped.
    pub fn subscribe_events(&self) -> Result<EventStream> {
        let mut status_rx = self.subscribe_events_with_status()?;
        let (tx, rx) = mpsc::channel(256);

        tokio::spawn(async move {
            while let Some(item) = status_rx.recv().await {
                if let WsStreamItem::Event(event) = item
                    && tx.send(event).await.is_err()
                {
                    break;
                }
            }
        });

        Ok(rx)
    }

    /// Open a reconnecting WebSocket subscription to `/api/v1/events` that also reports
    /// [`WsStreamItem::Connected`] and [`WsStreamItem::Disconnected`] lifecycle transitions.
    pub fn subscribe_events_with_status(&self) -> Result<StatusEventStream> {
        let ws_url = build_ws_url(&self.base_url)?;
        let token = self.auth_token.clone();
        let (tx, rx) = mpsc::channel(256);

        tokio::spawn(async move {
            const BACKOFF_MS: &[u64] = &[500, 1_000, 2_000, 5_000, 10_000];
            let mut backoff_idx = 0usize;
            let mut ever_connected = false;
            let mut announced_disconnected = false;

            loop {
                if tx.is_closed() {
                    break;
                }

                let mut req = match ws_url.as_str().into_client_request() {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!("invalid ws request {ws_url}: {e}");
                        break;
                    }
                };
                if let Some(ref tok) = token
                    && let Ok(val) = header::HeaderValue::from_str(&format!("Bearer {tok}"))
                {
                    req.headers_mut().insert(header::AUTHORIZATION, val);
                }

                match connect_async(req).await {
                    Ok((ws_stream, _)) => {
                        backoff_idx = 0;
                        announced_disconnected = false;
                        let reconnected = ever_connected;
                        ever_connected = true;

                        if tx
                            .send(WsStreamItem::Connected { reconnected })
                            .await
                            .is_err()
                        {
                            return;
                        }

                        let (mut ws_sink, mut ws_read) = ws_stream.split();
                        let mut keepalive = tokio::time::interval(Duration::from_secs(15));
                        // Consume the immediate first tick.
                        keepalive.tick().await;

                        loop {
                            tokio::select! {
                                _ = tx.closed() => return,
                                _ = keepalive.tick() => {
                                    if ws_sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                                        break;
                                    }
                                }
                                msg = ws_read.next() => {
                                    match msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            match serde_json::from_str::<WsEvent>(&txt) {
                                                Ok(event) => {
                                                    if tx.send(WsStreamItem::Event(event)).await.is_err() {
                                                        return;
                                                    }
                                                }
                                                Err(e) => {
                                                    tracing::debug!("ignoring unparsed WsEvent: {e}");
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Close(_))) | None => break,
                                        Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                                        Some(Ok(Message::Binary(bin))) => {
                                            if let Ok(event) = serde_json::from_slice::<WsEvent>(&bin)
                                                && tx.send(WsStreamItem::Event(event)).await.is_err()
                                            {
                                                return;
                                            }
                                        }
                                        Some(Err(e)) => {
                                            tracing::debug!("websocket read error: {e}");
                                            break;
                                        }
                                    }
                                }
                            }
                        }

                        if !tx.is_closed() {
                            announced_disconnected = true;
                            if tx.send(WsStreamItem::Disconnected).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::debug!("websocket connect failed ({ws_url}): {e}");
                        if !announced_disconnected && !tx.is_closed() {
                            announced_disconnected = true;
                            if tx.send(WsStreamItem::Disconnected).await.is_err() {
                                return;
                            }
                        }
                    }
                }

                if tx.is_closed() {
                    break;
                }

                let delay_ms = BACKOFF_MS[backoff_idx.min(BACKOFF_MS.len() - 1)];
                backoff_idx = (backoff_idx + 1).min(BACKOFF_MS.len() - 1);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                    _ = tx.closed() => break,
                }
            }
        });

        Ok(rx)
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

fn build_ws_url(base_url: &str) -> Result<String> {
    let trimmed = base_url.trim_end_matches('/');
    if let Some(rest) = trimmed.strip_prefix("https://") {
        Ok(format!("wss://{rest}/api/v1/events"))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        Ok(format!("ws://{rest}/api/v1/events"))
    } else if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        Ok(format!("{trimmed}/api/v1/events"))
    } else {
        Err(ApiError::InvalidUrl(format!(
            "unsupported base URL scheme: '{base_url}'"
        )))
    }
}

fn search_query_params(query: &SearchQuery) -> Vec<(&'static str, String)> {
    let mut params = Vec::new();
    if let Some(ref q) = query.q {
        params.push(("q", q.clone()));
    }
    if let Some(kind) = query.kind {
        params.push(("kind", kind.as_str().to_string()));
    }
    if let Some(ref project) = query.project {
        params.push(("project", project.clone()));
    }
    if let Some(status) = query.status {
        params.push(("status", status.as_str().to_string()));
    }
    if !query.tags.is_empty() {
        params.push(("tags", query.tags.join(",")));
    }
    if query.untriaged {
        params.push(("untriaged", "true".to_string()));
    }
    if let Some(ref when) = query.when {
        params.push(("when", when.clone()));
    }
    if let Some(since_hlc) = query.since_hlc {
        params.push(("since_hlc", since_hlc.as_u64().to_string()));
    }
    if let Some(limit) = query.limit {
        params.push(("limit", limit.to_string()));
    }
    params
}

/// Optional serialize-only helper used to keep lints happy if needed.
#[allow(dead_code)]
fn _assert_send_sync<T: Send + Sync>() {}
#[allow(dead_code)]
fn _check_client_send_sync() {
    _assert_send_sync::<BraintClient>();
}
#[allow(dead_code)]
fn _check_serializable<T: Serialize>() {}
