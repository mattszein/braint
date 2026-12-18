//! Embedded MCP server (`/mcp`) implemented via `rmcp` Streamable HTTP.

use crate::docs::service as doc_service;
use crate::server::{error::ApiError, state::DaemonState};
use base64::Engine as _;
use braint_core::normalize_tag;
use braint_proto::{
    CreateEntryRequest, EntityId, Entry, EntryKind, LinkDirection, ListDocumentsQuery,
    SaveDocumentRequest, SearchQuery, TagPatchRequest, TaskStatus, UpdateEntryRequest, WsEvent,
};
use directories::ProjectDirs;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde::Deserialize;

fn api_err_to_mcp(err: ApiError) -> McpError {
    match err {
        ApiError::NotFound(m) => McpError::resource_not_found(m, None),
        ApiError::BadRequest(m) => McpError::invalid_params(m, None),
        ApiError::Unauthorized(m) => McpError::invalid_params(m, None),
        ApiError::Internal(m) => McpError::internal_error(m, None),
    }
}

fn json_tool_result<T: serde::Serialize>(val: &T) -> Result<CallToolResult, McpError> {
    let text = serde_json::to_string_pretty(val)
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
    Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
}

fn normalize_tags_with_project(tags: Vec<String>, project: Option<String>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(proj) = project
        && let Some(norm) = normalize_tag(&format!("project:{proj}"))
    {
        out.push(norm);
    }
    for raw in tags {
        if let Some(norm) = normalize_tag(&raw)
            && !out.contains(&norm)
        {
            out.push(norm);
        }
    }
    out
}

fn read_host_focus_project() -> Option<String> {
    let dirs = ProjectDirs::from("", "", "braint")?;
    let path = dirs
        .state_dir()
        .unwrap_or_else(|| dirs.config_dir())
        .join("focus");
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

// ── MCP Tool Parameter Types ────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateIdeaParams {
    #[schemars(description = "Short primary idea line")]
    pub title: String,
    #[schemars(description = "Optional detailed markdown/text body")]
    pub body: Option<String>,
    #[schemars(description = "Optional project name (attaches project:<name> tag)")]
    pub project: Option<String>,
    #[schemars(description = "Optional tags (#tag, when:today, etc.)")]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateTaskParams {
    #[schemars(description = "Short primary task title")]
    pub title: String,
    #[schemars(description = "Optional detailed description")]
    pub body: Option<String>,
    #[schemars(description = "Optional initial status (open|doing|blocked|done|cancelled)")]
    pub status: Option<String>,
    #[schemars(description = "Optional project name (attaches project:<name> tag)")]
    pub project: Option<String>,
    #[schemars(
        description = "Optional tags (when:today, due:YYYY-MM-DD, priority:high, repeat:daily, #tag)"
    )]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateNoteParams {
    #[schemars(description = "Short primary note title")]
    pub title: String,
    #[schemars(description = "Note body text")]
    pub body: Option<String>,
    #[schemars(description = "Optional project name")]
    pub project: Option<String>,
    #[schemars(description = "Optional tags")]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateEntryParams {
    #[schemars(description = "Entry UUID or unique short hex prefix")]
    pub id: String,
    #[schemars(description = "Optional new entry kind (idea|task|note)")]
    pub kind: Option<String>,
    #[schemars(description = "Optional new title")]
    pub title: Option<String>,
    #[schemars(description = "Optional new body")]
    pub body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetStatusParams {
    #[schemars(description = "Task UUID or unique short hex prefix")]
    pub id: String,
    #[schemars(description = "Target status: open | doing | blocked | done | cancelled")]
    pub status: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TagEntryParams {
    #[schemars(description = "Entry UUID or unique short hex prefix")]
    pub id: String,
    #[schemars(description = "Tags to add")]
    pub add: Option<Vec<String>>,
    #[schemars(description = "Tags to remove")]
    pub remove: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LinkEntriesParams {
    #[schemars(description = "Source entry or document UUID / unique hex prefix")]
    pub from: String,
    #[schemars(description = "Target entry or document UUID / unique hex prefix")]
    pub to: String,
    #[schemars(
        description = "Link direction: parent_of | child_of | blocks | blocked_by | relates_to (default: relates_to)"
    )]
    pub direction: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchEntriesParams {
    #[schemars(description = "Full-text FTS5 query string")]
    pub q: Option<String>,
    #[schemars(description = "Filter by kind: idea | task | note")]
    pub kind: Option<String>,
    #[schemars(description = "Filter by project name")]
    pub project: Option<String>,
    #[schemars(description = "Filter by status: open | doing | blocked | done | cancelled")]
    pub status: Option<String>,
    #[schemars(description = "Filter by exact normalized tags")]
    pub tags: Option<Vec<String>>,
    #[schemars(description = "Only return untriaged entries without a project: tag")]
    pub untriaged: Option<bool>,
    #[schemars(description = "Filter by when horizon (e.g. today, tomorrow, week)")]
    pub when: Option<String>,
    #[schemars(description = "Maximum entries to return")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListTasksParams {
    #[schemars(description = "Filter by project name")]
    pub project: Option<String>,
    #[schemars(description = "Filter by status: open | doing | blocked | done | cancelled")]
    pub status: Option<String>,
    #[schemars(description = "Filter by when horizon (e.g. today)")]
    pub when: Option<String>,
    #[schemars(description = "Maximum tasks to return")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct BreakdownTaskParams {
    #[schemars(description = "Parent task UUID or unique short hex prefix")]
    pub parent_id: String,
    #[schemars(description = "Ordered list of concrete subtask titles")]
    pub subtasks: Vec<String>,
    #[schemars(
        description = "Optional tags to attach to every created subtask (inherits parent project:* tags automatically)"
    )]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SaveDocumentParams {
    #[schemars(
        description = "Document path/URI relative to the provider root (e.g. migration-plan.md)"
    )]
    pub uri: String,
    #[schemars(
        description = "Document text content, or base64-encoded bytes if is_base64 is true"
    )]
    pub content: String,
    #[schemars(description = "Set true if content is base64-encoded binary data")]
    pub is_base64: Option<bool>,
    #[schemars(description = "Optional document title")]
    pub title: Option<String>,
    #[schemars(description = "Optional MIME type override")]
    pub mime_type: Option<String>,
    #[schemars(description = "Optional provider override (e.g. local_fs, s3)")]
    pub provider: Option<String>,
    #[schemars(description = "Optional project name (stores under <project>/uri)")]
    pub project: Option<String>,
    #[schemars(
        description = "Optional entry UUID or prefix to link to this document (relates_to)"
    )]
    pub link_entry_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReadDocumentParams {
    #[schemars(description = "Document UUID or unique short hex prefix")]
    pub id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListDocumentsParams {
    #[schemars(description = "Optional provider filter")]
    pub provider: Option<String>,
    #[schemars(description = "Optional project name filter")]
    pub project: Option<String>,
    #[schemars(description = "Optional FTS5 search query")]
    pub q: Option<String>,
}

// ── Embedded MCP Server ─────────────────────────────────────────────────────

#[derive(Clone)]
pub struct BraintMcpServer {
    state: DaemonState,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl BraintMcpServer {
    pub fn new(state: DaemonState) -> Self {
        Self {
            state,
            tool_router: Self::tool_router(),
        }
    }

    async fn create_entry_inner(
        &self,
        kind: EntryKind,
        title: String,
        body: Option<String>,
        status: Option<TaskStatus>,
        project: Option<String>,
        tags: Option<Vec<String>>,
    ) -> Result<CallToolResult, McpError> {
        if title.trim().is_empty() {
            return Err(McpError::invalid_params("title must not be empty", None));
        }
        let entry = self
            .state
            .storage
            .create_entry(
                "mcp",
                CreateEntryRequest {
                    kind,
                    title,
                    body: body.unwrap_or_default(),
                    status,
                    tags: normalize_tags_with_project(tags.unwrap_or_default(), project),
                },
            )
            .await
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;

        self.state.publish(WsEvent::EntryCreated {
            entry: entry.clone(),
        });
        self.state.publish_latest_activity();
        json_tool_result(&entry)
    }

    fn list_always_pinned_entries(&self) -> Result<Vec<Entry>, McpError> {
        let mut combined = self
            .state
            .storage
            .list_entries(&SearchQuery {
                tags: vec!["pin:always".into()],
                ..Default::default()
            })
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let legacy = self
            .state
            .storage
            .list_entries(&SearchQuery {
                tags: vec!["scope:always".into()],
                ..Default::default()
            })
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        for item in legacy {
            if !combined.iter().any(|e| e.id == item.id) {
                combined.push(item);
            }
        }
        Ok(combined)
    }

    #[tool(
        description = "Capture a quick idea as a note tagged #idea in braint",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_idea(
        &self,
        Parameters(p): Parameters<CreateIdeaParams>,
    ) -> Result<CallToolResult, McpError> {
        let mut tags = p.tags.unwrap_or_default();
        if !tags
            .iter()
            .any(|t| t.eq_ignore_ascii_case("#idea") || t.eq_ignore_ascii_case("idea"))
        {
            tags.insert(0, "#idea".to_string());
        }
        self.create_entry_inner(
            EntryKind::Note,
            p.title,
            p.body,
            None,
            p.project,
            Some(tags),
        )
        .await
    }

    #[tool(
        description = "Create a new actionable task entry in braint",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_task(
        &self,
        Parameters(p): Parameters<CreateTaskParams>,
    ) -> Result<CallToolResult, McpError> {
        let parsed_status = match p.status {
            Some(ref s) if !s.trim().is_empty() => s
                .parse::<TaskStatus>()
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            _ => TaskStatus::Open,
        };
        self.create_entry_inner(
            EntryKind::Task,
            p.title,
            p.body,
            Some(parsed_status),
            p.project,
            p.tags,
        )
        .await
    }

    #[tool(
        description = "Create a new note entry in braint",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_note(
        &self,
        Parameters(p): Parameters<CreateNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        self.create_entry_inner(EntryKind::Note, p.title, p.body, None, p.project, p.tags)
            .await
    }

    #[tool(
        description = "Update an existing entry's kind, title, or body",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn update_entry(
        &self,
        Parameters(p): Parameters<UpdateEntryParams>,
    ) -> Result<CallToolResult, McpError> {
        let id = self
            .state
            .resolve_entry_id(&p.id)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let kind = match p.kind {
            Some(ref k) if !k.trim().is_empty() => Some(
                k.parse::<EntryKind>()
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            ),
            _ => None,
        };
        let entry = self
            .state
            .storage
            .update_entry(
                "mcp",
                id,
                UpdateEntryRequest {
                    kind,
                    title: p.title,
                    body: p.body,
                    status: None,
                },
            )
            .await
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        self.state.publish(WsEvent::EntryUpdated {
            entry: entry.clone(),
        });
        self.state.publish_latest_activity();
        json_tool_result(&entry)
    }

    #[tool(
        description = "Transition a task's status (open, doing, blocked, done, cancelled)",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_status(
        &self,
        Parameters(p): Parameters<SetStatusParams>,
    ) -> Result<CallToolResult, McpError> {
        let id = self
            .state
            .resolve_entry_id(&p.id)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let status: TaskStatus = p
            .status
            .parse()
            .map_err(|e: braint_proto::ParseEnumError| {
                McpError::invalid_params(e.to_string(), None)
            })?;
        let entry = self
            .state
            .storage
            .update_entry(
                "mcp",
                id,
                UpdateEntryRequest {
                    status: Some(Some(status)),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        self.state.publish(WsEvent::EntryUpdated {
            entry: entry.clone(),
        });
        self.state.publish_latest_activity();
        json_tool_result(&entry)
    }

    #[tool(
        description = "Add or remove tags on an entry",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn tag_entry(
        &self,
        Parameters(p): Parameters<TagEntryParams>,
    ) -> Result<CallToolResult, McpError> {
        let id = self
            .state
            .resolve_entry_id(&p.id)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let entry = self
            .state
            .storage
            .patch_tags(
                "mcp",
                id,
                TagPatchRequest {
                    add: p.add.unwrap_or_default(),
                    remove: p.remove.unwrap_or_default(),
                },
            )
            .await
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        self.state.publish(WsEvent::EntryUpdated {
            entry: entry.clone(),
        });
        self.state.publish_latest_activity();
        json_tool_result(&entry)
    }

    #[tool(
        description = "Create a directional link between two entries or documents",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn link_entries(
        &self,
        Parameters(p): Parameters<LinkEntriesParams>,
    ) -> Result<CallToolResult, McpError> {
        let from = self
            .state
            .resolve_entity_id(&p.from)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let to = self
            .state
            .resolve_entity_id(&p.to)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let direction = match p.direction {
            Some(ref d) if !d.trim().is_empty() => d
                .parse::<LinkDirection>()
                .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            _ => LinkDirection::RelatesTo,
        };
        let link = self
            .state
            .storage
            .add_link("mcp", from, to, direction)
            .await
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        self.state
            .publish(WsEvent::LinkAdded { link: link.clone() });
        self.state.publish_latest_activity();
        json_tool_result(&link)
    }

    #[tool(
        description = "Search active entries using FTS5 query and structured filters",
        annotations(read_only_hint = true, idempotent_hint = true)
    )]
    async fn search_entries(
        &self,
        Parameters(p): Parameters<SearchEntriesParams>,
    ) -> Result<CallToolResult, McpError> {
        let kind = match p.kind {
            Some(ref k) if !k.trim().is_empty() => Some(
                k.parse::<EntryKind>()
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            ),
            _ => None,
        };
        let status = match p.status {
            Some(ref s) if !s.trim().is_empty() => Some(
                s.parse::<TaskStatus>()
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            ),
            _ => None,
        };
        let entries = self
            .state
            .storage
            .list_entries(&SearchQuery {
                q: p.q,
                kind,
                project: p.project,
                status,
                tags: p.tags.unwrap_or_default(),
                untriaged: p.untriaged.unwrap_or(false),
                when: p.when,
                since_hlc: None,
                limit: p.limit,
            })
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        json_tool_result(&entries)
    }

    #[tool(
        description = "List tasks filtered by optional project, status, or when horizon",
        annotations(read_only_hint = true, idempotent_hint = true)
    )]
    async fn list_tasks(
        &self,
        Parameters(p): Parameters<ListTasksParams>,
    ) -> Result<CallToolResult, McpError> {
        let status = match p.status {
            Some(ref s) if !s.trim().is_empty() => Some(
                s.parse::<TaskStatus>()
                    .map_err(|e| McpError::invalid_params(e.to_string(), None))?,
            ),
            _ => None,
        };
        let entries = self
            .state
            .storage
            .list_entries(&SearchQuery {
                q: None,
                kind: Some(EntryKind::Task),
                project: p.project,
                status,
                tags: Vec::new(),
                untriaged: false,
                when: p.when,
                since_hlc: None,
                limit: p.limit,
            })
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        json_tool_result(&entries)
    }

    #[tool(
        description = "Break a parent task into concrete subtasks linked with parent_of",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn breakdown_task(
        &self,
        Parameters(p): Parameters<BreakdownTaskParams>,
    ) -> Result<CallToolResult, McpError> {
        if p.subtasks.is_empty() {
            return Err(McpError::invalid_params(
                "subtasks must contain at least one item",
                None,
            ));
        }
        let parent_id = self
            .state
            .resolve_entry_id(&p.parent_id)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
        let parent = self
            .state
            .storage
            .get_entry(parent_id)
            .map_err(|e| api_err_to_mcp(ApiError::from(e)))?
            .ok_or_else(|| {
                McpError::resource_not_found(format!("entry '{}' not found", p.parent_id), None)
            })?;

        let mut base_tags = Vec::new();
        for proj in parent.projects() {
            base_tags.push(format!("project:{proj}"));
        }
        for raw in p.tags.unwrap_or_default() {
            if let Some(norm) = normalize_tag(&raw)
                && !base_tags.contains(&norm)
            {
                base_tags.push(norm);
            }
        }

        let mut created_subtasks: Vec<Entry> = Vec::with_capacity(p.subtasks.len());
        for sub_title in p.subtasks {
            if sub_title.trim().is_empty() {
                continue;
            }
            let child = self
                .state
                .storage
                .create_entry(
                    "mcp",
                    CreateEntryRequest {
                        kind: EntryKind::Task,
                        title: sub_title.trim().to_string(),
                        body: String::new(),
                        status: Some(TaskStatus::Open),
                        tags: base_tags.clone(),
                    },
                )
                .await
                .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
            self.state.publish(WsEvent::EntryCreated {
                entry: child.clone(),
            });

            let link = self
                .state
                .storage
                .add_link(
                    "mcp",
                    EntityId::from(parent.id),
                    EntityId::from(child.id),
                    LinkDirection::ParentOf,
                )
                .await
                .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
            self.state.publish(WsEvent::LinkAdded { link });
            self.state.publish_latest_activity();
            created_subtasks.push(child);
        }

        json_tool_result(&serde_json::json!({
            "parent_id": parent.id,
            "subtasks": created_subtasks,
        }))
    }

    #[tool(
        description = "Save a long-form document (Markdown, JSON, or binary) into a Document Provider and index it",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn save_document(
        &self,
        Parameters(p): Parameters<SaveDocumentParams>,
    ) -> Result<CallToolResult, McpError> {
        let content_base64 = if p.is_base64.unwrap_or(false) {
            p.content
        } else {
            base64::engine::general_purpose::STANDARD.encode(p.content.as_bytes())
        };
        let link_entry_id = match p.link_entry_id {
            Some(ref raw) if !raw.trim().is_empty() => Some(
                self.state
                    .resolve_entry_id(raw)
                    .map_err(|e| api_err_to_mcp(ApiError::from(e)))?,
            ),
            _ => None,
        };

        let saved = doc_service::save_document(
            &self.state,
            "mcp",
            SaveDocumentRequest {
                uri: p.uri,
                title: p.title,
                mime_type: p.mime_type,
                provider: p.provider,
                project: p.project,
                content_base64,
                summary: None,
                link_entry_id,
            },
        )
        .await
        .map_err(api_err_to_mcp)?;

        json_tool_result(&saved)
    }

    #[tool(
        description = "Read a document's metadata and content by DocumentRef ID or short prefix",
        annotations(read_only_hint = true, idempotent_hint = true)
    )]
    async fn read_document(
        &self,
        Parameters(p): Parameters<ReadDocumentParams>,
    ) -> Result<CallToolResult, McpError> {
        let (doc, bytes) = doc_service::read_document(&self.state, &p.id)
            .await
            .map_err(api_err_to_mcp)?;

        let payload = match String::from_utf8(bytes) {
            Ok(text) => serde_json::json!({
                "doc": doc,
                "encoding": "utf-8",
                "content": text,
            }),
            Err(err) => {
                let raw = err.into_bytes();
                serde_json::json!({
                    "doc": doc,
                    "encoding": "base64",
                    "content": base64::engine::general_purpose::STANDARD.encode(&raw),
                })
            }
        };
        json_tool_result(&payload)
    }

    #[tool(
        description = "List indexed documents across Document Providers with optional filters",
        annotations(read_only_hint = true, idempotent_hint = true)
    )]
    async fn list_documents(
        &self,
        Parameters(p): Parameters<ListDocumentsParams>,
    ) -> Result<CallToolResult, McpError> {
        let docs = doc_service::list_documents(
            &self.state,
            &ListDocumentsQuery {
                provider: p.provider,
                project: p.project,
                q: p.q,
            },
        )
        .map_err(api_err_to_mcp)?;
        json_tool_result(&docs)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for BraintMcpServer {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        );
        info.server_info = Implementation::new("braint", braint_proto::VERSION);
        info.instructions = Some(
            "Personal cognitive brain service: manage ideas, tasks, notes, links, and project documents."
                .to_string(),
        );
        info
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let resources = vec![
            Resource::new("braint://today", "Today")
                .with_title("Today's Tasks & Always-On Items")
                .with_description("Active entries tagged when:today plus pin:always reminders")
                .with_mime_type("application/json"),
            Resource::new("braint://scratch", "Scratch")
                .with_title("Untriaged Scratch Buffer")
                .with_description("Entries not yet assigned to any project:")
                .with_mime_type("application/json"),
            Resource::new("braint://focus", "Focus")
                .with_title("Active Focus Context")
                .with_description("Currently focused project entries plus pin:always items")
                .with_mime_type("application/json"),
        ];
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let templates = vec![
            ResourceTemplate::new("braint://projects/{name}", "Project View")
                .with_title("Project Entries & Linked Documents")
                .with_description("All entries and document references belonging to project {name}")
                .with_mime_type("application/json"),
        ];
        Ok(ListResourceTemplatesResult::with_all_items(templates))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let uri = request.uri.as_str();
        let json_str = match uri {
            "braint://today" => {
                let today_entries = self
                    .state
                    .storage
                    .list_entries(&SearchQuery {
                        when: Some("today".into()),
                        ..Default::default()
                    })
                    .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
                let always_entries = self.list_always_pinned_entries()?;
                serde_json::to_string_pretty(&serde_json::json!({
                    "today": today_entries,
                    "always": always_entries,
                }))
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
            }
            "braint://scratch" => {
                let scratch = self
                    .state
                    .storage
                    .list_entries(&SearchQuery {
                        untriaged: true,
                        ..Default::default()
                    })
                    .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
                serde_json::to_string_pretty(&serde_json::json!({ "scratch": scratch }))
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
            }
            "braint://focus" => {
                let focus_project = read_host_focus_project();
                let focus_entries = if let Some(ref proj) = focus_project {
                    self.state
                        .storage
                        .list_entries(&SearchQuery {
                            project: Some(proj.clone()),
                            ..Default::default()
                        })
                        .map_err(|e| api_err_to_mcp(ApiError::from(e)))?
                } else {
                    Vec::new()
                };
                let always_entries = self.list_always_pinned_entries()?;
                serde_json::to_string_pretty(&serde_json::json!({
                    "focus_project": focus_project,
                    "entries": focus_entries,
                    "always": always_entries,
                }))
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
            }
            _ => {
                if let Some(proj) = uri.strip_prefix("braint://projects/") {
                    let norm_proj = normalize_tag(&format!("project:{proj}"))
                        .and_then(|t| t.strip_prefix("project:").map(str::to_string))
                        .ok_or_else(|| {
                            McpError::invalid_params(format!("invalid project '{proj}'"), None)
                        })?;
                    let entries = self
                        .state
                        .storage
                        .list_entries(&SearchQuery {
                            project: Some(norm_proj.clone()),
                            ..Default::default()
                        })
                        .map_err(|e| api_err_to_mcp(ApiError::from(e)))?;
                    let documents = doc_service::list_documents(
                        &self.state,
                        &ListDocumentsQuery {
                            provider: None,
                            project: Some(norm_proj.clone()),
                            q: None,
                        },
                    )
                    .map_err(api_err_to_mcp)?;
                    serde_json::to_string_pretty(&serde_json::json!({
                        "project": norm_proj,
                        "entries": entries,
                        "documents": documents,
                    }))
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
                } else {
                    return Err(McpError::resource_not_found(
                        format!("unknown resource '{uri}'"),
                        None,
                    ));
                }
            }
        };

        Ok(ReadResourceResult::new(vec![
            ResourceContents::text(json_str, uri).with_mime_type("application/json"),
        ])
        .into())
    }
}
