//! Typed views of the account settings TDLib owns.
//!
//! Everything here is server state: another device can change any of it at
//! any moment, so every value is read back before it is shown and written
//! straight through when edited — never cached and assumed.
//!
//! This crate's own preferences live in `settings.rs` instead.

use std::collections::HashSet;
use std::fmt;

use serde_json::Value;

use crate::types::{parse_int64, ChatKind, User, UserId};
use tg_i18n::t;

/// The three notification scopes TDLib exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

    pub fn label(self) -> String {
        match self {
            NotificationScope::Private => t!("core-notify-scope-private"),
            NotificationScope::Group => t!("core-notify-scope-groups"),
            NotificationScope::Channel => t!("core-notify-scope-channels"),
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

    /// A `NotificationSettingsScope` object; `None` for a constructor this
    /// client does not know.
    pub(crate) fn parse(v: &Value) -> Option<NotificationScope> {
        match v["@type"].as_str()? {
            "notificationSettingsScopePrivateChats" => Some(NotificationScope::Private),
            "notificationSettingsScopeGroupChats" => Some(NotificationScope::Group),
            "notificationSettingsScopeChannelChats" => Some(NotificationScope::Channel),
            _ => None,
        }
    }

    /// The scope whose settings a chat of this kind follows: private and
    /// secret chats the private one, basic groups and supergroups the group
    /// one, broadcast channels the channel one (TDLib's
    /// `get_dialog_notification_setting_scope`).
    pub fn of(kind: &ChatKind) -> NotificationScope {
        match kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => NotificationScope::Private,
            ChatKind::Supergroup { is_channel: true } => NotificationScope::Channel,
            ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false } => {
                NotificationScope::Group
            }
        }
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
    ///
    /// `None` when there is no response to build on. TDLib replaces the
    /// whole object, and the fields this client does not model — the
    /// notification sound, the story settings — have no value it could
    /// honestly make up: whatever it wrote would reset a choice made on
    /// another device. So nothing is written until the object has been read.
    pub fn to_json(&self) -> Option<Value> {
        let Value::Object(_) = &self.raw else {
            return None;
        };
        let mut object = self.raw.clone();
        object["@type"] = Value::from("scopeNotificationSettings");
        object["mute_for"] = Value::from(self.mute_for);
        object["show_preview"] = Value::from(self.show_preview);
        object["disable_pinned_message_notifications"] =
            Value::from(self.disable_pinned_message_notifications);
        object["disable_mention_notifications"] = Value::from(self.disable_mention_notifications);
        Some(object)
    }
}

/// Privacy keys this client offers, all with an Everybody, My contacts or
/// Nobody answer. TDLib has more (profile audio, gift saving, unpaid
/// messages) that are not offered yet. Two of these belong to another's
/// page rather than to a page of their own ([`PrivacySetting::companion`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacySetting {
    LastSeen,
    ProfilePhoto,
    PhoneNumber,
    Bio,
    Birthdate,
    Forwards,
    Calls,
    PeerToPeerCalls,
    ChatInvites,
    FoundByPhoneNumber,
    VoiceMessages,
}

impl PrivacySetting {
    /// Every setting. The length makes a new variant a build break until it
    /// is listed here, and the test below then demands it has a place.
    pub const ALL: [PrivacySetting; 11] = [
        PrivacySetting::LastSeen,
        PrivacySetting::ProfilePhoto,
        PrivacySetting::PhoneNumber,
        PrivacySetting::Bio,
        PrivacySetting::Birthdate,
        PrivacySetting::Forwards,
        PrivacySetting::Calls,
        PrivacySetting::PeerToPeerCalls,
        PrivacySetting::ChatInvites,
        PrivacySetting::FoundByPhoneNumber,
        PrivacySetting::VoiceMessages,
    ];

    /// The settings with a page of their own, in the order the privacy list
    /// shows them: what others can see about you first, then what they may
    /// do to reach you.
    pub const PAGES: [PrivacySetting; 9] = [
        PrivacySetting::PhoneNumber,
        PrivacySetting::LastSeen,
        PrivacySetting::ProfilePhoto,
        PrivacySetting::Bio,
        PrivacySetting::Birthdate,
        PrivacySetting::Forwards,
        PrivacySetting::Calls,
        PrivacySetting::VoiceMessages,
        PrivacySetting::ChatInvites,
    ];

    /// The setting shown on this one's page under it, which is about the
    /// same thing: who may find you by the number others may see, and how a
    /// call that is allowed connects.
    pub fn companion(self) -> Option<PrivacySetting> {
        match self {
            PrivacySetting::PhoneNumber => Some(PrivacySetting::FoundByPhoneNumber),
            PrivacySetting::Calls => Some(PrivacySetting::PeerToPeerCalls),
            _ => None,
        }
    }

    pub fn label(self) -> String {
        match self {
            PrivacySetting::LastSeen => t!("core-privacy-last-seen"),
            PrivacySetting::ProfilePhoto => t!("core-privacy-profile-photo"),
            PrivacySetting::PhoneNumber => t!("core-privacy-phone-number"),
            PrivacySetting::Bio => t!("core-privacy-bio"),
            PrivacySetting::Birthdate => t!("core-privacy-birthdate"),
            PrivacySetting::Forwards => t!("core-privacy-forwards"),
            PrivacySetting::Calls => t!("core-privacy-calls"),
            PrivacySetting::PeerToPeerCalls => t!("core-privacy-peer-to-peer"),
            PrivacySetting::ChatInvites => t!("core-privacy-chat-invites"),
            PrivacySetting::FoundByPhoneNumber => t!("core-privacy-found-by-phone"),
            PrivacySetting::VoiceMessages => t!("core-privacy-voice-messages"),
        }
    }

    /// The question the setting's drop-down answers.
    pub fn question(self) -> String {
        match self {
            PrivacySetting::LastSeen => t!("core-privacy-question-last-seen"),
            PrivacySetting::ProfilePhoto => t!("core-privacy-question-profile-photo"),
            PrivacySetting::PhoneNumber => t!("core-privacy-question-phone-number"),
            PrivacySetting::Bio => t!("core-privacy-question-bio"),
            PrivacySetting::Birthdate => t!("core-privacy-question-birthdate"),
            PrivacySetting::Forwards => t!("core-privacy-question-forwards"),
            PrivacySetting::Calls => t!("core-privacy-question-calls"),
            PrivacySetting::PeerToPeerCalls => t!("core-privacy-question-peer-to-peer"),
            PrivacySetting::ChatInvites => t!("core-privacy-question-chat-invites"),
            PrivacySetting::FoundByPhoneNumber => t!("core-privacy-question-found-by-phone"),
            PrivacySetting::VoiceMessages => t!("core-privacy-question-voice-messages"),
        }
    }

    /// The broad answers Telegram accepts for this setting. Finding someone
    /// by their number is open to everybody or to contacts only: nobody at
    /// all would leave contacts unable to find a number they already have.
    pub fn offered_rules(self) -> &'static [PrivacyRule] {
        match self {
            PrivacySetting::FoundByPhoneNumber => &[PrivacyRule::Everybody, PrivacyRule::Contacts],
            _ => &PrivacyRule::ALL,
        }
    }

    /// The answers a drop-down offers, given the one the server holds: a
    /// value another client set that this one would not offer is shown as
    /// what it is, never as the nearest answer that is offered.
    pub fn rules_shown(self, held: PrivacyRule) -> Vec<PrivacyRule> {
        let mut shown = self.offered_rules().to_vec();
        if !shown.contains(&held) {
            shown.push(held);
            shown.sort_by_key(|rule| PrivacyRule::ALL.iter().position(|r| r == rule));
        }
        shown
    }

    /// Whether the setting takes per-person exceptions. Finding by number
    /// does not: it is about people who have the number, not about people.
    pub fn has_exceptions(self) -> bool {
        self != PrivacySetting::FoundByPhoneNumber
    }

    /// Stable name for page tags and tests.
    pub fn id(self) -> &'static str {
        match self {
            PrivacySetting::LastSeen => "last-seen",
            PrivacySetting::ProfilePhoto => "profile-photo",
            PrivacySetting::PhoneNumber => "phone-number",
            PrivacySetting::Bio => "bio",
            PrivacySetting::Birthdate => "birthdate",
            PrivacySetting::Forwards => "forwards",
            PrivacySetting::Calls => "calls",
            PrivacySetting::PeerToPeerCalls => "peer-to-peer-calls",
            PrivacySetting::ChatInvites => "chat-invites",
            PrivacySetting::FoundByPhoneNumber => "found-by-phone-number",
            PrivacySetting::VoiceMessages => "voice-messages",
        }
    }

    pub fn to_json(self) -> Value {
        let name = match self {
            PrivacySetting::LastSeen => "userPrivacySettingShowStatus",
            PrivacySetting::ProfilePhoto => "userPrivacySettingShowProfilePhoto",
            PrivacySetting::PhoneNumber => "userPrivacySettingShowPhoneNumber",
            PrivacySetting::Bio => "userPrivacySettingShowBio",
            PrivacySetting::Birthdate => "userPrivacySettingShowBirthdate",
            PrivacySetting::Forwards => "userPrivacySettingShowLinkInForwardedMessages",
            PrivacySetting::Calls => "userPrivacySettingAllowCalls",
            PrivacySetting::PeerToPeerCalls => "userPrivacySettingAllowPeerToPeerCalls",
            PrivacySetting::ChatInvites => "userPrivacySettingAllowChatInvites",
            PrivacySetting::FoundByPhoneNumber => "userPrivacySettingAllowFindingByPhoneNumber",
            PrivacySetting::VoiceMessages => {
                "userPrivacySettingAllowPrivateVoiceAndVideoNoteMessages"
            }
        };
        serde_json::json!({ "@type": name })
    }
}

/// The three broad answers every Telegram client offers, on top of which
/// per-person exceptions are layered (`PrivacyRules`).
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

    pub fn label(self) -> String {
        match self {
            PrivacyRule::Everybody => t!("core-privacy-rule-everybody"),
            PrivacyRule::Contacts => t!("core-privacy-rule-contacts"),
            PrivacyRule::Nobody => t!("core-privacy-rule-nobody"),
        }
    }

    /// The broad answer of a `userPrivacySettingRules` list, wherever in
    /// the list it is. A list usually *starts* with exceptions, so the
    /// leading rule is not the answer — reading it was how "always allow
    /// Alice, everybody else my contacts" came out as Nobody.
    pub fn parse(rules: &Value) -> PrivacyRule {
        PrivacyRules::parse(rules).base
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

/// The people a privacy-exception editor offers: every contact, then everyone
/// the server's list already names who is not one.
///
/// A "never allow" list is mostly people who are *not* contacts. An editor
/// that offered only contacts could not show them, and the whole-vector
/// `setUserPrivacySettingRules` would then delete them — server-side, on every
/// device — while announcing that the exceptions were updated.
pub fn exception_candidates(contacts: &[UserId], current: &[UserId]) -> Vec<UserId> {
    // A set beside the list: contact and exception lists run to thousands,
    // and a `contains` per entry made this quadratic on the way to a dialog.
    let mut seen = HashSet::with_capacity(contacts.len() + current.len());
    contacts
        .iter()
        .chain(current)
        .copied()
        .filter(|id| seen.insert(*id))
        .collect()
}

/// The exception list to write after an edit: what was ticked, plus anyone on
/// the server's list the editor never offered. Nobody leaves the list except
/// by being unticked.
pub fn apply_exception_edit(
    current: &[UserId],
    offered: &[UserId],
    ticked: &[UserId],
) -> Vec<UserId> {
    let offered: HashSet<UserId> = offered.iter().copied().collect();
    let mut seen = HashSet::with_capacity(current.len() + ticked.len());
    ticked
        .iter()
        .chain(current.iter().filter(|id| !offered.contains(id)))
        .copied()
        .filter(|id| seen.insert(*id))
        .collect()
}

/// A privacy setting in full: the broad answer plus the per-person
/// exceptions layered over it.
///
/// TDLib evaluates the rule list in order and the first rule that matches
/// decides (`userPrivacySettingRules`), so the exceptions must be written
/// *before* the catch-all — writing them the other way round would make the
/// catch-all swallow every exception. That ordering is the whole reason this
/// type exists rather than a bare `Vec<Value>`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrivacyRules {
    pub base: PrivacyRule,
    /// People who may always see it, whatever `base` says.
    pub allowed_users: Vec<UserId>,
    /// People who may never see it, whatever `base` says.
    pub restricted_users: Vec<UserId>,
    /// The server's rules before the catch-all, in the server's order, with
    /// the two lists above standing in for their own rules.
    ///
    /// `setUserPrivacySettingRules` replaces the whole vector, and the schema
    /// has eleven rule kinds against the five with an Everybody/Contacts/
    /// Nobody/always/never answer here. The six left over —
    /// `AllowBots`, `AllowPremiumUsers`, `AllowChatMembers`,
    /// `RestrictContacts`, `RestrictBots` and `RestrictChatMembers` — are set
    /// from other clients, and three of them are the *restricting*
    /// direction: dropping them lets people the user specifically excluded
    /// see their last-seen, place calls, or add them to groups. Nothing is
    /// announced when that happens, because from this client's point of view
    /// the write succeeded.
    ///
    /// Keeping them is not enough; they keep their *place*. The first match
    /// decides, so `[RestrictChatMembers{X}, AllowUsers{u}, …]` restricts a
    /// `u` who is in X, and writing the allow list first would let that `u`
    /// in after an edit that only changed the broad answer.
    ///
    /// This is the same round-trip [`ScopeSettings`] does, and the same rule
    /// `ChatPermissions` and `ChatMemberStatus` follow: read the object back,
    /// change the fields you mean, write all of it.
    ///
    /// `AllowContacts` is one of these places, not a catch-all: it decides
    /// only for contacts, and everyone else goes on to the rules after it —
    /// `[AllowContacts, AllowUsers{Alice}]` lets a non-contact Alice in.
    layout: Vec<RuleSlot>,
    /// Rules after the first true catch-all (`AllowAll` or `RestrictAll`).
    /// TDLib never reaches them, so they are written back after it,
    /// verbatim: a write neither drops them nor — by moving them in front of
    /// the catch-all — brings them to life.
    unreachable: Vec<Value>,
    /// The two lists as the server had them, to tell which one the user has
    /// added someone to: that list goes first, where Telegram's own clients
    /// write it, so the person just named is decided before any
    /// broader rule — `[AllowContacts, RestrictUsers{…}, AllowAll]` would
    /// otherwise let a contact added to "never" in through `AllowContacts`.
    /// A list nobody joined keeps its place.
    loaded_allowed: Vec<UserId>,
    loaded_restricted: Vec<UserId>,
}

/// Whether `now` holds anyone `loaded` did not.
fn gained(now: &[UserId], loaded: &[UserId]) -> bool {
    let loaded: HashSet<UserId> = loaded.iter().copied().collect();
    now.iter().any(|id| !loaded.contains(id))
}

/// One position in [`PrivacyRules`]' rule order.
#[derive(Debug, Clone, PartialEq)]
enum RuleSlot {
    /// Where one of the server's always-allow rules stood, and who it named.
    AllowUsers(Vec<UserId>),
    /// Where one of the server's never-allow rules stood, and who it named.
    RestrictUsers(Vec<UserId>),
    /// Where the server's first `AllowContacts` stood. A later one never
    /// matches anybody the first did not, so it has no place of its own.
    Contacts,
    /// A rule kind this client does not model, exactly as it arrived.
    Carried(Value),
}

impl PrivacyRules {
    pub fn parse(v: &Value) -> PrivacyRules {
        let mut rules = PrivacyRules::default();
        let Some(list) = v["rules"].as_array() else {
            rules.base = PrivacyRule::Nobody;
            return rules;
        };
        // The first rule that matches everybody: nothing after it is
        // reachable, for TDLib either.
        let mut catch_all = None;
        for rule in list {
            if catch_all.is_some() {
                if rule.is_object() {
                    rules.unreachable.push(rule.clone());
                }
                continue;
            }
            let ids = |key: &str| -> Vec<UserId> {
                rule[key]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default()
            };
            match rule["@type"].as_str().unwrap_or("") {
                "userPrivacySettingRuleAllowUsers" => {
                    let ids = ids("user_ids");
                    rules.allowed_users.extend(&ids);
                    rules.layout.push(RuleSlot::AllowUsers(ids));
                }
                "userPrivacySettingRuleRestrictUsers" => {
                    let ids = ids("user_ids");
                    rules.restricted_users.extend(&ids);
                    rules.layout.push(RuleSlot::RestrictUsers(ids));
                }
                "userPrivacySettingRuleAllowAll" => catch_all = Some(PrivacyRule::Everybody),
                "userPrivacySettingRuleRestrictAll" => catch_all = Some(PrivacyRule::Nobody),
                // Decides for contacts only; the rules after it still
                // decide for everyone else.
                "userPrivacySettingRuleAllowContacts" => {
                    if !rules.layout.contains(&RuleSlot::Contacts) {
                        rules.layout.push(RuleSlot::Contacts);
                    }
                }
                // A rule kind with no control here. It still has to be
                // written back, so it is kept exactly as it arrived.
                _ if rule.is_object() => rules.layout.push(RuleSlot::Carried(rule.clone())),
                _ => {}
            }
        }
        // No catch-all: nothing else matches, and TDLib does not allow what
        // no rule allows — so contacts, if they were let in, and nobody else.
        let contacts = rules.layout.contains(&RuleSlot::Contacts);
        rules.base = match catch_all {
            Some(PrivacyRule::Everybody) => PrivacyRule::Everybody,
            _ if contacts => PrivacyRule::Contacts,
            _ => PrivacyRule::Nobody,
        };
        rules.loaded_allowed = rules.allowed_users.clone();
        rules.loaded_restricted = rules.restricted_users.clone();
        rules
    }

    /// Whether the always-allow list goes first, whole, rather than in its
    /// places.
    fn allow_first(&self) -> bool {
        !self
            .layout
            .iter()
            .any(|slot| matches!(slot, RuleSlot::AllowUsers(_)))
            || gained(&self.allowed_users, &self.loaded_allowed)
    }

    /// Whether the never-allow list goes first, whole, rather than in its
    /// places.
    fn restrict_first(&self) -> bool {
        !self
            .layout
            .iter()
            .any(|slot| matches!(slot, RuleSlot::RestrictUsers(_)))
            || gained(&self.restricted_users, &self.loaded_restricted)
    }

    /// Whether the server's `AllowContacts` is written back where it stood.
    /// For My contacts it is the answer. Under Everybody it still matters
    /// while rules follow it — a contact it let in would otherwise meet them
    /// — and is redundant as the last one. Under Nobody it would let the
    /// contacts in, so it goes.
    fn keeps_contacts_slot(&self) -> bool {
        match self.base {
            PrivacyRule::Contacts => true,
            PrivacyRule::Nobody => false,
            PrivacyRule::Everybody => {
                self.layout.last() != Some(&RuleSlot::Contacts)
                    && self.layout.contains(&RuleSlot::Contacts)
            }
        }
    }

    /// Rebuilds the whole rule vector in the server's order: every rule
    /// before the catch-all where it stood — this client's two lists in
    /// their own places — then the broad answer, then whatever followed it.
    ///
    /// A list split over several rules keeps every one of them, each naming
    /// the people it named who are still on the list. Merged into the first
    /// one's place, `[AllowUsers{7}, RestrictChatMembers{X}, AllowUsers{8}]`
    /// let an 8 who is in X in, after an edit that never mentioned them.
    ///
    /// A list the server did not have, or one the user has added someone
    /// to, goes first, whole. That is where Telegram's own clients write it,
    /// and it is what the user just asked for: "always" or "never" for that
    /// person, whatever any broader rule says.
    pub fn to_json(&self) -> Value {
        let allow = (!self.allowed_users.is_empty()).then(|| {
            serde_json::json!({
                "@type": "userPrivacySettingRuleAllowUsers",
                "user_ids": self.allowed_users,
            })
        });
        let restrict = (!self.restricted_users.is_empty()).then(|| {
            serde_json::json!({
                "@type": "userPrivacySettingRuleRestrictUsers",
                "user_ids": self.restricted_users,
            })
        });
        let (allow_first, restrict_first) = (self.allow_first(), self.restrict_first());
        let mut list = Vec::with_capacity(3 + self.layout.len() + self.unreachable.len());
        if allow_first {
            list.extend(allow.clone());
        }
        if restrict_first {
            list.extend(restrict.clone());
        }
        let contacts_rule = || serde_json::json!({"@type": "userPrivacySettingRuleAllowContacts"});
        // One rule of a list left in its places: who it named, less anyone
        // since taken off the list. Nobody is left: no rule.
        let in_place = |kind: &str, named: &[UserId], members: &[UserId]| {
            let still: HashSet<UserId> = members.iter().copied().collect();
            let user_ids: Vec<UserId> = named
                .iter()
                .copied()
                .filter(|id| still.contains(id))
                .collect();
            (!user_ids.is_empty()).then(|| serde_json::json!({"@type": kind, "user_ids": user_ids}))
        };
        for slot in &self.layout {
            match slot {
                RuleSlot::AllowUsers(named) if !allow_first => list.extend(in_place(
                    "userPrivacySettingRuleAllowUsers",
                    named,
                    &self.allowed_users,
                )),
                RuleSlot::RestrictUsers(named) if !restrict_first => list.extend(in_place(
                    "userPrivacySettingRuleRestrictUsers",
                    named,
                    &self.restricted_users,
                )),
                RuleSlot::AllowUsers(_) | RuleSlot::RestrictUsers(_) => {}
                RuleSlot::Contacts => {
                    if self.keeps_contacts_slot() {
                        list.push(contacts_rule());
                    }
                }
                RuleSlot::Carried(rule) => list.push(rule.clone()),
            }
        }
        match self.base {
            PrivacyRule::Contacts => {
                if !self.layout.contains(&RuleSlot::Contacts) {
                    list.push(contacts_rule());
                }
                // Nobody else is let in either way; the explicit catch-all
                // only keeps what followed one on the server out of reach.
                if !self.unreachable.is_empty() {
                    list.push(PrivacyRule::Nobody.to_json()["rules"][0].clone());
                }
            }
            base => list.push(base.to_json()["rules"][0].clone()),
        }
        list.extend(self.unreachable.iter().cloned());
        serde_json::json!({ "@type": "userPrivacySettingRules", "rules": list })
    }

    /// Replaces the always-allow (`allow`) or never-allow list with `list`
    /// and takes everyone on it off the other list, returning how many were
    /// taken off.
    ///
    /// A person on both lists is decided by whichever comes first in the
    /// written order, and a list someone has just been added to goes first
    /// ([`to_json`](Self::to_json)). Left on both, the person would be
    /// decided by whichever list was edited last, for any reason: adding
    /// Dave to "always" would let in a Bob the user had since put on
    /// "never". The list just saved is the user's answer for everyone on
    /// it, which is also how Telegram's own clients save it.
    pub fn set_exceptions(&mut self, allow: bool, list: Vec<UserId>) -> usize {
        let named: HashSet<UserId> = list.iter().copied().collect();
        let (this, other) = if allow {
            (&mut self.allowed_users, &mut self.restricted_users)
        } else {
            (&mut self.restricted_users, &mut self.allowed_users)
        };
        let before = other.len();
        other.retain(|id| !named.contains(id));
        *this = list;
        before - other.len()
    }

    /// One line for the row's subtitle: "My contacts, 2 always allowed".
    /// Rules this client has no control for (group members, Premium users,
    /// bots), set in another app, are said too: written back untouched, they
    /// still decide for someone, and an answer read without them would be
    /// wider or narrower than the one in force.
    pub fn describe(&self) -> String {
        let mut parts = vec![self.base.label()];
        if !self.allowed_users.is_empty() {
            parts.push(t!(
                "core-privacy-always-allowed",
                count = self.allowed_users.len()
            ));
        }
        if !self.restricted_users.is_empty() {
            parts.push(t!(
                "core-privacy-never-allowed",
                count = self.restricted_users.len()
            ));
        }
        if self.other_allowing() || self.other_restricting() {
            parts.push(t!("core-privacy-other-rules"));
        }
        parts.join(", ")
    }

    /// Whether a rule this client has no control for lets someone in.
    pub fn other_allowing(&self) -> bool {
        self.carried_kind("userPrivacySettingRuleAllow")
    }

    /// Whether a rule this client has no control for keeps someone out.
    pub fn other_restricting(&self) -> bool {
        self.carried_kind("userPrivacySettingRuleRestrict")
    }

    fn carried_kind(&self, prefix: &str) -> bool {
        self.layout.iter().any(|slot| {
            matches!(slot, RuleSlot::Carried(rule)
                if rule["@type"].as_str().is_some_and(|kind| kind.starts_with(prefix)))
        })
    }
}

/// This account's own profile, as Settings > Account edits it
/// (`Session::get_my_profile`). Named fields because the bio and the username
/// are both strings: swapped in a tuple, the one would be written into the
/// other's field and it would still compile.
#[derive(Debug, Clone)]
pub struct MyProfile {
    pub user: User,
    /// `userFullInfo.bio.text`.
    pub bio: String,
    /// `usernames.editable_username` — the one name this account changes.
    pub username: String,
}

/// Two-step verification state (`getPasswordState`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PasswordState {
    pub has_password: bool,
    pub hint: String,
    pub has_recovery_email: bool,
    /// The masked address set up for *signing in* by email
    /// (`login_email_address_pattern`) — not the recovery address.
    /// `passwordState` never names the recovery address: it says only
    /// whether one is set, and `recovery_email_address_code_info` describes
    /// one still waiting for its confirmation code.
    pub login_email_pattern: String,
    /// A change waiting for the code e-mailed to a new recovery address
    /// (`recovery_email_address_code_info`). Until that code is accepted,
    /// the `setPassword` that named the address has changed nothing.
    pub recovery_code: Option<RecoveryEmailCode>,
}

/// The code Telegram e-mailed to confirm a new recovery address
/// (`emailAddressAuthenticationCodeInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryEmailCode {
    /// The masked address the code went to.
    pub email_pattern: String,
    /// Length of the code; 0 when unknown.
    pub length: i32,
}

/// What a two-step verification write did, read from the `passwordState`
/// TDLib answers it with. `setPassword` naming a new recovery address
/// answers as if it worked without applying anything, and
/// `checkRecoveryEmailAddressCode` answers a wrong or expired code with the
/// state as it is rather than an error, so only the state says which it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordChange {
    /// The password is now as asked: set, changed or removed.
    Applied,
    /// Nothing has changed yet: the change waits for this code.
    AwaitingCode(RecoveryEmailCode),
    /// No code is awaited and the change is not in force either: the
    /// confirmation expired, or another device cancelled it.
    NotApplied,
}

impl PasswordState {
    pub fn parse(v: &Value) -> PasswordState {
        let code = &v["recovery_email_address_code_info"];
        PasswordState {
            has_password: v["has_password"].as_bool().unwrap_or(false),
            hint: v["password_hint"].as_str().unwrap_or("").to_owned(),
            has_recovery_email: v["has_recovery_email_address"].as_bool().unwrap_or(false),
            login_email_pattern: v["login_email_address_pattern"]
                .as_str()
                .unwrap_or("")
                .to_owned(),
            recovery_code: code.is_object().then(|| RecoveryEmailCode {
                email_pattern: crate::text::sanitize_spoken(
                    code["email_address_pattern"].as_str().unwrap_or(""),
                ),
                length: code["length"]
                    .as_i64()
                    .and_then(|length| i32::try_from(length).ok())
                    .unwrap_or(0),
            }),
        }
    }

    /// What the write that answered with this state did. `removing` is
    /// whether the new password was empty, `with_email` whether a recovery
    /// address was named.
    ///
    /// One case cannot be told apart: an account that already had a password
    /// and a recovery address names a new address and the confirmation
    /// expires. The state after it looks like success, because
    /// `passwordState` never names the address.
    pub fn change_outcome(&self, removing: bool, with_email: bool) -> PasswordChange {
        if let Some(code) = &self.recovery_code {
            return PasswordChange::AwaitingCode(code.clone());
        }
        let in_force = if removing {
            !self.has_password
        } else {
            self.has_password && (!with_email || self.has_recovery_email)
        };
        if in_force {
            PasswordChange::Applied
        } else {
            PasswordChange::NotApplied
        }
    }

    /// The Settings row's line: what is in force, and a change still
    /// waiting for its e-mailed code, which is otherwise invisible.
    pub fn describe(&self) -> String {
        let in_force = self.describe_in_force();
        match &self.recovery_code {
            Some(code) => t!(
                "core-password-awaiting-code",
                state = in_force,
                pattern = code.email_pattern.as_str()
            ),
            None => in_force,
        }
    }

    fn describe_in_force(&self) -> String {
        if !self.has_password {
            return t!("core-password-off");
        }
        let hint = self.hint.as_str();
        match (hint.is_empty(), self.has_recovery_email) {
            (false, true) => t!("core-password-on-hint-email", hint = hint),
            (false, false) => t!("core-password-on-hint-no-email", hint = hint),
            (true, true) => t!("core-password-on-email"),
            (true, false) => t!("core-password-on-no-email"),
        }
    }
}

/// Why the two-step verification form cannot be sent as typed. Checked
/// before anything goes to TDLib, so the form stays open and says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TwoStepProblem {
    /// The new password and its repetition differ.
    Mismatch,
    /// A recovery address with no new password, which means "turn it off":
    /// the address would go with the password it recovers.
    EmailWithoutPassword,
}

/// The first problem with the form's new password, its repetition and the
/// recovery address (already trimmed), if any.
pub fn two_step_problem(new_password: &str, repeated: &str, email: &str) -> Option<TwoStepProblem> {
    if new_password != repeated {
        Some(TwoStepProblem::Mismatch)
    } else if new_password.is_empty() && !email.is_empty() {
        Some(TwoStepProblem::EmailWithoutPassword)
    } else {
        None
    }
}

/// A configured proxy (`addedProxy`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyEntry {
    pub id: i64,
    pub server: String,
    pub port: i64,
    pub kind: ProxyKind,
    pub is_enabled: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ProxyKind {
    Socks5 {
        username: String,
        password: String,
    },
    Http {
        username: String,
        password: String,
        /// The proxy handles plain HTTP requests only, not `CONNECT`
        /// tunnels. Read back and written back, so it is never quietly
        /// turned off.
        http_only: bool,
    },
    Mtproto {
        secret: String,
    },
    /// A proxy type this version does not know, as TDLib sent it. Read as
    /// SOCKS5 it was named wrongly and, written back, would have been
    /// rewritten as a different kind of proxy.
    Other(Value),
}

/// Hand-written so a proxy password or an MTProto secret cannot reach a log
/// line through a derived `Debug`.
///
/// The same rule `ApiCredentials` follows, and for the same reason: nothing
/// formats this today, which is precisely when a derived `Debug` gets added
/// to a struct that contains it and nobody notices.
impl fmt::Debug for ProxyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProxyKind::Socks5 { username, .. } => f
                .debug_struct("Socks5")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            ProxyKind::Http {
                username,
                http_only,
                ..
            } => f
                .debug_struct("Http")
                .field("username", username)
                .field("password", &"<redacted>")
                .field("http_only", http_only)
                .finish(),
            ProxyKind::Mtproto { .. } => f
                .debug_struct("Mtproto")
                .field("secret", &"<redacted>")
                .finish(),
            // Its fields are unknown, so any of them may be a secret.
            ProxyKind::Other(raw) => f
                .debug_tuple("Other")
                .field(&raw["@type"].as_str().unwrap_or(""))
                .finish(),
        }
    }
}

impl ProxyKind {
    /// The protocol's name, for the proxy's row.
    pub fn label(&self) -> String {
        match self {
            ProxyKind::Socks5 { .. } => "SOCKS5".to_owned(),
            ProxyKind::Http { .. } => "HTTP".to_owned(),
            ProxyKind::Mtproto { .. } => "MTProto".to_owned(),
            ProxyKind::Other(_) => t!("core-proxy-kind-unknown"),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            ProxyKind::Socks5 { username, password } => serde_json::json!({
                "@type": "proxyTypeSocks5", "username": username, "password": password,
            }),
            ProxyKind::Http {
                username,
                password,
                http_only,
            } => serde_json::json!({
                "@type": "proxyTypeHttp", "username": username, "password": password,
                "http_only": http_only,
            }),
            ProxyKind::Mtproto { secret } => serde_json::json!({
                "@type": "proxyTypeMtproto", "secret": secret,
            }),
            ProxyKind::Other(raw) => raw.clone(),
        }
    }

    fn parse(v: &Value) -> ProxyKind {
        let text = |key: &str| v[key].as_str().unwrap_or("").to_owned();
        match v["@type"].as_str().unwrap_or("") {
            "proxyTypeSocks5" => ProxyKind::Socks5 {
                username: text("username"),
                password: text("password"),
            },
            "proxyTypeHttp" => ProxyKind::Http {
                username: text("username"),
                password: text("password"),
                http_only: v["http_only"].as_bool().unwrap_or(false),
            },
            "proxyTypeMtproto" => ProxyKind::Mtproto {
                secret: text("secret"),
            },
            _ => ProxyKind::Other(v.clone()),
        }
    }
}

/// What removing every proxy came to. TDLib has no request for it, so it is
/// one `removeProxy` per proxy the server listed just before, each of which
/// can fail on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyRemoval {
    pub removed: usize,
    /// Each proxy that is still there, as "server:port", with the reason.
    pub failed: Vec<(String, String)>,
}

impl ProxyRemoval {
    /// Whether anything was left behind, which is said `Urgent`.
    pub fn is_partial(&self) -> bool {
        !self.failed.is_empty()
    }

    /// The one sentence the removal is reported in: how many went, and each
    /// that did not with its reason. Never "all removed" while one is left.
    pub fn sentence(&self) -> String {
        let total = self.removed + self.failed.len();
        if total == 0 {
            return t!("core-proxies-none-to-remove");
        }
        if self.failed.is_empty() {
            return t!("core-proxies-all-removed", count = total);
        }
        let mut parts = vec![t!(
            "core-proxies-partly-removed",
            removed = self.removed,
            total = total
        )];
        parts.extend(self.failed.iter().map(|(proxy, error)| {
            t!(
                "core-proxy-not-removed",
                proxy = proxy.as_str(),
                error = error.as_str()
            )
        }));
        parts.join(". ")
    }
}

impl ProxyEntry {
    /// The proxy's address, as a removal outcome names it. The port is an
    /// address, not a quantity, so its digits are never grouped.
    pub fn address(&self) -> String {
        format!("{}:{}", self.server, self.port)
    }

    pub fn parse(v: &Value) -> ProxyEntry {
        ProxyEntry {
            id: v["id"].as_i64().unwrap_or(0),
            server: v["proxy"]["server"].as_str().unwrap_or("").to_owned(),
            port: v["proxy"]["port"].as_i64().unwrap_or(0),
            kind: ProxyKind::parse(&v["proxy"]["type"]),
            is_enabled: v["is_enabled"].as_bool().unwrap_or(false),
        }
    }

    pub fn describe(&self) -> String {
        let server = self.server.as_str();
        // The port is an address, not a quantity: passed as text so no
        // language groups its digits.
        let port = self.port.to_string();
        let kind = self.kind.label();
        if self.is_enabled {
            t!(
                "core-proxy-summary-in-use",
                server = server,
                port = port,
                kind = kind
            )
        } else {
            t!(
                "core-proxy-summary",
                server = server,
                port = port,
                kind = kind
            )
        }
    }
}

/// A chat folder, as listed in settings (`chatFolderInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatFolder {
    pub id: i64,
    pub title: String,
}

impl ChatFolder {
    pub fn parse(v: &Value) -> ChatFolder {
        // `name` became a `chatFolderName` object in 1.8.x; older shapes put a
        // plain string there.
        let title = v["name"]["text"]["text"]
            .as_str()
            .or_else(|| v["name"].as_str())
            .or_else(|| v["title"].as_str())
            .unwrap_or("");
        ChatFolder {
            id: v["id"].as_i64().unwrap_or(0),
            title: crate::text::sanitize_spoken(title),
        }
    }
}

/// Network kinds TDLib applies auto-download settings to. `None` (no
/// connection) has no settings worth showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkKind {
    WiFi,
    Mobile,
    Other,
}

impl NetworkKind {
    pub const ALL: [NetworkKind; 3] = [NetworkKind::WiFi, NetworkKind::Mobile, NetworkKind::Other];

    pub fn label(self) -> String {
        match self {
            NetworkKind::WiFi => t!("core-network-wifi"),
            NetworkKind::Mobile => t!("core-network-mobile"),
            NetworkKind::Other => t!("core-network-other"),
        }
    }

    /// A stable name for this kind, for keys this client stores.
    pub fn id(self) -> &'static str {
        match self {
            NetworkKind::WiFi => "wifi",
            NetworkKind::Mobile => "mobile",
            NetworkKind::Other => "other",
        }
    }

    pub fn to_json(self) -> Value {
        let name = match self {
            NetworkKind::WiFi => "networkTypeWiFi",
            NetworkKind::Mobile => "networkTypeMobile",
            NetworkKind::Other => "networkTypeOther",
        };
        serde_json::json!({ "@type": name })
    }
}

/// Auto-download rules for one network kind. Unmodelled fields round-trip
/// untouched, the same rule the notification settings follow.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDownload {
    pub enabled: bool,
    pub max_photo_size: i64,
    pub max_video_size: i64,
    pub max_other_size: i64,
    pub preload_large_videos: bool,
    pub preload_next_audio: bool,
    pub raw: Value,
}

impl Default for AutoDownload {
    fn default() -> Self {
        AutoDownload {
            enabled: true,
            max_photo_size: 10 * 1024 * 1024,
            max_video_size: 10 * 1024 * 1024,
            max_other_size: 10 * 1024 * 1024,
            preload_large_videos: false,
            preload_next_audio: false,
            raw: Value::Null,
        }
    }
}

impl AutoDownload {
    /// A field the answer lacks takes [`AutoDownload::default`]'s value,
    /// not zero: `to_json` writes every field back, and "off, nothing larger
    /// than zero bytes" is a choice the user never made.
    pub fn parse(v: &Value) -> AutoDownload {
        let fallback = AutoDownload::default();
        let flag = |name: &str, default: bool| v[name].as_bool().unwrap_or(default);
        let size = |name: &str, default: i64| v[name].as_i64().unwrap_or(default);
        AutoDownload {
            enabled: flag("is_auto_download_enabled", fallback.enabled),
            max_photo_size: size("max_photo_file_size", fallback.max_photo_size),
            max_video_size: size("max_video_file_size", fallback.max_video_size),
            max_other_size: size("max_other_file_size", fallback.max_other_size),
            preload_large_videos: flag("preload_large_videos", fallback.preload_large_videos),
            preload_next_audio: flag("preload_next_audio", fallback.preload_next_audio),
            raw: v.clone(),
        }
    }

    /// The full `autoDownloadSettings` to write: the preset read back plus
    /// this client's edits. `None` without one, for the reason
    /// [`ScopeSettings::to_json`] gives — the upload bitrate, story preload
    /// and call data-saving have no value to make up.
    pub fn to_json(&self) -> Option<Value> {
        let Value::Object(_) = &self.raw else {
            return None;
        };
        let mut object = self.raw.clone();
        object["@type"] = Value::from("autoDownloadSettings");
        object["is_auto_download_enabled"] = Value::from(self.enabled);
        object["max_photo_file_size"] = Value::from(self.max_photo_size);
        object["max_video_file_size"] = Value::from(self.max_video_size);
        object["max_other_file_size"] = Value::from(self.max_other_size);
        object["preload_large_videos"] = Value::from(self.preload_large_videos);
        object["preload_next_audio"] = Value::from(self.preload_next_audio);
        Some(object)
    }
}

/// A name or description another party chose, filtered before a settings
/// row speaks it ([`crate::text::sanitize_spoken`]). A signed-in client
/// writes its own application and device names, and a sticker set or a
/// shared folder is titled by whoever made it, so the rows that exist to
/// let the user spot a device that is not theirs cannot be disguised with
/// bidi overrides or invisible characters.
fn spoken(value: &Value) -> String {
    crate::text::sanitize_spoken(value.as_str().unwrap_or(""))
}

/// An installed sticker set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickerSet {
    pub id: i64,
    pub title: String,
    pub count: i64,
}

impl StickerSet {
    pub fn parse(v: &Value) -> StickerSet {
        StickerSet {
            id: parse_int64(&v["id"]),
            title: spoken(&v["title"]),
            count: v["size"].as_i64().unwrap_or(0),
        }
    }
}

/// A website signed in with this Telegram account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSession {
    pub id: i64,
    pub domain: String,
    pub browser: String,
    pub platform: String,
    pub location: String,
}

impl WebSession {
    pub fn parse(v: &Value) -> WebSession {
        WebSession {
            id: parse_int64(&v["id"]),
            domain: spoken(&v["domain_name"]),
            browser: spoken(&v["browser"]),
            platform: spoken(&v["platform"]),
            location: spoken(&v["location"]),
        }
    }

    pub fn describe(&self) -> String {
        [
            self.browser.as_str(),
            self.platform.as_str(),
            self.location.as_str(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// The auto-delete choices Telegram offers for new chats, in seconds.
pub const AUTO_DELETE_OPTIONS: [i64; 4] = [0, 86_400, 604_800, 2_678_400];

/// The names of [`AUTO_DELETE_OPTIONS`], in the same order.
pub fn auto_delete_labels() -> [String; 4] {
    [
        t!("common-off"),
        t!("core-auto-delete-day"),
        t!("core-auto-delete-week"),
        t!("core-auto-delete-month"),
    ]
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
            id: parse_int64(&v["id"]),
            is_current: v["is_current"].as_bool().unwrap_or(false),
            application_name: spoken(&v["application_name"]),
            application_version: spoken(&v["application_version"]),
            device_model: spoken(&v["device_model"]),
            platform: spoken(&v["platform"]),
            system_version: spoken(&v["system_version"]),
            ip_address: spoken(&v["ip_address"]),
            location: spoken(&v["location"]),
            last_active_date: v["last_active_date"].as_i64().unwrap_or(0),
        }
    }
}

/// Every logged-in device, and how long one may sit unused before the server
/// signs it out (TDLib `sessions`). The idle limit comes with the list, and
/// nowhere else: there is no request that reads it on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSessions {
    pub sessions: Vec<ActiveSession>,
    /// `inactive_session_ttl_days`, 1–366. `None` when the answer did not
    /// carry a usable one: Settings then draws no answer rather than a guess
    /// that one touch would write back.
    pub inactive_session_ttl_days: Option<i64>,
}

impl ActiveSessions {
    pub fn parse(v: &Value) -> ActiveSessions {
        ActiveSessions {
            sessions: v["sessions"]
                .as_array()
                .map(|list| list.iter().map(ActiveSession::parse).collect())
                .unwrap_or_default(),
            // `setInactiveSessionTtl` accepts the same 1–366: a value outside
            // it is not an answer one touch could write back.
            inactive_session_ttl_days: v["inactive_session_ttl_days"]
                .as_i64()
                .filter(|days| (1..=366).contains(days)),
        }
    }
}

impl ActiveSession {
    /// One line naming the device, for a list row's accessible name.
    pub fn describe(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.is_current {
            parts.push(t!("core-session-this-device"));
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

/// A blocked sender, resolved to a name by the caller. Exactly one of the two
/// identifiers is non-zero: [`BlockedSender::to_json`] reads a zero `user_id`
/// as "this is a chat".
#[derive(Debug, Clone, PartialEq)]
pub struct BlockedSender {
    pub user_id: UserId,
    pub chat_id: i64,
}

impl BlockedSender {
    /// `None` for a sender kind this client does not know, and for one whose
    /// identifier is missing. A user read as `user_id: 0` used to be written
    /// back as `messageSenderChat { chat_id: 0 }`: an unblock aimed at nobody
    /// the user chose.
    pub fn parse(v: &Value) -> Option<BlockedSender> {
        let id = |key: &str| v[key].as_i64().filter(|id| *id != 0);
        match v["@type"].as_str()? {
            "messageSenderUser" => Some(BlockedSender {
                user_id: id("user_id")?,
                chat_id: 0,
            }),
            "messageSenderChat" => Some(BlockedSender {
                user_id: 0,
                chat_id: id("chat_id")?,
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

    /// A proxy is logged with `{:?}` the moment anything holding it derives
    /// `Debug`; its password and secret must not come with it.
    #[test]
    fn a_proxy_never_prints_its_password_or_secret() {
        let secret = "s3cr3t-sentinel";
        for kind in [
            ProxyKind::Socks5 {
                username: "ann".into(),
                password: secret.into(),
            },
            ProxyKind::Http {
                username: "ann".into(),
                password: secret.into(),
                http_only: true,
            },
            ProxyKind::Mtproto {
                secret: secret.into(),
            },
        ] {
            let printed = format!("{kind:?}");
            assert!(!printed.contains(secret), "{printed}");
            assert!(printed.contains("<redacted>"), "{printed}");
        }
        // A type this version does not know may carry a secret in any
        // field: only its type is printed.
        let other = ProxyKind::Other(serde_json::json!({
            "@type": "proxyTypeFuture", "token": secret, "password": secret,
        }));
        assert_eq!(format!("{other:?}"), r#"Other("proxyTypeFuture")"#);
    }

    /// The rows that let the user spot a device that is not theirs, and the
    /// names other people chose, are read like every other name.
    #[test]
    fn remote_names_in_the_settings_rows_are_cleaned() {
        let device = ActiveSession::parse(&serde_json::json!({
            "id": "5",
            "application_name": "Tele\u{202E}gram",
            "application_version": "1.0\u{200B}",
            "device_model": "Lingram\u{202E}",
            "platform": "Li\u{2066}nux",
            "system_version": "6\u{200F}",
            "ip_address": "10.0.0.1",
            "location": "Here\u{200E}",
        }));
        assert_eq!(device.application_name, "Telegram");
        assert_eq!(device.application_version, "1.0");
        assert_eq!(device.device_model, "Lingram");
        assert_eq!(device.platform, "Linux");
        assert_eq!(device.system_version, "6");
        assert_eq!(device.location, "Here");
        assert_eq!(device.id, 5);

        let site = WebSession::parse(&serde_json::json!({
            "id": "6",
            "domain_name": "exa\u{202E}mple.org",
            "browser": "Fire\u{200B}fox",
            "platform": "Linux\u{2067}",
            "location": "There\u{061C}",
        }));
        assert_eq!(site.domain, "example.org");
        assert_eq!(site.describe(), "Firefox, Linux, There");

        let set =
            StickerSet::parse(&serde_json::json!({"id": "7", "title": "Cats\u{2066}", "size": 3}));
        assert_eq!(set.title, "Cats");
        assert_eq!(set.id, 7);

        let folder = ChatFolder::parse(&serde_json::json!({
            "id": 2,
            "name": {"text": {"text": "Wo\u{202E}rk"}}
        }));
        assert_eq!(folder.title, "Work");
    }

    #[test]
    fn a_restricted_non_contact_is_offered_and_survives_an_exception_edit() {
        let contacts = [1, 2];
        let current = [2, 9];
        let offered = exception_candidates(&contacts, &current);
        assert_eq!(offered, vec![1, 2, 9]);
        // The user ticks a contact and leaves the non-contact as it was.
        assert_eq!(
            apply_exception_edit(&current, &offered, &[1, 9]),
            vec![1, 9]
        );
        // Unticking is the one way off the list.
        assert_eq!(
            apply_exception_edit(&current, &offered, &[]),
            Vec::<UserId>::new()
        );
        // Someone the editor never offered is kept whatever was ticked.
        assert_eq!(apply_exception_edit(&current, &[1, 2], &[1]), vec![1, 9]);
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
        let written = settings.to_json().expect("read back");
        // Edited fields changed…
        assert_eq!(written["show_preview"], serde_json::json!(false));
        assert_eq!(written["mute_for"], serde_json::json!(3600));
        // …and everything this client does not model survived.
        assert_eq!(written["sound_id"], serde_json::json!(12345));
        assert_eq!(written["story_sound_id"], serde_json::json!(999));
        assert!(settings.is_muted());
    }

    /// Each chat kind follows the scope TDLib files it under, and a scope
    /// read off an update is the one written to it.
    #[test]
    fn every_chat_kind_follows_its_tdlib_scope() {
        assert_eq!(
            NotificationScope::of(&ChatKind::Private { user_id: 1 }),
            NotificationScope::Private
        );
        assert_eq!(
            NotificationScope::of(&ChatKind::Secret {
                user_id: 1,
                secret_chat_id: 2
            }),
            NotificationScope::Private
        );
        assert_eq!(
            NotificationScope::of(&ChatKind::BasicGroup),
            NotificationScope::Group
        );
        assert_eq!(
            NotificationScope::of(&ChatKind::Supergroup { is_channel: false }),
            NotificationScope::Group
        );
        assert_eq!(
            NotificationScope::of(&ChatKind::Supergroup { is_channel: true }),
            NotificationScope::Channel
        );
        for scope in NotificationScope::ALL {
            assert_eq!(NotificationScope::parse(&scope.to_json()), Some(scope));
        }
        assert_eq!(
            NotificationScope::parse(
                &serde_json::json!({"@type": "notificationSettingsScopeOther"})
            ),
            None
        );
    }

    /// Removing every proxy is said as it went: all, none to remove, or how
    /// many of how many, naming each that stayed and why.
    #[test]
    fn a_proxy_removal_says_what_is_left() {
        assert_eq!(
            ProxyRemoval::default().sentence(),
            "There were no proxies to remove"
        );
        let all = ProxyRemoval {
            removed: 3,
            failed: Vec::new(),
        };
        assert!(!all.is_partial());
        assert_eq!(
            all.sentence(),
            "All 3 proxies were removed. Lingram connects directly"
        );
        let partly = ProxyRemoval {
            removed: 1,
            failed: vec![(
                "proxy.example:1080".into(),
                "Unknown proxy identifier".into(),
            )],
        };
        assert!(partly.is_partial());
        assert_eq!(
            partly.sentence(),
            "1 of 2 proxies was removed. proxy.example:1080 was not removed: \
             Unknown proxy identifier"
        );
    }

    #[test]
    fn privacy_exceptions_are_written_before_the_catch_all() {
        // TDLib evaluates in order: put the catch-all first and every
        // exception below it becomes dead.
        let rules = PrivacyRules {
            base: PrivacyRule::Contacts,
            allowed_users: vec![7],
            restricted_users: vec![9, 11],
            ..PrivacyRules::default()
        };
        let json = rules.to_json();
        let types: Vec<&str> = json["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["@type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            vec![
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowContacts",
            ]
        );
        let read_back = PrivacyRules::parse(&json);
        assert_eq!(
            (
                read_back.base,
                &read_back.allowed_users,
                &read_back.restricted_users
            ),
            (rules.base, &rules.allowed_users, &rules.restricted_users)
        );
        assert_eq!(
            read_back.to_json(),
            json,
            "a second round trip moved something"
        );
        assert_eq!(
            rules.describe(),
            "My contacts, 1 always allowed, 2 never allowed"
        );
    }

    /// `setUserPrivacySettingRules` replaces the whole vector, and the
    /// schema has eleven rule kinds to this client's five. Changing the
    /// broad answer here used to drop the other six — three of which are the
    /// *restricting* direction, so people the user had specifically excluded
    /// silently regained access, with nothing announced.
    #[test]
    fn rule_kinds_this_client_does_not_model_survive_a_write() {
        let response = serde_json::json!({
            "@type": "userPrivacySettingRules",
            "rules": [
                {"@type": "userPrivacySettingRuleRestrictChatMembers", "chat_ids": [-100, -200]},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [7]},
                {"@type": "userPrivacySettingRuleRestrictBots"},
                {"@type": "userPrivacySettingRuleAllowContacts"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        assert_eq!(rules.base, PrivacyRule::Contacts);
        assert_eq!(rules.allowed_users, vec![7]);

        // The user changes only the broad answer, as the settings page does.
        rules.base = PrivacyRule::Nobody;
        let written = rules.to_json();
        assert_eq!(
            rule_types(&written),
            vec![
                "userPrivacySettingRuleRestrictChatMembers",
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictBots",
                "userPrivacySettingRuleRestrictAll",
            ],
            "every rule keeps its place before the catch-all it excepts"
        );
        // Carried verbatim, payload and all.
        assert_eq!(
            written["rules"][0]["chat_ids"],
            serde_json::json!([-100, -200])
        );
        // And a second round trip is stable.
        assert_eq!(PrivacyRules::parse(&written).to_json(), written);
        // The rules with no control here are said, on the side they decide.
        assert!(rules.other_restricting());
        assert!(!rules.other_allowing());
        assert_eq!(
            rules.describe(),
            "Nobody, 1 always allowed, plus rules set in another Telegram app"
        );
    }

    fn rule_types(rules: &Value) -> Vec<&str> {
        rules["rules"]
            .as_array()
            .expect("a rule list")
            .iter()
            .map(|r| r["@type"].as_str().expect("a rule type"))
            .collect()
    }

    /// TDLib stops at the first match. A member of chat X who is also on the
    /// allow list below the restriction is *restricted*; writing the allow
    /// list first — as the page did whatever the server's order — let them
    /// in after an edit that only touched the broad answer. Adding someone
    /// to a list is another matter: see the test after this one.
    #[test]
    fn an_exception_keeps_its_place_relative_to_the_rules_around_it() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleRestrictChatMembers", "chat_ids": [-100]},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [7]},
                {"@type": "userPrivacySettingRuleAllowChatMembers", "chat_ids": [-300]},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [9]},
                {"@type": "userPrivacySettingRuleAllowContacts"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        rules.base = PrivacyRule::Everybody;
        // Someone leaving a list is no reason to move it either.
        rules.restricted_users.clear();
        let written = rules.to_json();
        assert_eq!(
            rule_types(&written),
            vec![
                "userPrivacySettingRuleRestrictChatMembers",
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleAllowChatMembers",
                "userPrivacySettingRuleAllowAll",
            ]
        );
        assert_eq!(written["rules"][1]["user_ids"], serde_json::json!([7]));
    }

    /// The person just added to a list must not be decided by a broader rule
    /// before it: left in its place after `AllowContacts`, a contact added
    /// to "never" was still let in, with the save reported as done. The
    /// list they joined goes first, as Telegram's own clients write it; the
    /// one nobody joined stays where it was.
    #[test]
    fn a_list_someone_joins_goes_before_the_broader_rules() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowContacts"},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [5]},
                {"@type": "userPrivacySettingRuleAllowAll"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        rules.restricted_users.push(6);
        let written = rules.to_json();
        assert_eq!(
            rule_types(&written),
            vec![
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowContacts",
                "userPrivacySettingRuleAllowAll",
            ]
        );
        assert_eq!(written["rules"][0]["user_ids"], serde_json::json!([5, 6]));

        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleRestrictChatMembers", "chat_ids": [-100]},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [7]},
                {"@type": "userPrivacySettingRuleAllowChatMembers", "chat_ids": [-300]},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [9]},
                {"@type": "userPrivacySettingRuleAllowAll"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        rules.allowed_users.push(8);
        assert_eq!(
            rule_types(&rules.to_json()),
            vec![
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictChatMembers",
                "userPrivacySettingRuleAllowChatMembers",
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowAll",
            ]
        );
    }

    /// A list split over two rules was written back as one, at the first
    /// one's place. For the allow list that moved people *ahead* of the rules
    /// between: an 8 restricted as a member of X was let in by an edit that
    /// only changed the broad answer.
    #[test]
    fn a_list_split_over_two_rules_keeps_both_places() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [7]},
                {"@type": "userPrivacySettingRuleRestrictChatMembers", "chat_ids": [-100]},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [8]},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [1]},
                {"@type": "userPrivacySettingRuleAllowChatMembers", "chat_ids": [-300]},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [2]},
                {"@type": "userPrivacySettingRuleRestrictAll"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        assert_eq!(rules.allowed_users, vec![7, 8]);
        assert_eq!(rules.restricted_users, vec![1, 2]);
        assert_eq!(rules.to_json()["rules"], response["rules"]);

        rules.base = PrivacyRule::Everybody;
        let written = rules.to_json();
        assert_eq!(
            rule_types(&written),
            vec![
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictChatMembers",
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowChatMembers",
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowAll",
            ]
        );
        assert_eq!(written["rules"][2]["user_ids"], serde_json::json!([8]));

        // Someone taken off leaves their own rule; a rule left naming nobody
        // goes, and the others stay where they were.
        rules.allowed_users.retain(|id| *id != 7);
        rules.restricted_users.retain(|id| *id != 2);
        let written = rules.to_json();
        assert_eq!(
            rule_types(&written),
            vec![
                "userPrivacySettingRuleRestrictChatMembers",
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowChatMembers",
                "userPrivacySettingRuleAllowAll",
            ]
        );
        assert_eq!(written["rules"][1]["user_ids"], serde_json::json!([8]));
        assert_eq!(written["rules"][2]["user_ids"], serde_json::json!([1]));

        // Someone added: that list goes first, whole, as it always has.
        rules.allowed_users.push(9);
        let written = rules.to_json();
        assert_eq!(written["rules"][0]["user_ids"], serde_json::json!([8, 9]));
        assert_eq!(
            rule_types(&written)
                .iter()
                .filter(|kind| **kind == "userPrivacySettingRuleAllowUsers")
                .count(),
            1
        );
    }

    /// Rules after the first catch-all never matched. Collecting them into
    /// the lists — and so writing them *before* the catch-all — started
    /// enforcing exceptions the server had never applied.
    #[test]
    fn rules_after_the_catch_all_stay_after_it() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowAll"},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [5]},
            ]
        });
        let rules = PrivacyRules::parse(&response);
        assert_eq!(rules.base, PrivacyRule::Everybody);
        assert!(
            rules.restricted_users.is_empty(),
            "a dead rule was read as live"
        );
        assert_eq!(rules.to_json()["rules"], response["rules"]);
    }

    /// `AllowContacts` decides for contacts only: everyone else still meets
    /// the rules after it. Reading it as a catch-all hid a non-contact's
    /// exception from the editor and dropped it when the answer changed.
    #[test]
    fn rules_after_allow_contacts_still_decide_for_everyone_else() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowContacts"},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [5]},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        assert_eq!(rules.base, PrivacyRule::Contacts);
        assert_eq!(rules.allowed_users, vec![5]);
        assert_eq!(rules.to_json()["rules"], response["rules"]);

        // Nobody else: the exception stays, the contacts go.
        rules.base = PrivacyRule::Nobody;
        assert_eq!(
            rule_types(&rules.to_json()),
            vec![
                "userPrivacySettingRuleAllowUsers",
                "userPrivacySettingRuleRestrictAll",
            ]
        );
        assert_eq!(
            rules.to_json()["rules"][0]["user_ids"],
            serde_json::json!([5])
        );

        // A restriction after it, under a later catch-all, is live too.
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowContacts"},
                {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [5]},
                {"@type": "userPrivacySettingRuleAllowAll"},
            ]
        });
        let rules = PrivacyRules::parse(&response);
        assert_eq!(rules.base, PrivacyRule::Everybody);
        assert_eq!(rules.restricted_users, vec![5]);
        assert_eq!(rules.to_json()["rules"], response["rules"]);
    }

    /// TDLib drops only a *trailing* `RestrictAll`; one with rules after it
    /// is still "my contacts", and what follows stays out of reach.
    #[test]
    fn contacts_then_nobody_else_keeps_what_follows_out_of_reach() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowContacts"},
                {"@type": "userPrivacySettingRuleRestrictAll"},
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [5]},
            ]
        });
        let rules = PrivacyRules::parse(&response);
        assert_eq!(rules.base, PrivacyRule::Contacts);
        assert!(rules.allowed_users.is_empty());
        assert_eq!(rules.to_json()["rules"], response["rules"]);
    }

    /// A list the server did not have goes in front, where the person the
    /// user just named is decided before any broader rule.
    #[test]
    fn a_new_exception_list_goes_first() {
        let response = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowChatMembers", "chat_ids": [-300]},
                {"@type": "userPrivacySettingRuleAllowAll"},
            ]
        });
        let mut rules = PrivacyRules::parse(&response);
        rules.restricted_users = vec![4];
        assert_eq!(
            rule_types(&rules.to_json()),
            vec![
                "userPrivacySettingRuleRestrictUsers",
                "userPrivacySettingRuleAllowChatMembers",
                "userPrivacySettingRuleAllowAll",
            ]
        );
    }

    #[test]
    fn privacy_rules_without_a_catch_all_read_as_nobody() {
        let json = serde_json::json!({
            "rules": [{"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [3]}]
        });
        let rules = PrivacyRules::parse(&json);
        assert_eq!(rules.base, PrivacyRule::Nobody);
        assert_eq!(rules.allowed_users, vec![3]);
    }

    #[test]
    fn proxy_round_trips_and_describes_itself() {
        let response = serde_json::json!({
            "id": 4, "is_enabled": true,
            "proxy": {
                "server": "10.0.0.1", "port": 1080,
                "type": {"@type": "proxyTypeSocks5", "username": "u", "password": "p"}
            }
        });
        let proxy = ProxyEntry::parse(&response);
        assert_eq!(proxy.describe(), "10.0.0.1:1080, SOCKS5, in use");
        assert_eq!(
            proxy.kind,
            ProxyKind::Socks5 {
                username: "u".into(),
                password: "p".into()
            }
        );
        assert_eq!(proxy.kind.to_json()["@type"], "proxyTypeSocks5");
    }

    /// An HTTP-only proxy stays HTTP-only, and a type this version does not
    /// know is neither named nor written back as SOCKS5.
    #[test]
    fn proxy_types_are_kept_as_the_server_sent_them() {
        let http = ProxyKind::parse(&serde_json::json!({
            "@type": "proxyTypeHttp", "username": "", "password": "", "http_only": true,
        }));
        assert_eq!(http.to_json()["http_only"], serde_json::json!(true));

        let future = serde_json::json!({"@type": "proxyTypeQuic", "token": "s3cret"});
        let kind = ProxyKind::parse(&future);
        assert_eq!(kind.to_json(), future);
        assert_eq!(kind.label(), "unknown type");
        assert!(!format!("{kind:?}").contains("s3cret"));
        assert!(matches!(
            ProxyKind::parse(&serde_json::json!({})),
            ProxyKind::Other(_)
        ));
    }

    /// Writing back a partial answer must not invent "off, zero bytes".
    #[test]
    fn auto_download_fields_the_answer_lacks_keep_their_defaults() {
        let partial = AutoDownload::parse(&serde_json::json!({"max_photo_file_size": 1000}));
        let defaults = AutoDownload::default();
        assert_eq!(partial.max_photo_size, 1000);
        assert_eq!(partial.enabled, defaults.enabled);
        assert_eq!(partial.max_video_size, defaults.max_video_size);
        assert_eq!(partial.max_other_size, defaults.max_other_size);
    }

    /// The rule that decides for `user`: the first that names them or
    /// matches everybody.
    fn deciding_rule(rules: &Value, user: UserId) -> String {
        rules["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rule| {
                let kind = rule["@type"].as_str().unwrap_or("");
                kind.ends_with("AllowAll")
                    || kind.ends_with("RestrictAll")
                    || rule["user_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(&Value::from(user)))
            })
            .map(|rule| rule["@type"].as_str().unwrap_or("").to_owned())
            .unwrap_or_default()
    }

    /// Adding someone to one list takes them off the other, so a later edit
    /// that adds somebody else cannot decide for them again.
    #[test]
    fn a_person_added_to_one_exception_list_leaves_the_other() {
        let bob = 1;
        let dave = 2;
        let mut rules = PrivacyRules::parse(&serde_json::json!({"rules": [
            {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [bob]},
            {"@type": "userPrivacySettingRuleAllowContacts"},
        ]}));
        // Bob goes on Never allow.
        let mut never = rules.restricted_users.clone();
        never.push(bob);
        assert_eq!(rules.set_exceptions(false, never), 1);
        assert!(rules.allowed_users.is_empty());
        let written = rules.to_json();
        assert_eq!(
            deciding_rule(&written, bob),
            "userPrivacySettingRuleRestrictUsers"
        );

        // Weeks later, Dave goes on Always allow; Bob stays hidden.
        let mut rules = PrivacyRules::parse(&written);
        assert!(!rules.allowed_users.contains(&bob));
        let mut always = rules.allowed_users.clone();
        always.push(dave);
        assert_eq!(rules.set_exceptions(true, always), 0);
        let written = rules.to_json();
        assert_eq!(
            deciding_rule(&written, bob),
            "userPrivacySettingRuleRestrictUsers"
        );
        assert_eq!(
            deciding_rule(&written, dave),
            "userPrivacySettingRuleAllowUsers"
        );
        assert_eq!(PrivacyRules::parse(&written).restricted_users, [bob]);
    }

    /// Someone already on both lists (written by another app, or before this
    /// rule) is decided by the list the user has just saved with them on it.
    #[test]
    fn saving_a_list_settles_anyone_who_was_on_both() {
        let mut rules = PrivacyRules::parse(&serde_json::json!({"rules": [
            {"@type": "userPrivacySettingRuleRestrictUsers", "user_ids": [1, 3]},
            {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [1, 2]},
            {"@type": "userPrivacySettingRuleAllowAll"},
        ]}));
        assert_eq!(rules.set_exceptions(true, vec![1, 2]), 1);
        assert_eq!(rules.restricted_users, [3]);
        assert_eq!(
            deciding_rule(&rules.to_json(), 1),
            "userPrivacySettingRuleAllowUsers"
        );
    }

    #[test]
    fn exception_lists_stay_in_order_without_duplicates() {
        assert_eq!(exception_candidates(&[3, 1, 3], &[1, 4, 4]), vec![3, 1, 4]);
        assert_eq!(apply_exception_edit(&[5, 6], &[6], &[2, 2, 5]), vec![2, 5]);
    }

    #[test]
    fn auto_download_preserves_unmodelled_fields() {
        let response = serde_json::json!({
            "@type": "autoDownloadSettings",
            "is_auto_download_enabled": true,
            "max_photo_file_size": 1000,
            "max_video_file_size": 2000,
            "max_other_file_size": 3000,
            "video_upload_bitrate": 42,
            "use_less_data_for_calls": true,
            "preload_large_videos": false,
            "preload_next_audio": false,
        });
        let mut settings = AutoDownload::parse(&response);
        settings.enabled = false;
        let written = settings.to_json().expect("read back");
        assert_eq!(
            written["is_auto_download_enabled"],
            serde_json::json!(false)
        );
        assert_eq!(written["video_upload_bitrate"], serde_json::json!(42));
        assert_eq!(written["use_less_data_for_calls"], serde_json::json!(true));
    }

    /// TDLib replaces the whole object. Without one read back there is
    /// nothing to keep the unmodelled fields from, and the old fallback wrote
    /// "no sound, stories unmuted, full call data" over choices made on
    /// another device.
    #[test]
    fn nothing_is_written_over_an_object_never_read() {
        assert_eq!(ScopeSettings::default().to_json(), None);
        assert_eq!(ScopeSettings::parse(&Value::Null).to_json(), None);
        assert_eq!(AutoDownload::default().to_json(), None);
        assert_eq!(AutoDownload::parse(&Value::Null).to_json(), None);
    }

    #[test]
    fn folder_name_reads_the_current_and_the_older_shape() {
        let modern = serde_json::json!({
            "id": 2, "name": {"text": {"text": "Work"}}
        });
        assert_eq!(ChatFolder::parse(&modern).title, "Work");
        let legacy = serde_json::json!({"id": 3, "title": "Family"});
        assert_eq!(ChatFolder::parse(&legacy).title, "Family");
    }

    #[test]
    fn password_state_describes_what_is_missing() {
        let off = PasswordState::default();
        assert!(off.describe().starts_with("Off"));
        let on = PasswordState {
            has_password: true,
            hint: "pet".into(),
            has_recovery_email: false,
            login_email_pattern: String::new(),
            recovery_code: None,
        };
        assert_eq!(on.describe(), "On, hint “pet”, no recovery email");
    }

    /// The only address pattern `passwordState` carries is the sign-in one;
    /// it was read into a field named for the recovery address.
    #[test]
    fn the_email_pattern_read_is_the_sign_in_address() {
        let state = PasswordState::parse(&serde_json::json!({
            "@type": "passwordState",
            "has_password": true,
            "has_recovery_email_address": true,
            "recovery_email_address_code_info": null,
            "login_email_address_pattern": "a***@example.com",
        }));
        assert!(state.has_recovery_email);
        assert_eq!(state.login_email_pattern, "a***@example.com");
        assert_eq!(state.recovery_code, None);
    }

    /// `setPassword` with a recovery address answers as if it worked, but
    /// nothing is applied until the e-mailed code is entered. Read as
    /// "updated", the user was told a password existed that did not.
    #[test]
    fn a_password_waiting_for_its_email_code_is_not_applied() {
        let answer = PasswordState::parse(&serde_json::json!({
            "@type": "passwordState",
            "has_password": false,
            "has_recovery_email_address": false,
            "recovery_email_address_code_info": {
                "@type": "emailAddressAuthenticationCodeInfo",
                "email_address_pattern": "a***@exa\u{202e}mple.com",
                "length": 6,
            },
        }));
        let code = RecoveryEmailCode {
            email_pattern: "a***@example.com".to_owned(),
            length: 6,
        };
        assert_eq!(answer.recovery_code, Some(code.clone()));
        assert_eq!(
            answer.change_outcome(false, true),
            PasswordChange::AwaitingCode(code)
        );
        // The Settings row says so rather than only "Off".
        assert!(answer.describe().contains("a***@example.com"));
    }

    /// `checkRecoveryEmailAddressCode` swallows a wrong or expired code and
    /// answers with the state; only the state tells the outcomes apart.
    #[test]
    fn a_code_check_is_judged_by_the_state_it_answers_with() {
        let set = PasswordState {
            has_password: true,
            has_recovery_email: true,
            ..PasswordState::default()
        };
        assert_eq!(set.change_outcome(false, true), PasswordChange::Applied);
        // A first password whose confirmation expired: still none.
        let expired = PasswordState::default();
        assert_eq!(
            expired.change_outcome(false, true),
            PasswordChange::NotApplied
        );
        // No address named: TDLib applies the change at once.
        let plain = PasswordState {
            has_password: true,
            ..PasswordState::default()
        };
        assert_eq!(plain.change_outcome(false, false), PasswordChange::Applied);
        assert_eq!(expired.change_outcome(true, false), PasswordChange::Applied);
        assert_eq!(
            plain.change_outcome(true, false),
            PasswordChange::NotApplied
        );
    }

    #[test]
    fn the_two_step_form_refuses_an_address_without_a_password() {
        assert_eq!(
            two_step_problem("a", "b", ""),
            Some(TwoStepProblem::Mismatch)
        );
        assert_eq!(
            two_step_problem("", "", "me@example.com"),
            Some(TwoStepProblem::EmailWithoutPassword)
        );
        assert_eq!(two_step_problem("", "", ""), None);
        assert_eq!(two_step_problem("pw", "pw", "me@example.com"), None);
    }

    /// Every setting is reachable: on a page of its own, or as the
    /// companion on another's, and never both.
    #[test]
    fn every_privacy_setting_has_exactly_one_place() {
        let all = PrivacySetting::ALL;
        for setting in all {
            let pages = PrivacySetting::PAGES
                .iter()
                .filter(|page| **page == setting)
                .count();
            let companions = PrivacySetting::PAGES
                .iter()
                .filter(|page| page.companion() == Some(setting))
                .count();
            assert_eq!(pages + companions, 1, "{setting:?}");
        }
        let ids: HashSet<&str> = all.iter().map(|setting| setting.id()).collect();
        assert_eq!(ids.len(), all.len());
    }

    /// Finding by number is open to everybody or to contacts, and shows a
    /// stricter answer set elsewhere as it is rather than as one it offers.
    #[test]
    fn a_setting_offers_only_the_answers_telegram_takes() {
        let find = PrivacySetting::FoundByPhoneNumber;
        assert_eq!(
            find.offered_rules(),
            [PrivacyRule::Everybody, PrivacyRule::Contacts]
        );
        assert_eq!(
            find.rules_shown(PrivacyRule::Nobody),
            [
                PrivacyRule::Everybody,
                PrivacyRule::Contacts,
                PrivacyRule::Nobody
            ]
        );
        assert!(!find.has_exceptions());
        assert_eq!(
            PrivacySetting::Calls.rules_shown(PrivacyRule::Nobody),
            PrivacyRule::ALL
        );
        assert_eq!(
            PrivacySetting::Bio.to_json()["@type"],
            "userPrivacySettingShowBio"
        );
        assert_eq!(
            PrivacySetting::PeerToPeerCalls.to_json()["@type"],
            "userPrivacySettingAllowPeerToPeerCalls"
        );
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
        // The answer is the catch-all, not whatever happens to lead the list.
        let excepted = serde_json::json!({
            "rules": [
                {"@type": "userPrivacySettingRuleAllowUsers", "user_ids": [3]},
                {"@type": "userPrivacySettingRuleAllowAll"},
            ]
        });
        assert_eq!(PrivacyRule::parse(&excepted), PrivacyRule::Everybody);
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
    fn the_idle_limit_is_read_with_the_device_list() {
        let answer = serde_json::json!({
            "@type": "sessions",
            "sessions": [
                {"@type": "session", "id": "11", "is_current": true, "application_name": "Lingram"},
                {"@type": "session", "id": "12", "is_current": false},
            ],
            "inactive_session_ttl_days": 90,
        });
        let read = ActiveSessions::parse(&answer);
        assert_eq!(read.inactive_session_ttl_days, Some(90));
        assert_eq!(
            read.sessions.iter().map(|s| s.id).collect::<Vec<_>>(),
            [11, 12]
        );
        // An answer without the limit draws none, not a default.
        let bare = ActiveSessions::parse(&serde_json::json!({"sessions": []}));
        assert_eq!(bare.inactive_session_ttl_days, None);
        // Nor does one outside the 1–366 days TDLib documents and accepts.
        let ttl = |days: i64| {
            ActiveSessions::parse(&serde_json::json!({"inactive_session_ttl_days": days}))
                .inactive_session_ttl_days
        };
        assert_eq!((ttl(1), ttl(366)), (Some(1), Some(366)));
        assert_eq!((ttl(0), ttl(367), ttl(-7)), (None, None, None));
    }

    #[test]
    fn a_blocked_sender_without_its_identifier_is_not_read_as_another_one() {
        let user = serde_json::json!({"@type": "messageSenderUser", "user_id": 5});
        assert_eq!(BlockedSender::parse(&user).map(|s| s.to_json()), Some(user));
        let chat =
            serde_json::json!({"@type": "messageSenderChat", "chat_id": -1_000_000_000_007_i64});
        assert_eq!(BlockedSender::parse(&chat).map(|s| s.to_json()), Some(chat));
        // Written back, either of these was `messageSenderChat { chat_id: 0 }`.
        for unreadable in [
            serde_json::json!({"@type": "messageSenderUser"}),
            serde_json::json!({"@type": "messageSenderUser", "user_id": 0}),
            serde_json::json!({"@type": "messageSenderChat", "chat_id": "x"}),
            serde_json::json!({"@type": "messageSenderNobody", "user_id": 5}),
        ] {
            assert_eq!(BlockedSender::parse(&unreadable), None, "{unreadable}");
        }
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

    /// Each subtitle is one whole sentence per case in the catalog, so
    /// Turkish keeps its own word order and never pluralises after a number.
    #[test]
    fn settings_subtitles_read_in_turkish() {
        let rules = PrivacyRules {
            base: PrivacyRule::Contacts,
            allowed_users: vec![7],
            restricted_users: vec![9, 11],
            ..PrivacyRules::default()
        };
        let password = PasswordState {
            has_password: true,
            hint: "kedi".to_owned(),
            has_recovery_email: true,
            login_email_pattern: String::new(),
            recovery_code: None,
        };
        let proxy = ProxyEntry {
            id: 1,
            server: "10.0.0.1".to_owned(),
            port: 1080,
            kind: ProxyKind::Mtproto {
                secret: String::new(),
            },
            is_enabled: true,
        };
        tg_i18n::with_language("tr", || {
            assert_eq!(
                rules.describe(),
                "Kişilerim, her zaman izin verilen 1 kişi, hiç izin verilmeyen 2 kişi"
            );
            assert_eq!(
                password.describe(),
                "Açık, ipucu “kedi”, kurtarma e-postası ayarlı"
            );
            assert_eq!(proxy.describe(), "10.0.0.1:1080, MTProto, kullanımda");
            assert_eq!(auto_delete_labels()[0], "Kapalı");
        });
        assert_eq!(password.describe(), "On, hint “kedi”, recovery email set");
        assert_eq!(
            auto_delete_labels(),
            ["Off", "After 1 day", "After 1 week", "After 1 month"]
        );
    }
}
