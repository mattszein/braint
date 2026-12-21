//! Axum HTTP/WebSocket route handlers & embedded `/mcp` mount for `braintd`.

use crate::docs::service as doc_service;
use crate::handler;
use crate::mcp::BraintMcpServer;
use crate::server::{auth::require_bearer_auth, error::ApiError, state::DaemonState};
use crate::sync as sync_routes;
use axum::{
    Json, Router,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use base64::Engine as _;
use braint_proto::{
    ActivityRecord, CreateEntryRequest, CreateLinkRequest, DeleteDocumentResponse,
    DeleteEntryResponse, DocumentContentResponse, DocumentRef, EntityId, Entry, EntryKind,
    EntryLink, HealthResponse, Hlc, IngestOutcome, IngestTextRequest, ListActivityQuery,
    ListDocumentsQuery, SaveDocumentRequest, SearchQuery, SearchResponse, TagPatchRequest,
    TaskStatus, UnlinkResponse, UpdateEntryRequest, VERSION, WsEvent,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

/// Query struct accepted by `GET /api/v1/entries` and `GET /api/v1/search`.
#[derive(Debug, Default, Deserialize)]
pub struct SearchQueryParams {
    pub q: Option<String>,
    pub kind: Option<String>,
    pub project: Option<String>,
    pub status: Option<String>,
    pub tags: Option<String>,
    pub untriaged: Option<bool>,
    pub when: Option<String>,
    pub since_hlc: Option<u64>,
    pub limit: Option<usize>,
}

impl TryFrom<SearchQueryParams> for SearchQuery {
    type Error = ApiError;

    fn try_from(params: SearchQueryParams) -> Result<Self, Self::Error> {
        let kind = match params.kind {
            Some(ref k) if !k.trim().is_empty() => Some(
                k.parse::<EntryKind>()
                    .map_err(|e| ApiError::bad_request(e.to_string()))?,
            ),
            _ => None,
        };
        let status = match params.status {
            Some(ref s) if !s.trim().is_empty() => Some(
                s.parse::<TaskStatus>()
                    .map_err(|e| ApiError::bad_request(e.to_string()))?,
            ),
            _ => None,
        };
        let tags = params
            .tags
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        Ok(Self {
            q: params.q.filter(|s| !s.trim().is_empty()),
            kind,
            project: params.project.filter(|s| !s.trim().is_empty()),
            status,
            tags,
            untriaged: params.untriaged.unwrap_or(false),
            when: params.when.filter(|s| !s.trim().is_empty()),
            since_hlc: params.since_hlc.map(Hlc),
            limit: params.limit,
        })
    }
}

fn actor_from_headers(headers: &HeaderMap) -> String {
    headers
        .get("X-Braint-Actor")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("api")
        .to_string()
}

/// Build the complete `axum::Router` for `braintd`.
pub fn build_router(state: DaemonState) -> Router {
    build_router_with_shutdown(state).0
}

/// Build the router alongside a graceful-shutdown callback for active MCP Streamable HTTP sessions.
pub fn build_router_with_shutdown(state: DaemonState) -> (Router, impl FnOnce() + Send + 'static) {
    let auth_layer = middleware::from_fn_with_state(state.clone(), require_bearer_auth);

    let api_v1 = Router::new()
        .route("/entries", get(list_entries).post(create_entry))
        .route(
            "/entries/{id}",
            get(get_entry).patch(update_entry).delete(delete_entry),
        )
        .route("/entries/{id}/tags", patch(patch_tags))
        .route("/entries/{id}/links", get(list_links))
        .route("/links", post(add_link).delete(remove_link))
        .route("/documents", get(list_documents).post(save_document))
        .route("/documents/{id}", get(get_document).delete(delete_document))
        .route("/documents/{id}/content", get(get_document_content))
        .route("/documents/{id}/raw", get(get_document_raw))
        .route("/documents/{id}/links", get(list_document_links))
        .route("/ingest", post(ingest))
        .route("/search", get(search))
        .route("/activity", get(list_activity))
        .route("/events", get(ws_events))
        .route("/sync/status", get(sync_routes::get_sync_status))
        .route("/sync/now", post(sync_routes::trigger_sync_now))
        .layer(auth_layer.clone());

    let sync_v1 = Router::new()
        .route("/exchange", post(sync_routes::sync_exchange))
        .route("/stream", get(sync_routes::sync_stream))
        .layer(auth_layer.clone());

    let mut mcp_cfg = StreamableHttpServerConfig::default();
    if !state.config.bind.ip().is_loopback() {
        let mut hosts = vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
            state.config.bind.ip().to_string(),
        ];
        hosts.dedup();
        mcp_cfg = mcp_cfg.with_allowed_hosts(hosts);
    }
    let mcp_cancel = mcp_cfg.cancellation_token.clone();

    let mcp_state = state.clone();
    let mcp_service = StreamableHttpService::new(
        move || Ok(BraintMcpServer::new(mcp_state.clone())),
        Arc::new(LocalSessionManager::default()),
        mcp_cfg,
    );
    let mcp_router = Router::new()
        .fallback_service(mcp_service)
        .layer(auth_layer);

    let router = Router::new()
        .route("/health", get(health))
        .nest("/api/v1", api_v1)
        .nest("/sync/v1", sync_v1)
        .nest("/mcp", mcp_router)
        .with_state(state);

    (router, move || mcp_cancel.cancel())
}

async fn health(State(state): State<DaemonState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: VERSION.to_string(),
        device_id: state.device_id,
    })
}

async fn list_entries(
    State(state): State<DaemonState>,
    Query(params): Query<SearchQueryParams>,
) -> Result<Json<Vec<Entry>>, ApiError> {
    let query: SearchQuery = params.try_into()?;
    let entries = state.storage.list_entries(&query)?;
    Ok(Json(entries))
}

async fn create_entry(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<CreateEntryRequest>,
) -> Result<(StatusCode, Json<Entry>), ApiError> {
    if req.title.trim().is_empty() {
        return Err(ApiError::bad_request("entry title must not be empty"));
    }
    let actor = actor_from_headers(&headers);
    let entry = state.storage.create_entry(&actor, req).await?;
    state.publish(WsEvent::EntryCreated {
        entry: entry.clone(),
    });
    state.publish_latest_activity();
    Ok((StatusCode::CREATED, Json(entry)))
}

async fn get_entry(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<Entry>, ApiError> {
    let id = state.resolve_entry_id(&id_or_prefix)?;
    let entry = state
        .storage
        .get_entry(id)?
        .ok_or_else(|| ApiError::not_found(format!("entry '{id_or_prefix}' not found")))?;
    Ok(Json(entry))
}

async fn update_entry(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Path(id_or_prefix): Path<String>,
    Json(patch): Json<UpdateEntryRequest>,
) -> Result<Json<Entry>, ApiError> {
    let id = state.resolve_entry_id(&id_or_prefix)?;
    let actor = actor_from_headers(&headers);
    let entry = state.storage.update_entry(&actor, id, patch).await?;
    state.publish(WsEvent::EntryUpdated {
        entry: entry.clone(),
    });
    state.publish_latest_activity();
    Ok(Json(entry))
}

async fn patch_tags(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Path(id_or_prefix): Path<String>,
    Json(patch): Json<TagPatchRequest>,
) -> Result<Json<Entry>, ApiError> {
    let id = state.resolve_entry_id(&id_or_prefix)?;
    let actor = actor_from_headers(&headers);
    let entry = state.storage.patch_tags(&actor, id, patch).await?;
    state.publish(WsEvent::EntryUpdated {
        entry: entry.clone(),
    });
    state.publish_latest_activity();
    Ok(Json(entry))
}

async fn delete_entry(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<DeleteEntryResponse>, ApiError> {
    let id = state.resolve_entry_id(&id_or_prefix)?;
    let actor = actor_from_headers(&headers);
    let deleted_at = state.storage.delete_entry(&actor, id).await?;
    state.publish(WsEvent::EntryDeleted { id, deleted_at });
    state.publish_latest_activity();
    Ok(Json(DeleteEntryResponse { id, deleted_at }))
}

async fn list_links(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<Vec<EntryLink>>, ApiError> {
    let id = state.resolve_entry_id(&id_or_prefix)?;
    let links = state.storage.list_links(EntityId::from(id))?;
    Ok(Json(links))
}

async fn add_link(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<CreateLinkRequest>,
) -> Result<(StatusCode, Json<EntryLink>), ApiError> {
    let actor = actor_from_headers(&headers);
    let link = state
        .storage
        .add_link(&actor, req.from, req.to, req.direction)
        .await?;
    state.publish(WsEvent::LinkAdded { link: link.clone() });
    state.publish_latest_activity();
    Ok((StatusCode::CREATED, Json(link)))
}

async fn remove_link(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<CreateLinkRequest>,
) -> Result<Json<UnlinkResponse>, ApiError> {
    let actor = actor_from_headers(&headers);
    let removed = state
        .storage
        .remove_link(&actor, req.from, req.to, req.direction)
        .await?;
    if removed {
        let (link_type, swap) = req.direction.to_canonical();
        let (from, to) = if swap {
            (req.to, req.from)
        } else {
            (req.from, req.to)
        };
        state.publish(WsEvent::LinkRemoved {
            link: EntryLink {
                from,
                to,
                link_type,
                added_hlc: Hlc::default(),
                removed_hlc: None,
            },
        });
        state.publish_latest_activity();
    }
    Ok(Json(UnlinkResponse { removed }))
}

// ── Document Routes ─────────────────────────────────────────────────────────

async fn list_documents(
    State(state): State<DaemonState>,
    Query(query): Query<ListDocumentsQuery>,
) -> Result<Json<Vec<DocumentRef>>, ApiError> {
    let docs = doc_service::list_documents(&state, &query)?;
    Ok(Json(docs))
}

async fn save_document(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<SaveDocumentRequest>,
) -> Result<(StatusCode, Json<DocumentRef>), ApiError> {
    let actor = actor_from_headers(&headers);
    let saved = doc_service::save_document(&state, &actor, req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn get_document(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<DocumentRef>, ApiError> {
    let id = state.resolve_doc_ref_id(&id_or_prefix)?;
    let doc = state
        .storage
        .get_doc_ref(id)?
        .ok_or_else(|| ApiError::not_found(format!("document '{id_or_prefix}' not found")))?;
    Ok(Json(doc))
}

async fn get_document_content(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<DocumentContentResponse>, ApiError> {
    let (doc, bytes) = doc_service::read_document(&state, &id_or_prefix).await?;
    let content_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Json(DocumentContentResponse {
        doc,
        content_base64,
    }))
}

async fn get_document_raw(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Response, ApiError> {
    let (doc, bytes) = doc_service::read_document(&state, &id_or_prefix).await?;
    Ok(([(header::CONTENT_TYPE, doc.mime_type)], bytes).into_response())
}

async fn delete_document(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<DeleteDocumentResponse>, ApiError> {
    let actor = actor_from_headers(&headers);
    let resp = doc_service::delete_document(&state, &actor, &id_or_prefix).await?;
    Ok(Json(resp))
}

async fn list_document_links(
    State(state): State<DaemonState>,
    Path(id_or_prefix): Path<String>,
) -> Result<Json<Vec<EntryLink>>, ApiError> {
    let id = state.resolve_doc_ref_id(&id_or_prefix)?;
    let links = state.storage.list_links(EntityId::from(id))?;
    Ok(Json(links))
}

// ── Ingest, Search, Activity & WebSocket ────────────────────────────────────

async fn ingest(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<IngestTextRequest>,
) -> Result<Json<IngestOutcome>, ApiError> {
    let actor = actor_from_headers(&headers);
    let outcome = handler::ingest::handle(&state, &actor, req).await?;
    Ok(Json(outcome))
}

async fn search(
    State(state): State<DaemonState>,
    Query(params): Query<SearchQueryParams>,
) -> Result<Json<SearchResponse>, ApiError> {
    let query: SearchQuery = params.try_into()?;
    let entries = state.storage.list_entries(&query)?;
    let documents = doc_service::list_documents(
        &state,
        &ListDocumentsQuery {
            provider: None,
            project: query.project.clone(),
            q: query.q.clone(),
        },
    )?;
    Ok(Json(SearchResponse { entries, documents }))
}

async fn list_activity(
    State(state): State<DaemonState>,
    Query(query): Query<ListActivityQuery>,
) -> Result<Json<Vec<ActivityRecord>>, ApiError> {
    let limit = query.limit.unwrap_or(50).min(500);
    let rows = state.storage.list_activity(limit, query.before_seq)?;
    Ok(Json(rows))
}

async fn ws_events(ws: WebSocketUpgrade, State(state): State<DaemonState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(mut socket: WebSocket, state: DaemonState) {
    let mut rx = state.events_tx.subscribe();

    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(event) => {
                        match serde_json::to_string(&event) {
                            Ok(json) => {
                                if socket.send(Message::Text(json.into())).await.is_err() {
                                    break;
                                }
                            }
                            Err(e) => {
                                tracing::warn!("failed to serialize WsEvent: {e}");
                            }
                        }
                    }
                    Err(RecvError::Lagged(skipped)) => {
                        tracing::warn!("ws subscriber lagged, skipped {skipped} events");
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}
