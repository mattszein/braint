//! Verb grammar parser — 0.2 simplified verbs, multi-project tags, `+tag`/`-tag`, quote-aware.
//!
//! No external parser crates. No regex. No I/O.

use crate::error::{CoreError, Result};
use braint_proto::{EntryKind, TaskStatus};

/// Built-in 0.2 verbs recognized by the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinVerb {
    Idea,
    Task,
    Note,
    Done,
    Cancel,
    Status,
    Edit,
    Tag,
    Rm,
    Link,
    Unlink,
    Focus,
}

impl BuiltinVerb {
    fn from_normalized(verb: &str) -> Option<Self> {
        match verb {
            "idea" => Some(Self::Idea),
            "task" | "todo" => Some(Self::Task),
            "note" => Some(Self::Note),
            "done" => Some(Self::Done),
            "cancel" => Some(Self::Cancel),
            "status" => Some(Self::Status),
            "edit" => Some(Self::Edit),
            "tag" => Some(Self::Tag),
            "rm" => Some(Self::Rm),
            "link" => Some(Self::Link),
            "unlink" => Some(Self::Unlink),
            "focus" => Some(Self::Focus),
            _ => None,
        }
    }

    /// Entry kind created by this verb, if it is a creation verb.
    pub const fn entry_kind(self) -> Option<EntryKind> {
        match self {
            Self::Task => Some(EntryKind::Task),
            Self::Idea | Self::Note => Some(EntryKind::Note),
            _ => None,
        }
    }
}

/// Parsed verb invocation containing normalized verb, kind, title/body, status, and tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbInvocation {
    /// Normalized verb name (lowercase, stripped of leading/trailing punctuation).
    pub verb: String,
    /// Built-in 0.2 verb, or `None` for extension/plugin verbs.
    pub builtin: Option<BuiltinVerb>,
    /// For built-in creation verbs (`idea`, `task`, `note`): the `EntryKind`.
    pub kind: Option<EntryKind>,
    /// Primary short title line.
    pub title: String,
    /// Optional multi-line details (lines after the first line).
    pub body: String,
    /// Explicit task status parsed from `status:<state>`.
    pub status: Option<TaskStatus>,
    /// Multi-valued `project:<name>` memberships parsed from header tokens.
    pub projects: Vec<String>,
    /// Normalized tags to add (includes `project:<name>`, `when:*`, `due:*`, `repeat:*`, `#free`, etc.).
    pub add_tags: Vec<String>,
    /// Normalized tags to remove (via `-tag` on `tag` / `edit`).
    pub remove_tags: Vec<String>,
    /// Positional arguments (e.g. entry IDs, link endpoints, focus target).
    pub positional: Vec<String>,
}

/// Normalize a single tag token (`project:Braint` -> `project:braint`, `urgent` or `#urgent` -> `#urgent`).
///
/// Returns `None` if the tag is empty or malformed (e.g. `"#"`, `":foo"`, `"bar:"`).
pub fn normalize_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((key, val)) = trimmed.split_once(':') {
        let k = key.trim_start_matches('#').trim();
        let v = val.trim();
        if k.is_empty() || v.is_empty() {
            return None;
        }
        let canon_k = if k == "cat" { "category" } else { k };
        return Some(format!("{canon_k}:{v}"));
    }
    let name = trimmed.trim_start_matches('#');
    if name.is_empty() {
        return None;
    }
    Some(format!("#{name}"))
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    quoted: bool,
    end_byte: usize,
}

/// Split `input` on whitespace while respecting double-quoted phrases (`"audit firewall rules"`).
fn tokenize_quotes(input: &str) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut iter = input.char_indices().peekable();

    while let Some(&(start, ch)) = iter.peek() {
        if ch.is_whitespace() {
            iter.next();
            continue;
        }
        if ch == '"' {
            iter.next(); // consume opening quote
            let mut buf = String::new();
            let mut closed_end = None;
            for (idx, c) in iter.by_ref() {
                if c == '"' {
                    closed_end = Some(idx + c.len_utf8());
                    break;
                }
                buf.push(c);
            }
            let Some(end_byte) = closed_end else {
                return Err(CoreError::Parse("unterminated double quote".to_string()));
            };
            tokens.push(Token {
                text: buf,
                quoted: true,
                end_byte,
            });
        } else {
            let mut buf = String::new();
            let mut end_byte = start;
            while let Some(&(idx, c)) = iter.peek() {
                if c.is_whitespace() {
                    break;
                }
                buf.push(c);
                end_byte = idx + c.len_utf8();
                iter.next();
            }
            tokens.push(Token {
                text: buf,
                quoted: false,
                end_byte,
            });
        }
    }

    Ok(tokens)
}

const PRINCIPAL_TAG_PREFIXES: &[&str] = &[
    "project:",
    "scope:",
    "category:",
    "cat:",
    "pin:",
    "priority:",
    "when:",
    "due:",
    "repeat:",
    "kind:",
];

fn is_principal_tag_token(tok: &str) -> bool {
    let lower = tok.to_ascii_lowercase();
    PRINCIPAL_TAG_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

fn split_title_and_body(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    match trimmed.split_once('\n') {
        Some((first, rest)) => (first.trim().to_string(), rest.trim().to_string()),
        None => (trimmed.to_string(), String::new()),
    }
}

fn parse_with_tokens(
    input: &str,
    verb_normalized: String,
    builtin: Option<BuiltinVerb>,
    rest: &[Token],
) -> Result<VerbInvocation> {
    let kind = builtin.and_then(BuiltinVerb::entry_kind);

    let sep_pos = rest
        .iter()
        .position(|t| !t.quoted && (t.text == "--" || t.text == "\u{2014}"));

    let header_tokens: &[Token] = match sep_pos {
        Some(sep) => &rest[..sep],
        None => rest,
    };
    let has_separator = sep_pos.is_some();

    let mut status: Option<TaskStatus> = None;
    let mut projects: Vec<String> = Vec::new();
    let mut add_tags: Vec<String> = Vec::new();
    if builtin == Some(BuiltinVerb::Idea) {
        push_unique(&mut add_tags, "#idea".to_string());
    }
    let mut remove_tags: Vec<String> = Vec::new();
    let mut text_accum: Vec<String> = Vec::new();
    let mut positional: Vec<String> = Vec::new();

    for tok in header_tokens {
        if tok.quoted {
            if kind.is_some() || !has_separator {
                text_accum.push(tok.text.clone());
            } else {
                positional.push(tok.text.clone());
            }
            continue;
        }

        let raw = tok.text.as_str();
        let lower = raw.to_ascii_lowercase();

        // Check `status:<state>`
        if let Some(val) = lower.strip_prefix("status:") {
            let parsed: TaskStatus = val
                .parse()
                .map_err(|_| CoreError::MalformedTag(format!("invalid status value: '{val}'")))?;
            status = Some(parsed);
            continue;
        }

        // Check `+tag` and `-tag` syntax (note: `--` separator was already split above).
        if let Some(inner) = raw.strip_prefix('+')
            && let Some(norm) = normalize_tag(inner)
        {
            if let Some(proj) = norm.strip_prefix("project:") {
                push_unique(&mut projects, proj.to_string());
            }
            push_unique(&mut add_tags, norm);
            continue;
        }
        if matches!(builtin, Some(BuiltinVerb::Tag | BuiltinVerb::Edit))
            && let Some(inner) = raw.strip_prefix('-')
            && let Some(norm) = normalize_tag(inner)
        {
            push_unique(&mut remove_tags, norm);
            continue;
        }

        // Check `project:<name>`
        if let Some(val) = lower.strip_prefix("project:") {
            let norm = normalize_tag(&format!("project:{val}"))
                .ok_or_else(|| CoreError::MalformedTag("empty project name".to_string()))?;
            let proj_name = norm
                .strip_prefix("project:")
                .expect("prefix checked")
                .to_string();
            push_unique(&mut projects, proj_name);
            push_unique(&mut add_tags, norm);
            continue;
        }

        // Check `tags:a,b` shorthand or principal tags (`when:`, `due:`, `repeat:`, `priority:`, `scope:`, `kind:`)
        if let Some(val) = lower.strip_prefix("tags:") {
            for item in val.split(',') {
                if let Some(norm) = normalize_tag(item) {
                    push_unique(&mut add_tags, norm);
                }
            }
            continue;
        }

        if is_principal_tag_token(raw) {
            let norm = normalize_tag(raw)
                .ok_or_else(|| CoreError::MalformedTag(format!("malformed tag '{raw}'")))?;
            push_unique(&mut add_tags, norm);
            continue;
        }

        if raw.starts_with('#')
            && let Some(norm) = normalize_tag(raw)
        {
            push_unique(&mut add_tags, norm);
            continue;
        }

        // Allow bare `key:value` free tags inside `tag` / `edit` or legacy `untag`.
        if (matches!(builtin, Some(BuiltinVerb::Tag | BuiltinVerb::Edit))
            || verb_normalized == "untag")
            && raw.contains(':')
            && let Some(norm) = normalize_tag(raw)
        {
            push_unique(&mut add_tags, norm);
            continue;
        }

        // Unrecognized header token:
        if kind.is_some() {
            if !has_separator {
                text_accum.push(raw.to_string());
            } else {
                positional.push(raw.to_string());
            }
        } else {
            positional.push(raw.to_string());
        }
    }

    let raw_text = match sep_pos {
        Some(sep) => input[rest[sep].end_byte..].trim().to_string(),
        None => text_accum.join(" "),
    };
    let (title, body) = split_title_and_body(&raw_text);

    Ok(VerbInvocation {
        verb: verb_normalized,
        builtin,
        kind,
        title,
        body,
        status,
        projects,
        add_tags,
        remove_tags,
        positional,
    })
}

fn normalize_verb_token(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .filter(|c| !matches!(c, '.' | ',' | '-' | '_'))
        .collect()
}

/// Parse an explicit verb invocation (`<verb> [tokens...]`).
///
/// Unknown first tokens yield `builtin: None, kind: None` so callers can route
/// extension verbs to plugins.
pub fn parse_verb(text: &str) -> Result<VerbInvocation> {
    let tokens = tokenize_quotes(text)?;
    if tokens.is_empty() {
        return Err(CoreError::Verb("empty input".to_string()));
    }

    let verb_normalized = if tokens[0].quoted {
        return parse_with_tokens(text, "idea".to_string(), Some(BuiltinVerb::Idea), &tokens);
    } else {
        normalize_verb_token(&tokens[0].text)
    };

    if verb_normalized.is_empty() {
        return Err(CoreError::Verb("empty verb".to_string()));
    }

    let builtin = BuiltinVerb::from_normalized(&verb_normalized);
    parse_with_tokens(text, verb_normalized, builtin, &tokens[1..])
}

/// Parse shorthand human capture text, defaulting to `idea` when the first token
/// is not a built-in verb.
pub fn parse_shorthand(text: &str) -> Result<VerbInvocation> {
    let tokens = tokenize_quotes(text)?;
    if tokens.is_empty() {
        return Err(CoreError::Verb("empty input".to_string()));
    }

    if !tokens[0].quoted {
        let verb_normalized = normalize_verb_token(&tokens[0].text);
        if let Some(builtin) = BuiltinVerb::from_normalized(&verb_normalized) {
            return parse_with_tokens(text, verb_normalized, Some(builtin), &tokens[1..]);
        }
    }

    parse_with_tokens(text, "idea".to_string(), Some(BuiltinVerb::Idea), &tokens)
}
