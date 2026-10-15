//! This client's own preferences, persisted as JSON.
//!
//! Unigram splits the same surface in two — `SettingsService` for local
//! preferences, TDLib calls for account settings — and that split matters
//! here too: these are ours to persist, everything in `account.rs` is server
//! state that must be read back rather than assumed
//! (`subsystem-application-state.md`, `design-lessons.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::account::NetworkKind;
use crate::shortcuts::Overrides;
use crate::types::UserId;
use tg_i18n::t;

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

    pub fn label(self) -> String {
        match self {
            Verbosity::Quiet => t!("core-verbosity-quiet"),
            Verbosity::Important => t!("core-verbosity-important"),
            Verbosity::Verbose => t!("core-verbosity-verbose"),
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

/// A remembered media device. An empty `id` means "follow the system
/// default"; the display name is retained so Settings can explain a device
/// that has since been unplugged without silently discarding the choice.
///
/// The id is the identifier the platform itself uses — a PulseAudio node
/// name, an ALSA PCM such as `hw:1,0`, or a V4L2 path — rather than any one
/// backend's descriptor. That is what lets a single choice reach every media
/// backend in the app: GStreamer resolves it as an element property, NTgCalls
/// as one of its enumerated devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct DevicePreference {
    pub name: String,
    pub id: String,
}

impl DevicePreference {
    /// True when the user has expressed no preference, so each backend should
    /// follow whatever the system is currently routing to.
    pub fn follows_system(&self) -> bool {
        self.id.is_empty()
    }
}

/// Accepts the shape written by versions that stored NTgCalls' opaque
/// descriptor instead of a plain id, so upgrading does not quietly reset the
/// user's devices back to the system default.
impl<'de> Deserialize<'de> for DevicePreference {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Stored {
            name: String,
            id: String,
            metadata: String,
        }
        let stored = Stored::deserialize(deserializer)?;
        let id = if stored.id.is_empty() {
            id_from_legacy_metadata(&stored.metadata)
        } else {
            stored.id
        };
        Ok(DevicePreference {
            name: stored.name,
            id,
        })
    }
}

/// NTgCalls serializes a device descriptor as `{"id": …}` — and, for Linux
/// cameras in 2.2.5, as the two-item array `["id", …]`. Both appear in
/// settings files written before devices became an application-wide choice.
fn id_from_legacy_metadata(metadata: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(metadata) else {
        return String::new();
    };
    let id = match &value {
        serde_json::Value::Object(fields) => fields.get("id"),
        serde_json::Value::Array(items)
            if items.first().and_then(serde_json::Value::as_str) == Some("id") =>
        {
            items.get(1)
        }
        _ => None,
    };
    id.and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

impl ColorScheme {
    pub const ALL: [ColorScheme; 3] = [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];

    pub fn label(self) -> String {
        match self {
            ColorScheme::System => t!("core-color-scheme-system"),
            ColorScheme::Light => t!("core-color-scheme-light"),
            ColorScheme::Dark => t!("core-color-scheme-dark"),
        }
    }
}

/// The playback rates a voice message steps through, slowest first. Telegram
/// clients offer 0.5×/1×/1.5×/2×; the quarter steps in between are here
/// because stepping is the only way a keyboard user reaches a rate at all,
/// and a four-value ladder is too coarse to tune speech to.
pub const PLAYBACK_SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// Snaps an arbitrary rate to the nearest offered step, so a hand-edited
/// settings file cannot produce a speed the keyboard cannot get back from.
pub fn nearest_playback_speed(rate: f64) -> f64 {
    if !rate.is_finite() {
        return 1.0;
    }
    PLAYBACK_SPEEDS
        .iter()
        .copied()
        .min_by(|a, b| {
            (a - rate)
                .abs()
                .partial_cmp(&(b - rate).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(1.0)
}

/// The step above or below `rate`, or `None` at the end of the ladder.
pub fn step_playback_speed(rate: f64, faster: bool) -> Option<f64> {
    let current = nearest_playback_speed(rate);
    let index = PLAYBACK_SPEEDS.iter().position(|s| *s == current)?;
    let next = if faster {
        index.checked_add(1)?
    } else {
        index.checked_sub(1)?
    };
    PLAYBACK_SPEEDS.get(next).copied()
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
    /// Split view: open each conversation in a window of its own rather than
    /// in the shell's content pane. The point is keyboard containment — a
    /// separate window is the only container Tab cannot walk out of, so the
    /// conversation's own controls are all focus can reach until Escape
    /// closes it (`interaction::ConversationHost`).
    pub split_view: bool,
    /// The rate a voice message starts playing at; Shift+Left/Right change
    /// it for the message in hand without changing this default.
    pub voice_playback_speed: f64,
    /// Output level the media windows open at, 1.0 being the file's own.
    /// Up and Down in a player change it, and the change is the preference:
    /// a level chosen once is a level chosen for the next file too, the same
    /// way the playback rate is. It is the player's own gain and never the
    /// machine's output level, which the screen reader shares.
    pub media_volume: f64,
    /// The microphone every part of the app records through: calls and voice
    /// messages alike. A live call can still be switched to another device
    /// from the call window without altering this preference.
    #[serde(alias = "call_microphone")]
    pub audio_input: DevicePreference,
    /// The speaker every part of the app plays through: calls, voice
    /// messages, media playback and cues.
    #[serde(alias = "call_speaker")]
    pub audio_output: DevicePreference,
    /// The camera new video calls use. Unlike the two above it has no
    /// meaning outside a call, so it stays a call preference.
    pub call_camera: DevicePreference,
    /// The keyboard shortcuts the user changed, and nothing else — every
    /// command left alone follows its default (`shortcuts::Overrides`).
    pub shortcuts: Overrides,
    /// The auto-download switches as this client last wrote them.
    pub auto_download: AutoDownloadChoices,
    /// The interface language the user chose in Settings, as a catalog code
    /// (`"en"`, `"tr"`). `None` until they choose one: the system's locale
    /// decides until then, and an explicit choice overrides it from then on
    /// (`tg_i18n::resolve`).
    pub language: Option<String>,
}

/// Auto-download switches as last written, per account and network kind.
///
/// TDLib takes these (`setAutoDownloadSettings`) but cannot give them back —
/// it offers only presets (`getAutoDownloadSettingsPresets`) — so a switch
/// drawn from the server can only ever show a guess. Unigram keeps what it
/// wrote (`SettingsService.AutoDownload`) and so does this: the switch shows
/// the last answer that the server accepted, and a preset only until there
/// is one. Keyed by the account's Telegram user id, because the setting
/// belongs to an account while this file is shared by all of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AutoDownloadChoices(BTreeMap<String, bool>);

impl AutoDownloadChoices {
    fn key(user_id: UserId, network: NetworkKind) -> String {
        format!("{user_id}:{}", network.id())
    }

    pub fn get(&self, user_id: UserId, network: NetworkKind) -> Option<bool> {
        self.0.get(&Self::key(user_id, network)).copied()
    }

    pub fn set(&mut self, user_id: UserId, network: NetworkKind, enabled: bool) {
        self.0.insert(Self::key(user_id, network), enabled);
    }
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
            split_view: false,
            voice_playback_speed: 1.0,
            media_volume: 1.0,
            audio_input: DevicePreference::default(),
            audio_output: DevicePreference::default(),
            call_camera: DevicePreference::default(),
            shortcuts: Overrides::default(),
            auto_download: AutoDownloadChoices::default(),
            language: None,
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
        self.voice_playback_speed = nearest_playback_speed(self.voice_playback_speed);
        if !self.media_volume.is_finite() {
            self.media_volume = 1.0;
        }
        self.media_volume = self.media_volume.clamp(0.0, 1.0);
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

    /// Writes the sanitized form. serde_json writes a non-finite float as
    /// `null`, which does not read back as one, and `load` answers an
    /// unreadable file with every preference at its default — so a NaN in
    /// one field would reset all of them at the next start. A serialization
    /// failure is returned rather than written as an empty file, which would
    /// do the same.
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(&self.clone().sanitized())
            .map_err(std::io::Error::other)?;
        crate::persist::write_atomic(&Self::path(data_dir), text.as_bytes())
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
            split_view: true,
            voice_playback_speed: 1.5,
            media_volume: 0.5,
            audio_input: DevicePreference {
                name: "Studio microphone".into(),
                id: "alsa_input.usb-studio".into(),
            },
            audio_output: DevicePreference::default(),
            call_camera: DevicePreference::default(),
            shortcuts: {
                let mut shortcuts = Overrides::default();
                shortcuts.assign(
                    crate::shortcuts::Command::Reply,
                    crate::shortcuts::Chord::parse("<Control>k").expect("chord"),
                );
                shortcuts
            },
            auto_download: {
                let mut choices = AutoDownloadChoices::default();
                choices.set(42, NetworkKind::Mobile, false);
                choices
            },
            language: Some("tr".into()),
        };
        settings.save(&dir).expect("settings saved");
        assert_eq!(AppSettings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file written before the language setting existed reads as "never
    /// chosen", so the system's locale keeps deciding.
    #[test]
    fn an_older_file_has_no_language_choice() {
        let settings: AppSettings =
            serde_json::from_str(r#"{"sound_cues": false}"#).expect("older file reads");
        assert_eq!(settings.language, None);
        assert!(!settings.sound_cues);
    }

    /// Each account keeps its own answer for each network: the file is
    /// shared by every account, the setting is not.
    #[test]
    fn auto_download_choices_are_per_account_and_per_network() {
        let mut choices = AutoDownloadChoices::default();
        assert_eq!(choices.get(1, NetworkKind::WiFi), None);
        choices.set(1, NetworkKind::WiFi, false);
        choices.set(2, NetworkKind::WiFi, true);
        assert_eq!(choices.get(1, NetworkKind::WiFi), Some(false));
        assert_eq!(choices.get(2, NetworkKind::WiFi), Some(true));
        assert_eq!(choices.get(1, NetworkKind::Mobile), None);
    }

    #[test]
    fn a_non_finite_value_does_not_reset_every_other_preference() {
        // serde_json writes NaN as `null`, `null` does not read back as an
        // f64, and an unreadable file loads as all defaults.
        let dir = std::env::temp_dir().join(format!("lingram-nan-{}", std::process::id()));
        let settings = AppSettings {
            sound_cues: false,
            split_view: true,
            font_scale: f64::NAN,
            media_volume: f64::INFINITY,
            ..AppSettings::default()
        };
        settings.save(&dir).expect("settings saved");
        let loaded = AppSettings::load(&dir);
        assert!(!loaded.sound_cues);
        assert!(loaded.split_view);
        assert_eq!(loaded.font_scale, 1.0);
        assert_eq!(loaded.media_volume, 1.0);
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

    /// Split view is off by default: the shell's own split view is what a
    /// user gets until they ask for a separate conversation window.
    #[test]
    fn split_view_is_off_until_it_is_asked_for() {
        assert!(!AppSettings::default().split_view);
    }

    /// The volume a player opens at is the one the last player was left at,
    /// so a hand-edited or future file cannot produce a level the keyboard
    /// cannot get back from — or a silent one that reads as a broken player.
    #[test]
    fn media_volume_is_clamped_to_a_level_a_player_can_use() {
        let clamp = |value: f64| {
            AppSettings {
                media_volume: value,
                ..AppSettings::default()
            }
            .sanitized()
            .media_volume
        };
        assert_eq!(clamp(f64::NAN), 1.0);
        assert_eq!(clamp(4.0), 1.0);
        assert_eq!(clamp(-1.0), 0.0);
        assert_eq!(clamp(0.5), 0.5);
        assert_eq!(AppSettings::default().media_volume, 1.0);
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

    #[test]
    fn a_playback_speed_off_the_ladder_snaps_onto_it() {
        // Otherwise Shift+Left/Right would have nothing to step from.
        assert_eq!(nearest_playback_speed(1.3), 1.25);
        assert_eq!(nearest_playback_speed(9.0), 2.0);
        assert_eq!(nearest_playback_speed(f64::NAN), 1.0);

        let dir = std::env::temp_dir().join(format!("lingram-speed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(AppSettings::path(&dir), r#"{"voice_playback_speed": 3.7}"#).expect("write");
        assert_eq!(AppSettings::load(&dir).voice_playback_speed, 2.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn call_only_device_choices_survive_becoming_application_wide() {
        // Files written before this setting applied outside calls carry the
        // old key and NTgCalls' own descriptor. Losing either would silently
        // move the user back to the system default.
        let dir = std::env::temp_dir().join(format!("lingram-devices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            AppSettings::path(&dir),
            r#"{
                "call_microphone": {"name": "Headset", "metadata": "{\"is_microphone\":true,\"id\":\"alsa_input.headset\"}"},
                "call_speaker": {"name": "Speakers", "metadata": "{\"is_microphone\":false,\"id\":\"alsa_output.speakers\"}"},
                "call_camera": {"name": "Webcam", "metadata": "[\"id\",\"/dev/video0\"]"}
            }"#,
        )
        .expect("write");

        let loaded = AppSettings::load(&dir);
        assert_eq!(loaded.audio_input.name, "Headset");
        assert_eq!(loaded.audio_input.id, "alsa_input.headset");
        assert_eq!(loaded.audio_output.id, "alsa_output.speakers");
        assert_eq!(loaded.call_camera.id, "/dev/video0");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_device_descriptor_falls_back_to_the_system_default() {
        let dir = std::env::temp_dir().join(format!("lingram-device-junk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            AppSettings::path(&dir),
            r#"{"call_speaker": {"name": "Gone", "metadata": "not json"}}"#,
        )
        .expect("write");

        let loaded = AppSettings::load(&dir);
        assert_eq!(loaded.audio_output.name, "Gone");
        assert!(loaded.audio_output.follows_system());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stepping_stops_at_the_ends_of_the_ladder() {
        assert_eq!(step_playback_speed(1.0, true), Some(1.25));
        assert_eq!(step_playback_speed(1.0, false), Some(0.75));
        assert_eq!(step_playback_speed(2.0, true), None);
        assert_eq!(step_playback_speed(0.25, false), None);
    }
}
