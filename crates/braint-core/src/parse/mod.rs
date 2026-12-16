//! Parse module — turns raw text into structured domain types.

pub mod verb;

pub use verb::{BuiltinVerb, VerbInvocation, normalize_tag, parse_shorthand, parse_verb};

use crate::error::Result;
use braint_proto::{Entry, EntryId, EntryKind, Hlc};

/// Parse free-form text directly into an `Entry` (`idea` default) without verb dispatch.
pub fn parse_ingest(text: &str, hlc: Hlc) -> Result<Entry> {
    Ok(Entry {
        id: EntryId::generate(),
        kind: EntryKind::Idea,
        title: text.trim().to_string(),
        body: String::new(),
        status: None,
        created_hlc: hlc,
        updated_hlc: hlc,
        deleted_at: None,
        tags: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_idea() {
        let hlc = Hlc::pack(1_000, 0);
        let entry = parse_ingest("explore CRDTs", hlc).unwrap();
        assert_eq!(entry.kind, EntryKind::Idea);
        assert_eq!(entry.title, "explore CRDTs");
        assert_eq!(entry.created_hlc, hlc);
    }
}
