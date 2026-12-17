mod common;

use braint_proto::{CreateEntryRequest, EntryKind};
use serde_json::{Value, json};
use std::collections::HashSet;

struct McpTestClient {
    http: reqwest::Client,
    url: String,
    session_id: Option<String>,
    token: Option<String>,
    next_id: i64,
}

impl McpTestClient {
    fn new(base_url: &str, token: Option<&str>) -> Self {
        Self {
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            url: format!("{base_url}/mcp"),
            session_id: None,
            token: token.map(str::to_string),
            next_id: 1,
        }
    }

    async fn initialize(&mut self) -> Value {
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": self.next_id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "mcp-e2e", "version": "0.2.0" }
            }
        });
        self.next_id += 1;
        let resp = self.send_raw(&init_req).await;
        assert!(resp.get("result").is_some(), "init failed: {resp}");

        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        let mut req = self
            .http
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json");
        if let Some(ref sid) = self.session_id {
            req = req.header("mcp-session-id", sid);
        }
        if let Some(ref tok) = self.token {
            req = req.bearer_auth(tok);
        }
        let n_resp = req.json(&notif).send().await.unwrap();
        assert!(
            n_resp.status().is_success(),
            "notifications/initialized status: {}",
            n_resp.status()
        );
        resp
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.send_raw(&body).await
    }

    async fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let resp = self
            .call(
                "tools/call",
                json!({
                    "name": name,
                    "arguments": arguments,
                }),
            )
            .await;
        let result = resp
            .get("result")
            .unwrap_or_else(|| panic!("tool {name} returned error: {resp}"));
        assert_ne!(
            result.get("isError").and_then(Value::as_bool),
            Some(true),
            "tool {name} set isError=true: {result}"
        );
        let text = result["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap_or_else(|_| json!({ "raw": text }))
    }

    async fn send_raw(&mut self, payload: &Value) -> Value {
        let mut req = self
            .http
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json");
        if let Some(ref sid) = self.session_id {
            req = req.header("mcp-session-id", sid);
        }
        if let Some(ref tok) = self.token {
            req = req.bearer_auth(tok);
        }
        let resp = req.json(payload).send().await.unwrap();
        assert!(
            resp.status().is_success(),
            "HTTP {} from /mcp: {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        );
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session_id = Some(sid.to_string());
        }

        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let text = resp.text().await.unwrap();

        if content_type.contains("text/event-stream") {
            for line in text.lines() {
                if let Some(data) = line.strip_prefix("data: ") {
                    let trimmed = data.trim();
                    if !trimmed.is_empty() && trimmed != "[DONE]" {
                        return serde_json::from_str(trimmed)
                            .unwrap_or_else(|e| panic!("invalid SSE JSON '{trimmed}': {e}"));
                    }
                }
            }
            panic!("empty SSE stream from /mcp: {text}");
        }

        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("invalid JSON response '{text}': {e}"))
    }
}

#[tokio::test]
async fn mcp_exposes_tools_resources_and_end_to_end_ai_workflow() {
    let handle = common::spawn_test_daemon().await;
    let mut mcp = McpTestClient::new(&handle.base_url, None);
    mcp.initialize().await;

    // 1. Verify all 13 tools are advertised
    let tools_resp = mcp.call("tools/list", json!({})).await;
    let tool_names: HashSet<String> = tools_resp["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for expected in [
        "create_idea",
        "create_task",
        "create_note",
        "update_entry",
        "set_status",
        "tag_entry",
        "link_entries",
        "search_entries",
        "list_tasks",
        "breakdown_task",
        "save_document",
        "read_document",
        "list_documents",
    ] {
        assert!(
            tool_names.contains(expected),
            "missing MCP tool '{expected}', got: {tool_names:?}"
        );
    }

    // Verify rmcp 3.x readOnlyHint tool annotations are published on read-only tools.
    let search_tool = tools_resp["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"].as_str() == Some("search_entries"))
        .expect("search_entries tool present");
    assert_eq!(
        search_tool["annotations"]["readOnlyHint"].as_bool(),
        Some(true)
    );

    // 2. Verify all MCP resources & templates are advertised
    let res_resp = mcp.call("resources/list", json!({})).await;
    let res_uris: HashSet<String> = res_resp["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap().to_string())
        .collect();
    assert!(res_uris.contains("braint://today"));
    assert!(res_uris.contains("braint://scratch"));
    assert!(res_uris.contains("braint://focus"));

    let tpl_resp = mcp.call("resources/templates/list", json!({})).await;
    let tpls = tpl_resp["result"]["resourceTemplates"].as_array().unwrap();
    assert!(
        tpls.iter()
            .any(|t| t["uriTemplate"].as_str() == Some("braint://projects/{name}"))
    );

    // 3. End-to-end AI workflow: create task -> read -> break down -> save doc -> link -> read doc
    let parent_task = mcp
        .call_tool(
            "create_task",
            json!({
                "title": "Migrate homelab storage",
                "project": "homelab",
                "tags": ["when:today", "priority:high"]
            }),
        )
        .await;
    let parent_id = parent_task["id"].as_str().unwrap().to_string();

    // Scratch idea & always-on note for resource coverage
    let _scratch = mcp
        .call_tool(
            "create_idea",
            json!({ "title": "Untriaged thought for MCP scratch" }),
        )
        .await;
    let _note = mcp
        .call_tool(
            "create_note",
            json!({
                "title": "Drink water",
                "tags": ["scope:always"]
            }),
        )
        .await;

    let listed_tasks = mcp
        .call_tool(
            "list_tasks",
            json!({ "project": "homelab", "when": "today" }),
        )
        .await;
    assert_eq!(listed_tasks.as_array().unwrap().len(), 1);

    // Break down task into 3 concrete subtasks
    let breakdown = mcp
        .call_tool(
            "breakdown_task",
            json!({
                "parent_id": &parent_id[..18],
                "subtasks": ["Benchmark NVMe", "Configure MinIO", "Verify backups"]
            }),
        )
        .await;
    let subtasks = breakdown["subtasks"].as_array().unwrap();
    assert_eq!(subtasks.len(), 3);
    assert!(
        subtasks[0]["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.as_str() == Some("project:homelab"))
    );

    // Save Markdown migration plan spec and link it to the parent task
    let doc = mcp
        .call_tool(
            "save_document",
            json!({
                "uri": "migration-plan.md",
                "project": "homelab",
                "content": "# Migration Plan\n\n1. Benchmark NVMe\n2. Enable S3 provider\n",
                "link_entry_id": &parent_id
            }),
        )
        .await;
    let doc_id = doc["id"].as_str().unwrap().to_string();

    // Also link explicitly via link_entries tool
    let first_sub_id = subtasks[0]["id"].as_str().unwrap();
    let _link = mcp
        .call_tool(
            "link_entries",
            json!({
                "from": first_sub_id,
                "to": &doc_id[..18],
                "direction": "relates_to"
            }),
        )
        .await;

    // Read document back via MCP
    let read_doc = mcp
        .call_tool("read_document", json!({ "id": &doc_id[..18] }))
        .await;
    assert_eq!(read_doc["encoding"], "utf-8");
    assert!(
        read_doc["content"]
            .as_str()
            .unwrap()
            .contains("Migration Plan")
    );

    let listed_docs = mcp
        .call_tool("list_documents", json!({ "project": "homelab" }))
        .await;
    assert_eq!(listed_docs.as_array().unwrap().len(), 1);

    // Update status and search via MCP
    let updated = mcp
        .call_tool(
            "set_status",
            json!({ "id": first_sub_id, "status": "done" }),
        )
        .await;
    assert_eq!(updated["status"], "done");

    let hits = mcp
        .call_tool("search_entries", json!({ "q": "NVMe" }))
        .await;
    assert_eq!(hits.as_array().unwrap().len(), 1);

    // 4. Read MCP resources
    for (uri, key) in [
        ("braint://today", "today"),
        ("braint://scratch", "scratch"),
        ("braint://focus", "always"),
        ("braint://projects/homelab", "documents"),
    ] {
        let rr = mcp.call("resources/read", json!({ "uri": uri })).await;
        let text = rr["result"]["contents"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert!(
            !parsed[key].as_array().unwrap().is_empty(),
            "resource {uri} missing non-empty '{key}': {parsed}"
        );
    }
}

#[tokio::test]
async fn mcp_enforces_bearer_token_when_configured() {
    let handle =
        common::spawn_test_daemon_with_options(vec![], Some("mcp-secret".into()), None).await;

    // Unauthenticated POST /mcp fails with 401
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let unauth_resp = http
        .post(format!("{}/mcp", handle.base_url))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "unauth", "version": "0.1" }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_resp.status(), 401);

    // Seed one entry via authed REST client
    handle
        .client
        .create_entry(&CreateEntryRequest {
            kind: EntryKind::Idea,
            title: "Authed MCP idea".into(),
            body: String::new(),
            status: None,
            tags: vec![],
        })
        .await
        .unwrap();

    // Authenticated MCP session succeeds
    let mut mcp = McpTestClient::new(&handle.base_url, Some("mcp-secret"));
    mcp.initialize().await;
    let found = mcp
        .call_tool("search_entries", json!({ "q": "Authed" }))
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1);
}
