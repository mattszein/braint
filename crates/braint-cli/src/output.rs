//! Output formatting — human-readable vs NDJSON (`--json`).

use braint_proto::{Entry, EntryLink};
use serde::Serialize;

pub enum OutputMode {
    Human,
    Ndjson,
}

impl OutputMode {
    pub fn from_flag(json: bool) -> Self {
        if json { Self::Ndjson } else { Self::Human }
    }
}

pub fn print_json<T: Serialize>(value: &T) {
    if let Ok(s) = serde_json::to_string(value) {
        println!("{s}");
    }
}

pub fn short_id(id: impl ToString) -> String {
    let full = id.to_string();
    full.chars().take(8).collect()
}

pub fn print_entry_line(entry: &Entry, mode: &OutputMode) {
    match mode {
        OutputMode::Ndjson => print_json(entry),
        OutputMode::Human => {
            let sid = short_id(entry.id);
            let status_part = entry
                .status
                .map(|s| format!(" [{}]", s.as_str()))
                .unwrap_or_default();
            let tags_part = if entry.tags.is_empty() {
                String::new()
            } else {
                format!("  ({})", entry.tags.join(", "))
            };
            println!(
                "{sid}  {}{status_part}  {}{tags_part}",
                entry.kind.as_str(),
                entry.title
            );
        }
    }
}

pub fn print_entry_detail(entry: &Entry, links: &[EntryLink], mode: &OutputMode) {
    match mode {
        OutputMode::Ndjson => {
            print_json(&serde_json::json!({
                "entry": entry,
                "links": links,
            }));
        }
        OutputMode::Human => {
            println!("id:      {}", entry.id);
            println!("kind:    {}", entry.kind.as_str());
            if let Some(status) = entry.status {
                println!("status:  {}", status.as_str());
            }
            println!("title:   {}", entry.title);
            if !entry.body.is_empty() {
                println!("body:\n{}", entry.body);
            }
            if !entry.tags.is_empty() {
                println!("tags:    {}", entry.tags.join(" "));
            }
            if !links.is_empty() {
                println!("links:");
                for link in links {
                    println!(
                        "  {} --[{}]--> {}",
                        short_id(link.from),
                        link.link_type.as_str(),
                        short_id(link.to)
                    );
                }
            }
        }
    }
}
