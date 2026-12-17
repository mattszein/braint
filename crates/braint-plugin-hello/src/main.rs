//! braint-plugin-hello — a minimal example plugin that contributes the `hello` verb.

use braint_plugin_sdk::Plugin;
use braint_proto::{Entry, EntryId, EntryKind, Hlc, plugin::PluginVerbResponse};

fn main() {
    Plugin::new("hello", "0.1.0")
        .verb(
            "hello",
            "Creates a capture entry greeting the argument",
            false,
            |req| {
                let title = if req.body.is_empty() {
                    "hello".to_string()
                } else {
                    format!("hello {}", req.body)
                };

                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let hlc = Hlc::pack(now_ms, 0);
                let entry = Entry {
                    id: EntryId::generate(),
                    kind: EntryKind::Note,
                    title,
                    body: String::new(),
                    status: None,
                    created_hlc: hlc,
                    updated_hlc: hlc,
                    deleted_at: None,
                    tags: Vec::new(),
                };
                Ok(PluginVerbResponse::Create { entry })
            },
        )
        .run();
}
