//! Settings: this client's own preferences, and typed views of the Telegram
//! settings TDLib owns.
//!
//! Unigram splits the same surface in two — `SettingsService` for local
//! preferences and TDLib calls for account settings — and that split matters
//! here too: local preferences are ours to persist, everything else is server
//! state that must be read back rather than assumed
//! (`subsystem-application-state.md`, `design-lessons.md`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::UserId;

// ---------------------------------------------------------------------------
// Local preferences
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Telegram settings (TDLib-owned)
// ---------------------------------------------------------------------------

/// The three notification scopes TDLib exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationScope {
    Private,
    Group,
    Channel,
}

impl NotificationScope {
    pub const ALL: [NotificationScope; 3] = [
        NotificationScope::Private,
        NotificationScope::Group,
        NotificationScope::Channel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NotificationScope::Private => "Private chats",
            NotificationScope::Group => "Groups",
            NotificationScope::Channel => "Channels",
        }
    }

    pub fn to_json(self) -> Value {
        let name = match self {
            NotificationScope::Private => "notificationSettingsScopePrivateChats",
            NotificationScope::Group => "notificationSettingsScopeGroupChats",
            NotificationScope::Channel => "notificationSettingsScopeChannelChats",
        };
        serde_json::json!({ "@type": name })
    }
}

/// The parts of `scopeNotificationSettings` this client exposes. The rest of
/// the object is round-tripped untouched so writing one field cannot silently
/// reset the others.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeSettings {
    pub mute_for: i64,
    pub show_preview: bool,
    pub disable_pinned_message_notifications: bool,
    pub disable_mention_notifications: bool,
    /// The response as received, used as the base for the next write.
    pub raw: Value,
}

impl Default for ScopeSettings {
    fn default() -> Self {
        ScopeSettings {
            mute_for: 0,
            show_preview: true,
            disable_pinned_message_notifications: false,
            disable_mention_notifications: false,
            raw: Value::Null,
        }
    }
}

impl ScopeSettings {
    pub fn parse(v: &Value) -> ScopeSettings {
        ScopeSettings {
            mute_for: v["mute_for"].as_i64().unwrap_or(0),
            show_preview: v["show_preview"].as_bool().unwrap_or(true),
            disable_pinned_message_notifications: v["disable_pinned_message_notifications"]
                .as_bool()
                .unwrap_or(false),
            disable_mention_notifications: v["disable_mention_notifications"]
                .as_bool()
                .unwrap_or(false),
            raw: v.clone(),
        }
    }

    pub fn is_muted(&self) -> bool {
        self.mute_for > 0
    }

    /// Rebuilds the full TDLib object from the last response plus this
    /// client's edits.
    pub fn to_json(&self) -> Value {
        let mut object = match &self.raw {
            Value::Object(_) => self.raw.clone(),
            _ => serde_json::json!({
                "sound_id": 0,
                "use_default_mute_stories": true,
                "mute_stories": false,
                "story_sound_id": 0,
                "show_story_poster": true,
            }),
        };
        object["@type"] = Value::from("scopeNotificationSettings");
        object["mute_for"] = Value::from(self.mute_for);
        object["show_preview"] = Value::from(self.show_preview);
        object["disable_pinned_message_notifications"] =
            Value::from(self.disable_pinned_message_notifications);
        object["disable_mention_notifications"] = Value::from(self.disable_mention_notifications);
        object
    }
}

/// Privacy keys this client offers. TDLib has more; these are the ones with a
/// meaningful Everybody/Contacts/Nobody answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacySetting {
    LastSeen,
    ProfilePhoto,
    PhoneNumber,
    Forwards,
    Calls,
    ChatInvites,
    FoundByPhoneNumber,
    VoiceMessages,
}

impl PrivacySetting {
    pub const ALL: [PrivacySetting; 8] = [
        PrivacySetting::LastSeen,
        PrivacySetting::ProfilePhoto,
        PrivacySetting::PhoneNumber,
        PrivacySetting::Forwards,
        PrivacySetting::Calls,
        PrivacySetting::ChatInvites,
        PrivacySetting::FoundByPhoneNumber,
        PrivacySetting::VoiceMessages,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PrivacySetting::LastSeen => "Last seen and online",
            PrivacySetting::ProfilePhoto => "Profile photo",
            PrivacySetting::PhoneNumber => "Phone number",
            PrivacySetting::Forwards => "Forwarded messages link back to me",
            PrivacySetting::Calls => "Calls",
            PrivacySetting::ChatInvites => "Group and channel invites",
            PrivacySetting::FoundByPhoneNumber => "Finding me by phone number",
            PrivacySetting::VoiceMessages => "Voice messages",
        }
    }

    pub fn to_json(self) -> Value {
        let name = match self {
            PrivacySetting::LastSeen => "userPrivacySettingShowStatus",
            PrivacySetting::ProfilePhoto => "userPrivacySettingShowProfilePhoto",
            PrivacySetting::PhoneNumber => "userPrivacySettingShowPhoneNumber",
            PrivacySetting::Forwards => "userPrivacySettingShowLinkInForwardedMessages",
            PrivacySetting::Calls => "userPrivacySettingAllowCalls",
            PrivacySetting::ChatInvites => "userPrivacySettingAllowChatInvites",
            PrivacySetting::FoundByPhoneNumber => "userPrivacySettingAllowFindingByPhoneNumber",
            PrivacySetting::VoiceMessages => {
                "userPrivacySettingAllowPrivateVoiceAndVideoNoteMessages"
            }
        };
        serde_json::json!({ "@type": name })
    }
}

/// The three answers every Telegram client offers. TDLib's rule list is
/// richer (per-user and per-chat exceptions); those are preserved on read but
/// this client only writes the simple forms, and says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrivacyRule {
    Everybody,
    #[default]
    Contacts,
    Nobody,
}

impl PrivacyRule {
    pub const ALL: [PrivacyRule; 3] = [
        PrivacyRule::Everybody,
        PrivacyRule::Contacts,
        PrivacyRule::Nobody,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PrivacyRule::Everybody => "Everybody",
            PrivacyRule::Contacts => "My contacts",
            PrivacyRule::Nobody => "Nobody",
        }
    }

    /// Reads the leading rule, which is the one that decides the broad
    /// answer; exceptions follow it in TDLib's list.
    pub fn parse(rules: &Value) -> PrivacyRule {
        let first = rules["rules"]
            .as_array()
            .and_then(|list| list.first())
            .and_then(|rule| rule["@type"].as_str())
            .unwrap_or("");
        match first {
            "userPrivacySettingRuleAllowAll" => PrivacyRule::Everybody,
            "userPrivacySettingRuleAllowContacts" => PrivacyRule::Contacts,
            _ => PrivacyRule::Nobody,
        }
    }

    pub fn to_json(self) -> Value {
        let rule = match self {
            PrivacyRule::Everybody => "userPrivacySettingRuleAllowAll",
            PrivacyRule::Contacts => "userPrivacySettingRuleAllowContacts",
            PrivacyRule::Nobody => "userPrivacySettingRuleRestrictAll",
        };
        serde_json::json!({
            "@type": "userPrivacySettingRules",
            "rules": [{ "@type": rule }],
        })
    }
}

/// One logged-in device (TDLib `session`). Named `ActiveSession` so it cannot
/// be confused with this crate's account `Session`.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSession {
    pub id: i64,
    pub is_current: bool,
    pub application_name: String,
    pub application_version: String,
    pub device_model: String,
    pub platform: String,
    pub system_version: String,
    pub ip_address: String,
    pub location: String,
    pub last_active_date: i64,
}

impl ActiveSession {
    pub fn parse(v: &Value) -> ActiveSession {
        ActiveSession {
            id: match &v["id"] {
                Value::String(s) => s.parse().unwrap_or(0),
                other => other.as_i64().unwrap_or(0),
            },
            is_current: v["is_current"].as_bool().unwrap_or(false),
            application_name: v["application_name"].as_str().unwrap_or("").to_owned(),
            application_version: v["application_version"].as_str().unwrap_or("").to_owned(),
            device_model: v["device_model"].as_str().unwrap_or("").to_owned(),
            platform: v["platform"].as_str().unwrap_or("").to_owned(),
            system_version: v["system_version"].as_str().unwrap_or("").to_owned(),
            ip_address: v["ip_address"].as_str().unwrap_or("").to_owned(),
            location: v["location"].as_str().unwrap_or("").to_owned(),
            last_active_date: v["last_active_date"].as_i64().unwrap_or(0),
        }
    }

    /// One line naming the device, for a list row's accessible name.
    pub fn describe(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.is_current {
            parts.push("This device".to_owned());
        }
        let app = if self.application_version.is_empty() {
            self.application_name.clone()
        } else {
            format!("{} {}", self.application_name, self.application_version)
        };
        if !app.trim().is_empty() {
            parts.push(app);
        }
        let device: Vec<&str> = [self.device_model.as_str(), self.platform.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if !device.is_empty() {
            parts.push(device.join(", "));
        }
        if !self.location.is_empty() {
            parts.push(self.location.clone());
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StorageStats {
    pub files_size: i64,
    pub file_count: i64,
    pub database_size: i64,
}

impl StorageStats {
    pub fn parse(v: &Value) -> StorageStats {
        StorageStats {
            files_size: v["files_size"].as_i64().unwrap_or(0),
            file_count: v["file_count"].as_i64().unwrap_or(0),
            database_size: v["database_size"].as_i64().unwrap_or(0),
        }
    }

    pub fn total(&self) -> i64 {
        self.files_size + self.database_size
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkStats {
    pub sent: i64,
    pub received: i64,
    pub since_date: i64,
}

impl NetworkStats {
    pub fn parse(v: &Value) -> NetworkStats {
        let mut stats = NetworkStats {
            since_date: v["since_date"].as_i64().unwrap_or(0),
            ..Default::default()
        };
        if let Some(entries) = v["entries"].as_array() {
            for entry in entries {
                stats.sent += entry["sent_bytes"].as_i64().unwrap_or(0);
                stats.received += entry["received_bytes"].as_i64().unwrap_or(0);
            }
        }
        stats
    }
}

/// A blocked sender, resolved to a name by the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockedSender {
    pub user_id: UserId,
    pub chat_id: i64,
}

impl BlockedSender {
    pub fn parse(v: &Value) -> Option<BlockedSender> {
        match v["@type"].as_str()? {
            "messageSenderUser" => Some(BlockedSender {
                user_id: v["user_id"].as_i64().unwrap_or(0),
                chat_id: 0,
            }),
            "messageSenderChat" => Some(BlockedSender {
                user_id: 0,
                chat_id: v["chat_id"].as_i64().unwrap_or(0),
            }),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        if self.user_id != 0 {
            serde_json::json!({"@type": "messageSenderUser", "user_id": self.user_id})
        } else {
            serde_json::json!({"@type": "messageSenderChat", "chat_id": self.chat_id})
        }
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

    #[test]
    fn scope_settings_preserve_unknown_fields_on_write() {
        let response = serde_json::json!({
            "@type": "scopeNotificationSettings",
            "mute_for": 0,
            "sound_id": 12345,
            "show_preview": true,
            "story_sound_id": 999,
            "disable_pinned_message_notifications": false,
            "disable_mention_notifications": false,
        });
        let mut settings = ScopeSettings::parse(&response);
        settings.show_preview = false;
        settings.mute_for = 3600;
        let written = settings.to_json();
        // Edited fields changed…
        assert_eq!(written["show_preview"], serde_json::json!(false));
        assert_eq!(written["mute_for"], serde_json::json!(3600));
        // …and everything this client does not model survived.
        assert_eq!(written["sound_id"], serde_json::json!(12345));
        assert_eq!(written["story_sound_id"], serde_json::json!(999));
        assert!(settings.is_muted());
    }

    #[test]
    fn privacy_rules_map_both_ways() {
        for rule in PrivacyRule::ALL {
            let json = rule.to_json();
            assert_eq!(PrivacyRule::parse(&json), rule);
        }
        // Anything this client does not write reads as the safe answer.
        let exotic = serde_json::json!({
            "rules": [{"@type": "userPrivacySettingRuleAllowPremiumUsers"}]
        });
        assert_eq!(PrivacyRule::parse(&exotic), PrivacyRule::Nobody);
    }

    #[test]
    fn session_description_names_the_device() {
        let session = ActiveSession {
            id: 7,
            is_current: true,
            application_name: "Lingram".into(),
            application_version: "0.1.0".into(),
            device_model: "Desktop".into(),
            platform: "Linux".into(),
            system_version: "6.9".into(),
            ip_address: "10.0.0.2".into(),
            location: "Ankara, Turkey".into(),
            last_active_date: 0,
        };
        assert_eq!(
            session.describe(),
            "This device, Lingram 0.1.0, Desktop, Linux, Ankara, Turkey"
        );
    }

    #[test]
    fn network_statistics_sum_every_entry() {
        let response = serde_json::json!({
            "since_date": 100,
            "entries": [
                {"@type": "networkStatisticsEntryFile", "sent_bytes": 10, "received_bytes": 20},
                {"@type": "networkStatisticsEntryCall", "sent_bytes": 5, "received_bytes": 1},
            ]
        });
        let stats = NetworkStats::parse(&response);
        assert_eq!(
            (stats.sent, stats.received, stats.since_date),
            (15, 21, 100)
        );
    }
}
