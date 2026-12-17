use braint_proto::EntryKind;
use ratatui::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub name: &'static str,
    pub accent: Color,
    pub secondary: Color,
    pub border_dim: Color,
    pub border_focus: Color,
    pub status_open: Color,
    pub status_done: Color,
    pub status_blocked: Color,
    pub status_cancelled: Color,
    pub status_doing: Color,
    /// Bright accent for border-glow high point.
    pub glow_hi: Color,
    /// Dim accent for border-glow low point.
    pub glow_lo: Color,
}

impl Theme {
    pub fn from_name(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "gruvbox" => GRUVBOX,
            "nord" => NORD,
            _ => VIOLET,
        }
    }

    pub fn status_color(&self, status: &str) -> Color {
        match status {
            "done" => self.status_done,
            "blocked" => self.status_blocked,
            "cancelled" => self.status_cancelled,
            "doing" | "in_progress" => self.status_doing,
            _ => self.status_open,
        }
    }

    pub fn kind_color(&self, kind: EntryKind) -> Color {
        match kind {
            EntryKind::Idea => self.accent,
            EntryKind::Task => self.secondary,
            EntryKind::Note => Color::Yellow,
        }
    }
}

pub const VIOLET: Theme = Theme {
    name: "violet",
    accent: Color::LightMagenta,
    secondary: Color::Blue,
    border_dim: Color::DarkGray,
    border_focus: Color::Rgb(245, 75, 255),
    status_open: Color::Green,
    status_done: Color::DarkGray,
    status_blocked: Color::Yellow,
    status_cancelled: Color::DarkGray,
    status_doing: Color::Cyan,
    glow_hi: Color::LightMagenta,
    glow_lo: Color::Magenta,
};

pub const GRUVBOX: Theme = Theme {
    name: "gruvbox",
    accent: Color::Yellow,
    secondary: Color::Green,
    border_dim: Color::DarkGray,
    border_focus: Color::Rgb(255, 210, 60),
    status_open: Color::Green,
    status_done: Color::DarkGray,
    status_blocked: Color::Magenta,
    status_cancelled: Color::DarkGray,
    status_doing: Color::Cyan,
    glow_hi: Color::LightYellow,
    glow_lo: Color::Yellow,
};

pub const NORD: Theme = Theme {
    name: "nord",
    accent: Color::Cyan,
    secondary: Color::Blue,
    border_dim: Color::DarkGray,
    border_focus: Color::Rgb(80, 245, 255),
    status_open: Color::Cyan,
    status_done: Color::DarkGray,
    status_blocked: Color::Yellow,
    status_cancelled: Color::DarkGray,
    status_doing: Color::Blue,
    glow_hi: Color::LightCyan,
    glow_lo: Color::Cyan,
};

pub fn status_glyph(status: &str) -> &'static str {
    match status {
        "done" => "✓",
        "blocked" => "⊘",
        "cancelled" => "✗",
        "doing" | "in_progress" => "◐",
        _ => "●",
    }
}

pub fn kind_badge(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Idea => "idea",
        EntryKind::Task => "task",
        EntryKind::Note => "note",
    }
}

pub fn time_ago(ts_ms: u64) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    if now_ms <= ts_ms {
        return "now".to_string();
    }
    let diff = (now_ms - ts_ms) / 1000;
    if diff < 60 {
        "now".to_string()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86400 {
        format!("{}h", diff / 3600)
    } else if diff < 86400 * 30 {
        format!("{}d", diff / 86400)
    } else {
        "old".to_string()
    }
}
