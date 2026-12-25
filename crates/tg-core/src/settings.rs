//! This client's own preferences, persisted as JSON.
//!
//! Settings are split in two — this file for local preferences, TDLib calls
//! for account settings — and the split matters: these are ours to persist,
//! everything in `account.rs` is server state that must be read back rather
//! than assumed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::account::NetworkKind;
use crate::contacts::ContactSort;
use crate::localtime::HourCycle;
use crate::shortcuts::Overrides;
use crate::types::UserId;
use tg_i18n::t;

/// How much the client says out loud. The tiers come from the announcement
/// policy: a user-selectable verbosity with "important" as the default.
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

/// Which clock times of day are written and read out in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TimeFormat {
    /// Whatever the desktop, or failing that the locale, uses.
    #[default]
    System,
    TwelveHour,
    TwentyFourHour,
}

impl TimeFormat {
    pub const ALL: [TimeFormat; 3] = [
        TimeFormat::System,
        TimeFormat::TwelveHour,
        TimeFormat::TwentyFourHour,
    ];

    pub fn label(self) -> String {
        match self {
            TimeFormat::System => t!("core-time-format-system"),
            TimeFormat::TwelveHour => t!("core-time-format-twelve-hour"),
            TimeFormat::TwentyFourHour => t!("core-time-format-twenty-four-hour"),
        }
    }

    /// The clock in force, `system` being the one the system uses
    /// ([`HourCycle::of_system`]).
    pub fn hour_cycle(self, system: HourCycle) -> HourCycle {
        match self {
            TimeFormat::System => system,
            TimeFormat::TwelveHour => HourCycle::Twelve,
            TimeFormat::TwentyFourHour => HourCycle::TwentyFour,
        }
    }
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
/// ignored, and a field that is missing *or unreadable* takes its default
/// while every other field keeps its value — so an older or newer file
/// never costs the user their settings. See the hand-written `Deserialize`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppSettings {
    /// Play Telegram's send/receive cues.
    pub sound_cues: bool,
    /// Announcement verbosity tier.
    pub verbosity: Verbosity,
    pub color_scheme: ColorScheme,
    /// The clock times of day are written in: 12-hour, 24-hour, or the
    /// system's.
    pub time_format: TimeFormat,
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
    /// from the call window without altering this preference. Read from
    /// `call_microphone` in files written before it was application-wide.
    pub audio_input: DevicePreference,
    /// The speaker every part of the app plays through: calls, voice
    /// messages, media playback and cues. Formerly `call_speaker`.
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
    /// The order the Contacts tab lists people in.
    pub contacts_sort: ContactSort,
    /// Join video chats with the microphone on rather than muted. Off by
    /// default: a microphone that goes live on joining is the surprise this
    /// client most wants to avoid. A chat whose administrators mute new
    /// participants keeps this account muted regardless.
    pub join_video_chats_unmuted: bool,
}

/// Each field on its own: one value this version cannot read — a colour
/// scheme a newer version added, a field whose type changed, `null` — takes
/// that field's default and nothing else. Deriving it let any one of those
/// fail the whole file, and `load` then started every preference over.
///
/// The destructuring below has no `..`, so a new field does not compile
/// until it is read here too.
impl<'de> Deserialize<'de> for AppSettings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        let mut settings = AppSettings::default();
        let AppSettings {
            sound_cues,
            verbosity,
            color_scheme,
            time_format,
            font_scale,
            send_by_enter,
            mark_read_on_scroll,
            split_view,
            voice_playback_speed,
            media_volume,
            audio_input,
            audio_output,
            call_camera,
            shortcuts,
            auto_download,
            language,
            contacts_sort,
            join_video_chats_unmuted,
        } = &mut settings;
        read_field(&fields, &["sound_cues"], sound_cues);
        read_field(&fields, &["verbosity"], verbosity);
        read_field(&fields, &["color_scheme"], color_scheme);
        read_field(&fields, &["time_format"], time_format);
        read_field(&fields, &["font_scale"], font_scale);
        read_field(&fields, &["send_by_enter"], send_by_enter);
        read_field(&fields, &["mark_read_on_scroll"], mark_read_on_scroll);
        read_field(&fields, &["split_view"], split_view);
        read_field(&fields, &["voice_playback_speed"], voice_playback_speed);
        read_field(&fields, &["media_volume"], media_volume);
        // The current name first: a file holding both — the old key left
        // beside the new — is the new one's.
        read_field(&fields, &["audio_input", "call_microphone"], audio_input);
        read_field(&fields, &["audio_output", "call_speaker"], audio_output);
        read_field(&fields, &["call_camera"], call_camera);
        read_field(&fields, &["shortcuts"], shortcuts);
        read_field(&fields, &["auto_download"], auto_download);
        read_field(&fields, &["language"], language);
        read_field(&fields, &["contacts_sort"], contacts_sort);
        read_field(
            &fields,
            &["join_video_chats_unmuted"],
            join_video_chats_unmuted,
        );
        Ok(settings)
    }
}

/// Reads the first of `keys` the file has into `slot`. A value of the wrong
/// shape leaves the default in place, and says which field it was.
fn read_field<T: serde::de::DeserializeOwned>(
    fields: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
    slot: &mut T,
) {
    let Some((key, value)) = keys
        .iter()
        .find_map(|key| fields.get(*key).map(|value| (*key, value)))
    else {
        return;
    };
    match T::deserialize(value) {
        Ok(read) => *slot = read,
        Err(e) => {
            tracing::warn!(field = key, error = %e, "a setting is unreadable; using its default")
        }
    }
}

/// Auto-download switches as last written, per account and network kind.
///
/// TDLib takes these (`setAutoDownloadSettings`) but cannot give them back —
/// it offers only presets (`getAutoDownloadSettingsPresets`) — so a switch
/// drawn from the server can only ever show a guess. What was written is
/// kept here instead: the switch shows the last answer that the server
/// accepted, and a preset only until there is one. Keyed by the account's
/// Telegram user id, because the setting belongs to an account while this
/// file is shared by all of them.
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
            time_format: TimeFormat::default(),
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
            contacts_sort: ContactSort::default(),
            join_video_chats_unmuted: false,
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
        // Silence is in range: Down reaches it in a player, Up comes back
        // from it, and the level left is the level the next player opens at.
        self.media_volume = self.media_volume.clamp(0.0, 1.0);
        self
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// Reads the file, falling back to defaults for anything missing or
    /// unreadable — settings are never a reason to fail to start.
    ///
    /// No file is the one silent case. A file that is there and cannot be
    /// read — no permission, not UTF-8, not a JSON object — is moved aside
    /// before the defaults are used, because the next `save` replaces
    /// `settings.json` atomically and would otherwise destroy every
    /// preference in it for good. The copy keeps its contents for whoever
    /// can mend it; the rename needs the same directory access the next save
    /// would, so a file that could not be moved is one that save cannot
    /// replace either.
    pub fn load(data_dir: &Path) -> AppSettings {
        let path = Self::path(data_dir);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return AppSettings::default(),
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "settings file unreadable, using defaults");
                set_aside_unreadable(&path);
                return AppSettings::default();
            }
        };
        match serde_json::from_str::<AppSettings>(&text) {
            Ok(settings) => settings.sanitized(),
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "settings file unreadable, using defaults");
                set_aside_unreadable(&path);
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

/// Moves an unreadable settings file out of the way of the next save, to
/// `settings.json.unreadable-<seconds>`: a name of its own each time, so a
/// second bad file never replaces the first one's copy.
fn set_aside_unreadable(path: &Path) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    set_aside_unreadable_at(path, stamp);
}

/// [`set_aside_unreadable`] with the clock read already, so a test can make
/// two bad starts happen within the same second.
///
/// The seconds alone do not make the name unique — two bad starts within
/// one second, or a clock set back, arrive at a name already taken, and a
/// rename onto it would replace the copy kept there. So a taken name moves
/// on to `…-<seconds>-1`, `-2` and so on, until one is free.
fn set_aside_unreadable_at(path: &Path, stamp: u64) {
    /// Far more bad starts than one second, or one clock, can hold.
    const ATTEMPTS: u32 = 1000;
    let base = path.file_name().unwrap_or_default();
    for attempt in 0..ATTEMPTS {
        let mut name = base.to_os_string();
        name.push(format!(".unreadable-{stamp}"));
        if attempt > 0 {
            name.push(format!("-{attempt}"));
        }
        let kept = path.with_file_name(name);
        match std::fs::symlink_metadata(&kept) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            // A name that cannot be looked at cannot be known to be free.
            Err(e) => {
                tracing::warn!(error = %e, "could not move the unreadable settings file aside");
                return;
            }
        }
        match std::fs::rename(path, &kept) {
            Ok(()) => tracing::warn!(path = %kept.display(), "kept the unreadable settings file"),
            Err(e) => {
                tracing::warn!(error = %e, "could not move the unreadable settings file aside")
            }
        }
        return;
    }
    tracing::warn!("could not move the unreadable settings file aside: every name is taken");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty directory of this test's own, so no stale `settings.json` in
    /// the shared temporary directory can decide what a test loads.
    fn scratch(tag: &str) -> crate::private_files::Scratch {
        crate::private_files::Scratch::new(&format!("settings-{tag}"))
    }

    /// Every preference away from its default, so a field that does not
    /// survive a write and a read comes back looking different.
    fn every_field_changed() -> AppSettings {
        AppSettings {
            sound_cues: false,
            verbosity: Verbosity::Verbose,
            color_scheme: ColorScheme::Dark,
            time_format: TimeFormat::TwelveHour,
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
            audio_output: DevicePreference {
                name: "Desk speakers".into(),
                id: "alsa_output.usb-desk".into(),
            },
            call_camera: DevicePreference {
                name: "Webcam".into(),
                id: "/dev/video0".into(),
            },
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
            contacts_sort: ContactSort::LastSeen,
            join_video_chats_unmuted: true,
        }
    }

    #[test]
    fn settings_round_trip_through_disk() {
        let dir = scratch("round-trip");
        let settings = every_field_changed();
        settings.save(&dir).expect("settings saved");
        assert_eq!(AppSettings::load(&dir), settings);
    }

    /// `Serialize` is derived and `Deserialize` names each key by hand, so a
    /// key spelt differently in the two compiles and quietly loses that
    /// preference at every start. Each key written must be a key read.
    #[test]
    fn every_key_written_is_a_key_read() {
        let written = serde_json::to_value(every_field_changed()).expect("serializes");
        let fields = written.as_object().expect("settings are an object");
        for (key, value) in fields {
            let mut one = serde_json::Map::new();
            one.insert(key.clone(), value.clone());
            let read: AppSettings =
                serde_json::from_value(serde_json::Value::Object(one)).expect("reads");
            assert_ne!(
                read,
                AppSettings::default(),
                "`{key}` is written but never read back"
            );
        }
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

    /// Out of the box, and for a file written before the setting existed,
    /// the system's clock is used; a choice holds whatever the system says.
    #[test]
    fn times_follow_the_systems_clock_until_one_is_chosen() {
        use HourCycle::{Twelve, TwentyFour};
        let older: AppSettings =
            serde_json::from_str(r#"{"sound_cues": false}"#).expect("older file reads");
        assert_eq!(older.time_format, TimeFormat::System);
        for system in [Twelve, TwentyFour] {
            assert_eq!(TimeFormat::System.hour_cycle(system), system);
            assert_eq!(TimeFormat::TwelveHour.hour_cycle(system), Twelve);
            assert_eq!(TimeFormat::TwentyFourHour.hour_cycle(system), TwentyFour);
        }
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
        let dir = scratch("nan");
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
    }

    #[test]
    fn missing_or_broken_file_yields_defaults() {
        // Inside a directory of this run's own, so nobody else's file can be
        // there to find.
        let parent = scratch("missing");
        assert_eq!(
            AppSettings::load(&parent.join("absent")),
            AppSettings::default()
        );

        let dir = scratch("broken");
        std::fs::write(AppSettings::path(&dir), "{ not json").expect("write");
        assert_eq!(AppSettings::load(&dir), AppSettings::default());
    }

    /// The next save replaces `settings.json` whole. A file that could not
    /// be read is therefore kept under another name first, or the save that
    /// follows a bad start destroys every preference in it.
    #[test]
    fn an_unreadable_file_is_kept_before_defaults_can_replace_it() {
        let dir = scratch("kept");
        let path = AppSettings::path(&dir);
        std::fs::write(&path, "{ \"sound_cues\": false, oops").expect("write");

        assert_eq!(AppSettings::load(&dir), AppSettings::default());
        AppSettings::default().save(&dir).expect("saved");
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.unreadable-")
            })
            .collect();
        assert_eq!(kept.len(), 1, "the unreadable file was not kept");
        assert_eq!(
            std::fs::read_to_string(kept[0].path()).expect("read"),
            "{ \"sound_cues\": false, oops"
        );
    }

    /// Two bad starts within one second — or a clock set back — reach the
    /// same stamp, and the second copy must not replace the first.
    #[test]
    fn a_second_bad_file_in_the_same_second_keeps_the_first_ones_copy() {
        let dir = scratch("same-second");
        let path = AppSettings::path(&dir);
        for contents in ["first, oops", "second, oops", "third, oops"] {
            std::fs::write(&path, contents).expect("write");
            set_aside_unreadable_at(&path, 1_700_000_000);
            assert!(!path.exists(), "{contents:?} was not moved aside");
        }
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).expect(name);
        assert_eq!(read("settings.json.unreadable-1700000000"), "first, oops");
        assert_eq!(
            read("settings.json.unreadable-1700000000-1"),
            "second, oops"
        );
        assert_eq!(read("settings.json.unreadable-1700000000-2"), "third, oops");
    }

    /// One value this version cannot read costs that value, not the file.
    #[test]
    fn one_unreadable_value_keeps_every_other_preference() {
        let loaded: AppSettings = serde_json::from_str(
            r#"{
                "sound_cues": false,
                "color_scheme": "high-contrast",
                "verbosity": "verbose",
                "font_scale": "large",
                "media_volume": null,
                "split_view": true
            }"#,
        )
        .expect("a newer file still reads");
        assert!(!loaded.sound_cues);
        assert_eq!(loaded.color_scheme, ColorScheme::default());
        assert_eq!(loaded.verbosity, Verbosity::Verbose);
        assert_eq!(loaded.font_scale, 1.0);
        assert_eq!(loaded.media_volume, 1.0);
        assert!(loaded.split_view);
    }

    /// A file with both the old device key and the new one is not a
    /// duplicate-field error that resets everything; the new key wins.
    #[test]
    fn the_current_device_key_wins_over_the_old_one() {
        let loaded: AppSettings = serde_json::from_str(
            r#"{
                "sound_cues": false,
                "call_microphone": {"name": "Old", "id": "alsa_input.old"},
                "audio_input": {"name": "New", "id": "alsa_input.new"}
            }"#,
        )
        .expect("both keys read");
        assert!(!loaded.sound_cues);
        assert_eq!(loaded.audio_input.id, "alsa_input.new");
    }

    /// Split view is off by default: the shell's own split view is what a
    /// user gets until they ask for a separate conversation window.
    #[test]
    fn split_view_is_off_until_it_is_asked_for() {
        assert!(!AppSettings::default().split_view);
    }

    /// The volume a player opens at is the one the last player was left at,
    /// so a hand-edited or future file cannot produce a level the keyboard
    /// cannot get back from. Silence is such a level: the player's own Down
    /// reaches it, and Up steps back out of it.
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
        let dir = scratch("partial");
        std::fs::write(
            AppSettings::path(&dir),
            r#"{"sound_cues": false, "unknown_future_key": 3}"#,
        )
        .expect("write");
        let loaded = AppSettings::load(&dir);
        assert!(!loaded.sound_cues);
        assert_eq!(loaded.verbosity, Verbosity::Important);
        assert_eq!(loaded.font_scale, 1.0);
    }

    #[test]
    fn absurd_font_scale_is_clamped() {
        let dir = scratch("scale");
        std::fs::write(AppSettings::path(&dir), r#"{"font_scale": 99.0}"#).expect("write");
        assert_eq!(AppSettings::load(&dir).font_scale, 2.0);
    }

    #[test]
    fn a_playback_speed_off_the_ladder_snaps_onto_it() {
        // Otherwise Shift+Left/Right would have nothing to step from.
        assert_eq!(nearest_playback_speed(1.3), 1.25);
        assert_eq!(nearest_playback_speed(9.0), 2.0);
        assert_eq!(nearest_playback_speed(f64::NAN), 1.0);

        let dir = scratch("speed");
        std::fs::write(AppSettings::path(&dir), r#"{"voice_playback_speed": 3.7}"#).expect("write");
        assert_eq!(AppSettings::load(&dir).voice_playback_speed, 2.0);
    }

    #[test]
    fn call_only_device_choices_survive_becoming_application_wide() {
        // Files written before this setting applied outside calls carry the
        // old key and NTgCalls' own descriptor. Losing either would silently
        // move the user back to the system default.
        let dir = scratch("devices");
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
    }

    #[test]
    fn an_unreadable_device_descriptor_falls_back_to_the_system_default() {
        let dir = scratch("device-junk");
        std::fs::write(
            AppSettings::path(&dir),
            r#"{"call_speaker": {"name": "Gone", "metadata": "not json"}}"#,
        )
        .expect("write");

        let loaded = AppSettings::load(&dir);
        assert_eq!(loaded.audio_output.name, "Gone");
        assert!(loaded.audio_output.follows_system());
    }

    #[test]
    fn stepping_stops_at_the_ends_of_the_ladder() {
        assert_eq!(step_playback_speed(1.0, true), Some(1.25));
        assert_eq!(step_playback_speed(1.0, false), Some(0.75));
        assert_eq!(step_playback_speed(2.0, true), None);
        assert_eq!(step_playback_speed(0.25, false), None);
    }
}
