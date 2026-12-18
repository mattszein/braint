//! Configurable keybinding parser and runtime [`KeyMap`].

use crate::config::TuiKeybindsConfig;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A single keybinding combining a [`KeyCode`] and modifier flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBind {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyBind {
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self { code, modifiers }
    }

    /// Parse a human-friendly keybinding spec such as `"n"`, `"T"`, `"Space"`,
    /// `"Tab"`, `"BackTab"`, `"Ctrl+q"`, or `"Alt+1"`.
    pub fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return None;
        }

        let mut modifiers = KeyModifiers::NONE;
        let mut rest = trimmed;

        while let Some((prefix, tail)) = rest.split_once('+') {
            match prefix.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
                "alt" => modifiers |= KeyModifiers::ALT,
                "shift" => modifiers |= KeyModifiers::SHIFT,
                _ => return None,
            }
            rest = tail.trim();
        }

        let lower = rest.to_ascii_lowercase();
        let code = match lower.as_str() {
            "space" => KeyCode::Char(' '),
            "tab" => KeyCode::Tab,
            "backtab" | "shift+tab" => {
                modifiers |= KeyModifiers::SHIFT;
                KeyCode::BackTab
            }
            "enter" | "return" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "backspace" | "bs" => KeyCode::Backspace,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            _ => {
                let mut chars = rest.chars();
                let ch = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                if modifiers.contains(KeyModifiers::CONTROL) && ch.is_ascii_alphabetic() {
                    KeyCode::Char(ch.to_ascii_lowercase())
                } else {
                    KeyCode::Char(ch)
                }
            }
        };

        // Normalize Shift+Tab whether written as "Shift+Tab" or "BackTab".
        if code == KeyCode::Tab && modifiers.contains(KeyModifiers::SHIFT) {
            return Some(Self {
                code: KeyCode::BackTab,
                modifiers,
            });
        }

        Some(Self { code, modifiers })
    }

    /// Parse `spec`, falling back to `default` if invalid.
    pub fn parse_or(spec: &str, default: Self) -> Self {
        Self::parse(spec).unwrap_or(default)
    }

    /// Return `true` if `ev` matches this binding.
    ///
    /// Uppercase printable characters normalize out `KeyModifiers::SHIFT` because
    /// different terminals report either `Char('T') + SHIFT` or `Char('T') + NONE`.
    pub fn matches(&self, ev: KeyEvent) -> bool {
        if self.code == KeyCode::BackTab && ev.code == KeyCode::BackTab {
            return (ev.modifiers & !KeyModifiers::SHIFT)
                == (self.modifiers & !KeyModifiers::SHIFT);
        }

        if let (KeyCode::Char(expected), KeyCode::Char(actual)) = (self.code, ev.code) {
            if expected.is_ascii_uppercase()
                && !self.modifiers.contains(KeyModifiers::CONTROL)
                && !self.modifiers.contains(KeyModifiers::ALT)
            {
                let norm_ev_mods = ev.modifiers & !KeyModifiers::SHIFT;
                let norm_self_mods = self.modifiers & !KeyModifiers::SHIFT;
                return actual == expected && norm_ev_mods == norm_self_mods;
            }
            if self.modifiers.contains(KeyModifiers::CONTROL) {
                return actual.eq_ignore_ascii_case(&expected)
                    && ev.modifiers.contains(KeyModifiers::CONTROL);
            }
        }

        self.code == ev.code && self.modifiers == ev.modifiers
    }

    /// Compact display label for footer hints and the Help modal.
    pub fn label(&self) -> String {
        let mut prefix = String::new();
        if self.modifiers.contains(KeyModifiers::CONTROL) {
            prefix.push_str("Ctrl+");
        }
        if self.modifiers.contains(KeyModifiers::ALT) {
            prefix.push_str("Alt+");
        }
        match self.code {
            KeyCode::Char(' ') => format!("{prefix}Space"),
            KeyCode::Char(c) => format!("{prefix}{c}"),
            KeyCode::Tab => format!("{prefix}Tab"),
            KeyCode::BackTab => "Shift+Tab".to_string(),
            KeyCode::Enter => format!("{prefix}Enter"),
            KeyCode::Esc => format!("{prefix}Esc"),
            KeyCode::Backspace => format!("{prefix}Backspace"),
            KeyCode::Up => format!("{prefix}Up"),
            KeyCode::Down => format!("{prefix}Down"),
            KeyCode::Left => format!("{prefix}Left"),
            KeyCode::Right => format!("{prefix}Right"),
            other => format!("{prefix}{other:?}"),
        }
    }
}

/// Resolved runtime keybindings for Normal mode.
#[derive(Debug, Clone)]
pub struct KeyMap {
    pub quit: KeyBind,
    pub help: KeyBind,
    pub capture: KeyBind,
    pub triage: KeyBind,
    pub focus: KeyBind,
    pub week: KeyBind,
    pub review: KeyBind,
    pub search: KeyBind,
    pub tag_filter: KeyBind,
    pub command: KeyBind,
    pub done: KeyBind,
    pub cancel: KeyBind,
    pub block: KeyBind,
    pub doing: KeyBind,
    pub delete: KeyBind,
    pub tag_add: KeyBind,
    pub link: KeyBind,
    pub select: KeyBind,
    pub next_pane: KeyBind,
    pub prev_pane: KeyBind,
    pub tab_tasks: KeyBind,
    pub tab_notes: KeyBind,
    pub tab_docs: KeyBind,
    pub activity: KeyBind,
    pub cycle_scope: KeyBind,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self::from_config(&TuiKeybindsConfig::default())
    }
}

impl KeyMap {
    pub fn from_config(cfg: &TuiKeybindsConfig) -> Self {
        let d = TuiKeybindsConfig::default();
        let p = |s: &str, def: &str| {
            KeyBind::parse(s)
                .or_else(|| KeyBind::parse(def))
                .unwrap_or(KeyBind::new(KeyCode::Null, KeyModifiers::NONE))
        };
        Self {
            quit: p(&cfg.quit, &d.quit),
            help: p(&cfg.help, &d.help),
            capture: p(&cfg.capture, &d.capture),
            triage: p(&cfg.triage, &d.triage),
            focus: p(&cfg.focus, &d.focus),
            week: p(&cfg.week, &d.week),
            review: p(&cfg.review, &d.review),
            search: p(&cfg.search, &d.search),
            tag_filter: p(&cfg.tag_filter, &d.tag_filter),
            command: p(&cfg.command, &d.command),
            done: p(&cfg.done, &d.done),
            cancel: p(&cfg.cancel, &d.cancel),
            block: p(&cfg.block, &d.block),
            doing: p(&cfg.doing, &d.doing),
            delete: p(&cfg.delete, &d.delete),
            tag_add: p(&cfg.tag_add, &d.tag_add),
            link: p(&cfg.link, &d.link),
            select: p(&cfg.select, &d.select),
            next_pane: p(&cfg.next_pane, &d.next_pane),
            prev_pane: p(&cfg.prev_pane, &d.prev_pane),
            tab_tasks: p(&cfg.tab_tasks, &d.tab_tasks),
            tab_notes: p(&cfg.tab_notes, &d.tab_notes),
            tab_docs: p(&cfg.tab_docs, &d.tab_docs),
            activity: p(&cfg.activity, &d.activity),
            cycle_scope: p(&cfg.cycle_scope, &d.cycle_scope),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_match_various_bindings() {
        let space = KeyBind::parse("Space").unwrap();
        assert!(space.matches(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
        assert_eq!(space.label(), "Space");

        let triage = KeyBind::parse("T").unwrap();
        assert!(triage.matches(KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT)));
        assert!(triage.matches(KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE)));
        assert!(!triage.matches(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE)));

        let ctrl_q = KeyBind::parse("Ctrl+q").unwrap();
        assert!(ctrl_q.matches(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)));
        assert_eq!(ctrl_q.label(), "Ctrl+q");

        let backtab = KeyBind::parse("BackTab").unwrap();
        assert!(backtab.matches(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)));
        assert!(backtab.matches(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE)));
    }

    #[test]
    fn invalid_override_falls_back_to_default() {
        let cfg = TuiKeybindsConfig {
            capture: "NotARealKeyName".to_string(),
            ..Default::default()
        };
        let km = KeyMap::from_config(&cfg);
        assert_eq!(km.capture, KeyBind::parse("n").unwrap());
    }
}
