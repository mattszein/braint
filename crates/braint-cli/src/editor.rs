//! `$VISUAL` / `$EDITOR` helper for `braint note` and `braint edit`.

use crate::error::{CliError, Result};
use std::io::Write;
use std::process::Command;

/// Split markdown buffer into `(title, body)` using the first non-empty line as title.
pub fn split_title_body(content: &str) -> Option<(String, String)> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.split_once('\n') {
        Some((first, rest)) => {
            let title = first.trim().to_string();
            let body = rest.trim().to_string();
            if title.is_empty() {
                None
            } else {
                Some((title, body))
            }
        }
        None => Some((trimmed.to_string(), String::new())),
    }
}

fn split_editor_command(raw: &str) -> Result<(String, Vec<String>)> {
    let mut parts = raw.split_whitespace();
    let prog = parts
        .next()
        .ok_or_else(|| CliError::Editor("empty $EDITOR command".into()))?
        .to_string();
    let args = parts.map(str::to_string).collect();
    Ok((prog, args))
}

/// Launch `$VISUAL`, `$EDITOR`, or `vi` with a temporary `.md` buffer pre-filled with `initial`.
///
/// Returns `Ok(None)` if the user saves an empty buffer.
pub fn edit_in_editor(initial: &str) -> Result<Option<(String, String)>> {
    let editor_raw = std::env::var("VISUAL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| "vi".to_string());

    let (prog, mut args) = split_editor_command(&editor_raw)?;

    let mut tmp = tempfile::Builder::new()
        .prefix("braint-")
        .suffix(".md")
        .tempfile()?;
    tmp.write_all(initial.as_bytes())?;
    tmp.flush()?;
    let path = tmp.into_temp_path();

    args.push(path.to_string_lossy().to_string());

    let status = Command::new(&prog)
        .args(&args)
        .status()
        .map_err(|e| CliError::Editor(format!("failed to launch '{prog}': {e}")))?;

    if !status.success() {
        return Err(CliError::Editor(format!(
            "editor '{prog}' exited with status {status}"
        )));
    }

    let content = std::fs::read_to_string(&path)?;
    Ok(split_title_body(&content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_title_only() {
        let out = split_title_body("  Quick note title  \n");
        assert_eq!(out, Some(("Quick note title".into(), String::new())));
    }

    #[test]
    fn split_title_and_multiline_body() {
        let out = split_title_body("Design spec\n\nParagraph 1\nParagraph 2\n");
        assert_eq!(
            out,
            Some(("Design spec".into(), "Paragraph 1\nParagraph 2".into()))
        );
    }

    #[test]
    fn empty_buffer_returns_none() {
        assert_eq!(split_title_body("   \n\n  "), None);
    }

    #[test]
    fn editor_cmd_splits_args() {
        let (prog, args) = split_editor_command("code --wait").unwrap();
        assert_eq!(prog, "code");
        assert_eq!(args, vec!["--wait"]);
    }
}
