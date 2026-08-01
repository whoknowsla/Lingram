//! This client's own preferences, persisted as JSON.
//!
//! Unigram splits the same surface in two — `SettingsService` for local
//! preferences, TDLib calls for account settings — and that split matters
//! here too: these are ours to persist, everything in `account.rs` is server
//! state that must be read back rather than assumed
//! (`subsystem-application-state.md`, `design-lessons.md`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How much the client says out loud. The tiers come from the announcement
/// policy matrix (`accessibility-observations.md §6`), which prescribes a
/// user-selectable verbosity with "important" as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Verbosity {
    /// Errors and things the user just asked for. Nothing ambient.
    Quiet,
    /// Adds incoming messages, connection loss, draft restore, jump results.
    #[default]
    Important,
    /// Adds the low-priority confirmations ("Copied", "Selected").
    Verbose,
}

impl Verbosity {
    pub const ALL: [Verbosity; 3] = [Verbosity::Quiet, Verbosity::Important, Verbosity::Verbose];

    pub fn label(self) -> &'static str {
        match self {
            Verbosity::Quiet => "Quiet — only errors and what I ask for",
            Verbosity::Important => "Important — new messages, errors, drafts",
            Verbosity::Verbose => "Verbose — also confirmations like “Copied”",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

impl ColorScheme {
    pub const ALL: [ColorScheme; 3] = [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ColorScheme::System => "Follow the system",
            ColorScheme::Light => "Light",
            ColorScheme::Dark => "Dark",
        }
    }
}

/// Preferences owned by this client. Serialized as JSON; unknown fields are
/// ignored and missing ones take their default, so an older or newer file
/// never costs the user their settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Play Telegram's send/receive cues.
    pub sound_cues: bool,
    /// Announcement verbosity tier.
    pub verbosity: Verbosity,
    pub color_scheme: ColorScheme,
    /// Multiplier applied to message text (1.0 = the system size).
    pub font_scale: f64,
    /// Enter sends the message; when false, Enter inserts a newline and
    /// Ctrl+Enter sends.
    pub send_by_enter: bool,
    /// Mark messages as read while scrolling past them.
    pub mark_read_on_scroll: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            sound_cues: true,
            verbosity: Verbosity::default(),
            color_scheme: ColorScheme::default(),
            font_scale: 1.0,
            send_by_enter: true,
            mark_read_on_scroll: true,
        }
    }
}

/// Clamps values that would make the UI unusable if a hand-edited file (or a
/// future version) carried something silly.
impl AppSettings {
    pub const FONT_SCALE_RANGE: (f64, f64) = (0.8, 2.0);

    fn sanitized(mut self) -> Self {
        let (min, max) = Self::FONT_SCALE_RANGE;
        if !self.font_scale.is_finite() {
            self.font_scale = 1.0;
        }
        self.font_scale = self.font_scale.clamp(min, max);
        self
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// Reads the file, falling back to defaults for anything missing or
    /// unreadable — settings are never a reason to fail to start.
    pub fn load(data_dir: &Path) -> AppSettings {
        let path = Self::path(data_dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return AppSettings::default();
        };
        match serde_json::from_str::<AppSettings>(&text) {
            Ok(settings) => settings.sanitized(),
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "settings file unreadable, using defaults");
                AppSettings::default()
            }
        }
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        std::fs::write(Self::path(data_dir), text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_round_trip_through_disk() {
        let dir = std::env::temp_dir().join(format!("lingram-settings-{}", std::process::id()));
        let settings = AppSettings {
            sound_cues: false,
            verbosity: Verbosity::Verbose,
            color_scheme: ColorScheme::Dark,
            font_scale: 1.4,
            send_by_enter: false,
            mark_read_on_scroll: false,
        };
        settings.save(&dir).expect("settings saved");
        assert_eq!(AppSettings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_or_broken_file_yields_defaults() {
        let missing = std::env::temp_dir().join("lingram-does-not-exist-hopefully");
        assert_eq!(AppSettings::load(&missing), AppSettings::default());

        let dir = std::env::temp_dir().join(format!("lingram-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(AppSettings::path(&dir), "{ not json").expect("write");
        assert_eq!(AppSettings::load(&dir), AppSettings::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn partial_file_keeps_defaults_for_the_rest() {
        let dir = std::env::temp_dir().join(format!("lingram-partial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            AppSettings::path(&dir),
            r#"{"sound_cues": false, "unknown_future_key": 3}"#,
        )
        .expect("write");
        let loaded = AppSettings::load(&dir);
        assert!(!loaded.sound_cues);
        assert_eq!(loaded.verbosity, Verbosity::Important);
        assert_eq!(loaded.font_scale, 1.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn absurd_font_scale_is_clamped() {
        let dir = std::env::temp_dir().join(format!("lingram-scale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(AppSettings::path(&dir), r#"{"font_scale": 99.0}"#).expect("write");
        assert_eq!(AppSettings::load(&dir).font_scale, 2.0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
