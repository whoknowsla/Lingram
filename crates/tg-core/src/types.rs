//! Hand-typed domain subset of TDLib objects (ADR-1 option 2).
//!
//! Parsed from `serde_json::Value` with tolerant accessors: unknown
//! constructors degrade to explicit `Unsupported`/`Other` variants instead of
//! failing the update stream. int64-typed TDLib fields arrive as JSON strings
//! (`order`, `media_album_id`) and are parsed here.

use serde_json::{json, Value};
use tg_i18n::t;

pub type ChatId = i64;
pub type MessageId = i64;
pub type MessageThreadId = i64;
/// A forum topic's identifier. TDLib types it `int32`, but it is carried as
/// `i64` here like every other id so nothing has to widen at a boundary.
pub type ForumTopicId = i64;
pub type UserId = i64;
pub type FileId = i32;
pub type CallId = i32;

/// One ordinary text message, for the tests of the layers that arrange
/// messages rather than parse them. With the `test-support` feature the
/// crates above use it too, so a new field is added in one place.
#[cfg(any(test, feature = "test-support"))]
pub fn test_message(id: MessageId, date: i64, sender: UserId, outgoing: bool) -> Message {
    Message {
        id,
        chat_id: 1,
        sender_user_id: Some(sender),
        sender_chat_id: None,
        via_bot_user_id: None,
        date,
        edit_date: 0,
        is_outgoing: outgoing,
        is_channel_post: false,
        is_pinned: false,
        topic: None,
        reply_info: None,
        reply_to: None,
        sending_state: SendingState::Sent,
        content: MessageContent::Text(FormattedText::plain(format!("m{id}"))),
        is_service: false,
        content_type: "messageText".into(),
        forward_origin: None,
        reactions: Vec::new(),
        reply_markup: ReplyMarkup::default(),
    }
}

/// A person known only by id and names: not a contact, no username, no
/// phone number, presence unknown. Tests change the fields they are about
/// with struct update syntax.
#[cfg(any(test, feature = "test-support"))]
pub fn test_user(id: UserId, first_name: &str, last_name: &str) -> User {
    User {
        id,
        first_name: first_name.into(),
        last_name: last_name.into(),
        phone_number: String::new(),
        usernames: Vec::new(),
        kind: UserKind::Regular,
        is_online: false,
        presence: UserPresence::Unknown,
        is_premium: false,
        is_contact: false,
        is_mutual_contact: false,
        reads_all_group_messages: false,
    }
}

/// A one-to-one chat with person `id`, in no chat list, with nothing in
/// it and the default permissions. Tests change the fields they are about
/// with struct update syntax.
#[cfg(any(test, feature = "test-support"))]
pub fn test_chat(id: ChatId, title: &str) -> Chat {
    Chat {
        action_bar: None,
        id,
        kind: ChatKind::Private { user_id: id },
        supergroup_id: 0,
        basic_group_id: 0,
        title: title.into(),
        photo: None,
        permissions: Default::default(),
        positions: Vec::new(),
        last_message: None,
        draft: None,
        unread_count: 0,
        unread_mention_count: 0,
        unread_reaction_count: 0,
        last_read_inbox_message_id: 0,
        last_read_outbox_message_id: 0,
        is_marked_as_unread: false,
        is_muted: false,
        mute_setting: Default::default(),
        online_member_count: 0,
        message_auto_delete_time: 0,
        can_be_deleted_only_for_self: false,
        can_be_deleted_for_all_users: false,
        video_chat: None,
        block_list: None,
        can_be_reported: false,
        view_as_topics: false,
    }
}

/// TDLib's `chatPosition` array, in the order the server gave it.
pub(crate) fn parse_positions(v: &Value) -> Vec<ChatPosition> {
    v.as_array()
        .map(|items| items.iter().map(ChatPosition::parse).collect())
        .unwrap_or_default()
}

/// An object-valued field, absent when TDLib sent nothing or sent a value of
/// another shape.
pub(crate) fn object_field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|value| value.is_object())
}

/// The mute half of a chat's or a forum topic's own
/// `chatNotificationSettings`.
///
/// `mute_for` alone does not say whether the chat is muted: with
/// `use_default_mute_for` set, TDLib uses the default instead — the scope's
/// for a chat (`scopeNotificationSettings`), the forum chat's for a topic —
/// and still reports the chat's own `mute_for`, which is 0 for a chat that
/// has never been muted by itself. So both halves are kept, and the muted
/// flag a surface reads is [`MuteSetting::resolve`] against that default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MuteSetting {
    /// `use_default_mute_for`: the default decides, not `muted`.
    pub follows_default: bool,
    /// `mute_for > 0`: the chat's own choice.
    pub muted: bool,
}

impl MuteSetting {
    /// From a `chatNotificationSettings` object.
    pub(crate) fn parse(settings: &Value) -> MuteSetting {
        MuteSetting {
            follows_default: settings["use_default_mute_for"].as_bool().unwrap_or(false),
            muted: settings["mute_for"].as_i64().unwrap_or(0) > 0,
        }
    }

    /// Whether notifications are off, given whether the default is muted.
    pub fn resolve(self, default_muted: bool) -> bool {
        if self.follows_default {
            default_muted
        } else {
            self.muted
        }
    }
}

/// TDLib's `messageReactions.reactions`, in the order the server gave them.
pub(crate) fn parse_reactions(v: &Value) -> Vec<MessageReaction> {
    v.as_array()
        .map(|items| items.iter().filter_map(MessageReaction::parse).collect())
        .unwrap_or_default()
}

/// A TDLib `bytes` field, which travels base64-encoded; empty when absent or
/// malformed.
pub(crate) fn parse_bytes(v: &Value) -> Vec<u8> {
    v.as_str()
        .and_then(crate::waveform::decode_base64)
        .unwrap_or_default()
}

/// A TDLib array parsed item by item; empty when the field is absent or holds
/// anything but an array. Every list this client reads off a response has the
/// same shape, and a missing list is an empty one rather than an error — the
/// surface says "none" either way.
pub(crate) fn parse_list<T>(v: &Value, parse: fn(&Value) -> T) -> Vec<T> {
    v.as_array()
        .map(|items| items.iter().map(parse).collect())
        .unwrap_or_default()
}

/// A TDLib array of strings; empty when the field is absent or holds
/// anything else.
pub(crate) fn parse_string_list(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A TDLib `int64`, which arrives as a JSON string; a number is accepted too.
/// Anything else, or text that is not a number, is 0.
///
/// TDLib's JSON interface encodes `int64` fields as strings. Reading one as a
/// number silently yields zero, which for an id or an ordering key is not a
/// wrong value but a broken one.
pub(crate) fn parse_int64(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

/// A TDLib `int32` (an id of a file, call, group call, secret chat or
/// notification, a port, a layer). Absent, or outside the 32-bit range, is
/// 0 — the "none" every one of these already uses — where `as i32` would
/// have wrapped a malformed value round onto an id that looks real.
pub(crate) fn parse_int32(v: &Value) -> i32 {
    parse_int32_or(v, 0)
}

/// [`parse_int32`] with a default other than 0, for fields whose absence
/// means something else.
pub(crate) fn parse_int32_or(v: &Value, default: i32) -> i32 {
    v.as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Authorization
// ---------------------------------------------------------------------------

/// Whether this account's TDLib database is encrypted at rest, and if not,
/// why. Published per session; see [`crate::keystore`].
pub use crate::keystore::Protection as StorageProtection;
pub use crate::keystore::{DatabaseRefusal, DatabaseState};

/// Mirror of TDLib's authorization state machine. The UI is a pure function
/// of this state and never predicts transitions.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum AuthState {
    #[default]
    WaitTdlibParameters,
    WaitPhoneNumber,
    WaitCode(CodeInfo),
    WaitOtherDeviceConfirmation {
        link: String,
    },
    WaitEmailAddress {
        allow_apple_id: bool,
        allow_google_id: bool,
    },
    WaitEmailCode {
        pattern: String,
        length: i64,
        allow_apple_id: bool,
        allow_google_id: bool,
    },
    WaitPassword {
        hint: String,
        has_recovery_email_address: bool,
        recovery_pattern: String,
    },
    WaitRegistration,
    Ready,
    LoggingOut,
    Closing,
    Closed,
    /// Unknown future state — rendered as an error screen, never a crash.
    Unknown(String),
}

/// Where a sign-in code went.
///
/// `Debug` is derived, phone number and all, where `CallState` and
/// `CallServerType` redact theirs: redaction in `Debug` is kept for
/// credentials — a call key, a relay password, a proxy secret, the API
/// hash — which grant access to whoever reads them off a log line. A phone
/// number is personal, not a key, and like the one on `User` and
/// `ChatProfile` it is kept out of logs where logs are written: nothing
/// logs an `AuthState`, and TDLib traffic is logged by `@type` alone.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeInfo {
    /// Code length (0 = unknown).
    pub length: i64,
    /// Human description of the delivery channel ("Telegram", "SMS"…).
    pub via: String,
    /// The number the code was sent to, as TDLib has it — what the user
    /// checks for a typo before going back to change it.
    pub phone_number: String,
}

impl AuthState {
    /// Whether the sign-in can go back from here to a different phone
    /// number. TDLib takes `setAuthenticationPhoneNumber` at the phone-number
    /// step and, with no query pending, at every step that follows one —
    /// the code, the email address and its code, the two-step password and
    /// registration — so a wrong number is corrected rather than abandoned.
    /// (TDLib's `authorizationStateWaitPremiumPurchase` is not modelled.)
    pub fn can_change_phone_number(&self) -> bool {
        matches!(
            self,
            AuthState::WaitPhoneNumber
                | AuthState::WaitCode(_)
                | AuthState::WaitEmailAddress { .. }
                | AuthState::WaitEmailCode { .. }
                | AuthState::WaitPassword { .. }
                | AuthState::WaitRegistration
        )
    }

    /// Whether the way back from here to the phone number is starting the
    /// sign-in over. The QR step is the one TDLib will not take a number at
    /// (`AuthManager::set_phone_number` refuses
    /// `authorizationStateWaitOtherDeviceConfirmation`), and it keeps that
    /// step across a restart (`DbState::wait_qr_code_confirmation`), so the
    /// only way off it is `logOut` and a fresh client. Never true where
    /// [`AuthState::can_change_phone_number`] is: a state that takes a number
    /// keeps what the sign-in has done so far.
    pub fn restarts_for_phone_number(&self) -> bool {
        matches!(self, AuthState::WaitOtherDeviceConfirmation { .. })
    }

    pub fn parse(state: &Value) -> AuthState {
        match state["@type"].as_str().unwrap_or("") {
            "authorizationStateWaitTdlibParameters" => AuthState::WaitTdlibParameters,
            "authorizationStateWaitPhoneNumber" => AuthState::WaitPhoneNumber,
            "authorizationStateWaitCode" => {
                let ty = &state["code_info"]["type"];
                // Product names stay as they are; the rest are wording.
                let via = match ty["@type"].as_str().unwrap_or("") {
                    "authenticationCodeTypeTelegramMessage" => "Telegram".to_owned(),
                    "authenticationCodeTypeSms"
                    | "authenticationCodeTypeSmsWord"
                    | "authenticationCodeTypeSmsPhrase" => "SMS".to_owned(),
                    "authenticationCodeTypeCall" => t!("core-code-via-call"),
                    "authenticationCodeTypeFlashCall" => t!("core-code-via-flash-call"),
                    "authenticationCodeTypeMissedCall" => t!("core-code-via-missed-call"),
                    "authenticationCodeTypeFragment" => "Fragment".to_owned(),
                    "authenticationCodeTypeFirebaseAndroid"
                    | "authenticationCodeTypeFirebaseIos" => t!("core-code-via-app"),
                    _ => t!("core-code-via-message"),
                };
                AuthState::WaitCode(CodeInfo {
                    length: ty["length"].as_i64().unwrap_or(0),
                    via,
                    phone_number: state["code_info"]["phone_number"]
                        .as_str()
                        .unwrap_or("")
                        .to_owned(),
                })
            }
            "authorizationStateWaitOtherDeviceConfirmation" => {
                AuthState::WaitOtherDeviceConfirmation {
                    link: state["link"].as_str().unwrap_or("").to_owned(),
                }
            }
            "authorizationStateWaitEmailAddress" => AuthState::WaitEmailAddress {
                allow_apple_id: state["allow_apple_id"].as_bool().unwrap_or(false),
                allow_google_id: state["allow_google_id"].as_bool().unwrap_or(false),
            },
            "authorizationStateWaitEmailCode" => AuthState::WaitEmailCode {
                pattern: state["code_info"]["email_address_pattern"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                length: state["code_info"]["length"].as_i64().unwrap_or(0),
                allow_apple_id: state["allow_apple_id"].as_bool().unwrap_or(false),
                allow_google_id: state["allow_google_id"].as_bool().unwrap_or(false),
            },
            "authorizationStateWaitPassword" => AuthState::WaitPassword {
                hint: state["password_hint"].as_str().unwrap_or("").to_owned(),
                has_recovery_email_address: state["has_recovery_email_address"]
                    .as_bool()
                    .unwrap_or(false),
                recovery_pattern: state["recovery_email_address_pattern"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
            },
            "authorizationStateWaitRegistration" => AuthState::WaitRegistration,
            "authorizationStateReady" => AuthState::Ready,
            "authorizationStateLoggingOut" => AuthState::LoggingOut,
            "authorizationStateClosing" => AuthState::Closing,
            "authorizationStateClosed" => AuthState::Closed,
            other => AuthState::Unknown(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionState {
    WaitingForNetwork,
    Connecting,
    ConnectingToProxy,
    Updating,
    #[default]
    Ready,
}

impl ConnectionState {
    pub fn parse(state: &Value) -> ConnectionState {
        match state["@type"].as_str().unwrap_or("") {
            "connectionStateWaitingForNetwork" => ConnectionState::WaitingForNetwork,
            "connectionStateConnectingToProxy" => ConnectionState::ConnectingToProxy,
            "connectionStateConnecting" => ConnectionState::Connecting,
            "connectionStateUpdating" => ConnectionState::Updating,
            _ => ConnectionState::Ready,
        }
    }
}

// ---------------------------------------------------------------------------
// Desktop notifications
// ---------------------------------------------------------------------------

/// Stable TDLib notification identity. Notification ids are unique only
/// inside their notification group, so both values are required when a
/// desktop notification is updated or withdrawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationKey {
    pub group_id: i32,
    pub id: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationGroupKind {
    Messages,
    Mentions,
    SecretChat,
    Calls,
    Other,
}

impl NotificationGroupKind {
    pub fn parse(v: &Value) -> Self {
        match v["@type"].as_str().unwrap_or("") {
            "notificationGroupTypeMessages" => Self::Messages,
            "notificationGroupTypeMentions" => Self::Mentions,
            "notificationGroupTypeSecretChat" => Self::SecretChat,
            "notificationGroupTypeCalls" => Self::Calls,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotificationPayload {
    Message {
        message: Box<Message>,
        show_preview: bool,
    },
    PushMessage {
        message_id: MessageId,
        sender_name: String,
        summary: String,
    },
    SecretChat,
    Call,
    Other,
}

/// A notification payload mirrored in `Store`. GTK receives only its key in
/// the semantic event and re-reads this value after the reducer has committed
/// the update.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationItem {
    pub key: NotificationKey,
    pub chat_id: ChatId,
    pub date: i64,
    pub is_silent: bool,
    pub group_kind: NotificationGroupKind,
    pub payload: NotificationPayload,
}

impl NotificationItem {
    pub fn parse(
        group_id: i32,
        chat_id: ChatId,
        group_kind: NotificationGroupKind,
        v: &Value,
    ) -> Self {
        let payload = match v["type"]["@type"].as_str().unwrap_or("") {
            "notificationTypeNewMessage" => NotificationPayload::Message {
                message: Box::new(Message::parse(&v["type"]["message"])),
                show_preview: v["type"]["show_preview"].as_bool().unwrap_or(false),
            },
            "notificationTypeNewPushMessage" => NotificationPayload::PushMessage {
                message_id: parse_int64(&v["type"]["message_id"]),
                sender_name: spoken(&v["type"]["sender_name"]),
                summary: push_content_summary(&v["type"]["content"]),
            },
            "notificationTypeNewSecretChat" => NotificationPayload::SecretChat,
            "notificationTypeNewCall" => NotificationPayload::Call,
            _ => NotificationPayload::Other,
        };
        Self {
            key: NotificationKey {
                group_id,
                id: parse_int32(&v["id"]),
            },
            chat_id,
            date: v["date"].as_i64().unwrap_or(0),
            is_silent: v["is_silent"].as_bool().unwrap_or(false),
            group_kind,
            payload,
        }
    }

    pub fn message_id(&self) -> MessageId {
        match &self.payload {
            NotificationPayload::Message { message, .. } => message.id,
            NotificationPayload::PushMessage { message_id, .. } => *message_id,
            _ => 0,
        }
    }

    /// Whether the notification may carry the message's text. `chat_kind` is
    /// the kind of the chat the item belongs to, `None` when the store cannot
    /// resolve it. The chat decides, not the notification group: a message in
    /// a secret chat arrives in an ordinary `notificationGroupTypeMessages`
    /// group, and `notificationGroupTypeSecretChat` only ever holds the
    /// invitation. An unresolved chat is treated as possibly secret.
    ///
    /// A push notification has no `show_preview` to honour: the schema gives
    /// `notificationTypeNewPushMessage` none, because the server applies
    /// the account's preview setting before the push is sent, and a push it
    /// has hidden reaches TDLib as `pushMessageContentHidden`, which carries
    /// no text. (This client never registers for pushes in any case, so
    /// TDLib does not produce them.)
    pub fn permits_preview(&self, chat_kind: Option<&ChatKind>) -> bool {
        chat_kind.is_some_and(|kind| !matches!(kind, ChatKind::Secret { .. }))
            && self.group_kind != NotificationGroupKind::SecretChat
            && matches!(
                &self.payload,
                NotificationPayload::Message {
                    show_preview: true,
                    ..
                } | NotificationPayload::PushMessage { .. }
            )
    }
}

/// The preview of a push notification. Its text is the sender's and goes
/// straight into a desktop notification, so it is filtered here like every
/// other remote string at this boundary; there are no entities that need it
/// kept whole.
fn push_content_summary(v: &Value) -> String {
    let text = spoken(&v["text"]);
    let text = text.trim();
    if !text.is_empty() {
        return text.to_owned();
    }
    match v["@type"].as_str().unwrap_or("") {
        "pushMessageContentPhoto" => t!("core-kind-photo"),
        "pushMessageContentVideo" => t!("core-kind-video"),
        "pushMessageContentAnimation" => t!("core-kind-gif"),
        "pushMessageContentAudio" => t!("core-kind-music"),
        "pushMessageContentVoiceNote" => t!("core-kind-voice"),
        "pushMessageContentVideoNote" => t!("core-kind-round"),
        "pushMessageContentDocument" => t!("core-kind-document"),
        "pushMessageContentSticker" => t!("core-kind-sticker"),
        "pushMessageContentPoll" => t!("core-kind-poll"),
        "pushMessageContentContact" => t!("core-kind-contact"),
        "pushMessageContentLocation" | "pushMessageContentLiveLocation" => {
            t!("core-kind-location")
        }
        "pushMessageContentGame" => t!("core-kind-game"),
        "pushMessageContentInvoice" => t!("core-kind-invoice"),
        "pushMessageContentScreenshotTaken" => t!("core-push-screenshot"),
        "pushMessageContentHidden" => t!("core-push-new-message"),
        _ => t!("core-push-new-message"),
    }
}

// ---------------------------------------------------------------------------
// Chats
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChatListKey {
    #[default]
    Main,
    Archive,
    Folder(i64),
}

impl ChatListKey {
    pub fn parse(list: &Value) -> ChatListKey {
        match list["@type"].as_str().unwrap_or("") {
            "chatListArchive" => ChatListKey::Archive,
            "chatListFolder" => ChatListKey::Folder(list["chat_folder_id"].as_i64().unwrap_or(0)),
            _ => ChatListKey::Main,
        }
    }

    pub fn to_json(self) -> Value {
        match self {
            ChatListKey::Main => serde_json::json!({"@type": "chatListMain"}),
            ChatListKey::Archive => serde_json::json!({"@type": "chatListArchive"}),
            ChatListKey::Folder(id) => {
                serde_json::json!({"@type": "chatListFolder", "chat_folder_id": id})
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatPosition {
    pub list: ChatListKey,
    pub order: i64,
    pub is_pinned: bool,
}

impl ChatPosition {
    pub fn parse(v: &Value) -> ChatPosition {
        ChatPosition {
            list: ChatListKey::parse(&v["list"]),
            order: parse_int64(&v["order"]),
            is_pinned: v["is_pinned"].as_bool().unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Private {
        user_id: UserId,
    },
    BasicGroup,
    Supergroup {
        is_channel: bool,
    },
    Secret {
        user_id: UserId,
        /// `chatTypeSecret.secret_chat_id`, the key into `Store::secret_chat`.
        /// A secret chat's state, encryption key and layer hang off this id,
        /// not off the chat id.
        secret_chat_id: SecretChatId,
    },
}

impl ChatKind {
    fn parse(v: &Value) -> ChatKind {
        match v["@type"].as_str().unwrap_or("") {
            "chatTypeBasicGroup" => ChatKind::BasicGroup,
            "chatTypeSupergroup" => ChatKind::Supergroup {
                is_channel: v["is_channel"].as_bool().unwrap_or(false),
            },
            "chatTypeSecret" => ChatKind::Secret {
                user_id: v["user_id"].as_i64().unwrap_or(0),
                secret_chat_id: parse_int32(&v["secret_chat_id"]),
            },
            _ => ChatKind::Private {
                user_id: v["user_id"].as_i64().unwrap_or(0),
            },
        }
    }

    /// Whether this chat is a broadcast channel rather than a group.
    pub fn is_channel(&self) -> bool {
        matches!(self, ChatKind::Supergroup { is_channel: true })
    }

    /// The person on the other side of a one-to-one chat. `None` for a group
    /// or a channel, which have no single peer to name, block or call.
    pub fn peer_user_id(&self) -> Option<UserId> {
        match self {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => Some(*user_id),
            _ => None,
        }
    }

    /// The secret chat behind this chat, if it is one.
    pub fn secret_chat_id(&self) -> Option<SecretChatId> {
        match self {
            ChatKind::Secret { secret_chat_id, .. } => Some(*secret_chat_id),
            _ => None,
        }
    }
}

/// TDLib's `secretChat.id` — an `int32`, unrelated to the chat id.
pub type SecretChatId = i32;

/// How far a secret chat has got through key exchange (`SecretChatState`).
/// Only `Ready` can carry messages; the other two are what the conversation
/// and the chat row report instead of a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretChatState {
    /// Waiting for the other device to come online and accept.
    Pending,
    Ready,
    /// Cancelled, by either side or by the server.
    Closed,
}

impl SecretChatState {
    fn parse(v: &Value) -> SecretChatState {
        match v["@type"].as_str().unwrap_or("") {
            "secretChatStateReady" => SecretChatState::Ready,
            "secretChatStateClosed" => SecretChatState::Closed,
            _ => SecretChatState::Pending,
        }
    }
}

/// TDLib's `secretChat`. `key_hash` is the fingerprint both devices compare
/// to confirm no one is between them; it is the whole point of the type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretChat {
    pub id: SecretChatId,
    pub user_id: UserId,
    pub state: SecretChatState,
    /// True when this account created the chat.
    pub is_outbound: bool,
    pub key_hash: Vec<u8>,
    pub layer: i32,
}

impl SecretChat {
    pub fn parse(v: &Value) -> SecretChat {
        SecretChat {
            id: parse_int32(&v["id"]),
            user_id: v["user_id"].as_i64().unwrap_or(0),
            state: SecretChatState::parse(&v["state"]),
            is_outbound: v["is_outbound"].as_bool().unwrap_or(false),
            // TDLib carries `bytes` fields base64-encoded over the JSON
            // interface, the same as a voice note's waveform.
            key_hash: parse_bytes(&v["key_hash"]),
            layer: parse_int32(&v["layer"]),
        }
    }
}

/// What everyone in a chat may do (TDLib `chatPermissions`).
///
/// The whole set is modelled, not the subset "may I post here" needs: the
/// permissions editor writes `setChatPermissions`, which replaces the object
/// wholesale, so a field this client did not read back would be silently
/// reset to false the first time anything else was changed.
///
/// An absent or malformed object reads as [`ChatPermissions::NONE`], never as
/// `default()`'s everything-allowed (see [`ChatPermissions::parse`]): the
/// edit surface writes what it read back through `setChatPermissions`, and
/// reading "allowed" for a restriction it could not see would lift it. The
/// schema makes `chat.permissions` and the other fields read here
/// mandatory, so this is a malformed answer's reading, not a live one's.
/// `default()` is for a chat with no restrictions at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatPermissions {
    pub can_send_basic_messages: bool,
    pub can_send_audios: bool,
    pub can_send_documents: bool,
    pub can_send_photos: bool,
    pub can_send_videos: bool,
    pub can_send_video_notes: bool,
    pub can_send_voice_notes: bool,
    pub can_send_polls: bool,
    pub can_send_other_messages: bool,
    pub can_add_link_previews: bool,
    pub can_react_to_messages: bool,
    /// Changing one's own member tag (TDLib: "may change the tag of self").
    /// Not offered by this client's permissions page, but kept through the
    /// round trip, because `setChatPermissions` replaces the whole object and
    /// omitting it would revoke it.
    pub can_edit_tag: bool,
    pub can_change_info: bool,
    pub can_invite_users: bool,
    pub can_pin_messages: bool,
    pub can_create_topics: bool,
}

impl Default for ChatPermissions {
    fn default() -> Self {
        ChatPermissions::ALL
    }
}

impl ChatPermissions {
    pub fn parse(v: &Value) -> ChatPermissions {
        if !v.is_object() {
            // `NONE`, never `default()`. Every flag in `default()` is `true`,
            // which is the right answer for a chat nobody has restricted and
            // exactly the wrong one for a *missing* permissions object: a
            // restricted member would read as unrestricted, and because
            // `chat_edit_state` feeds these straight into
            // `chat_admin::plan` -> `setChatPermissions`, the next save would
            // write all-true back to the server. The per-field default three
            // lines down is already `false` for the same reason.
            return ChatPermissions::NONE;
        }
        let flag = |name: &str| v[name].as_bool().unwrap_or(false);
        ChatPermissions {
            can_send_basic_messages: flag("can_send_basic_messages"),
            can_send_audios: flag("can_send_audios"),
            can_send_documents: flag("can_send_documents"),
            can_send_photos: flag("can_send_photos"),
            can_send_videos: flag("can_send_videos"),
            can_send_video_notes: flag("can_send_video_notes"),
            can_send_voice_notes: flag("can_send_voice_notes"),
            can_send_polls: flag("can_send_polls"),
            can_send_other_messages: flag("can_send_other_messages"),
            can_add_link_previews: flag("can_add_link_previews"),
            can_react_to_messages: flag("can_react_to_messages"),
            can_edit_tag: flag("can_edit_tag"),
            can_change_info: flag("can_change_info"),
            can_invite_users: flag("can_invite_users"),
            can_pin_messages: flag("can_pin_messages"),
            can_create_topics: flag("can_create_topics"),
        }
    }

    /// The request shape `setChatPermissions` expects. Every field is sent,
    /// because TDLib replaces the whole object.
    pub fn to_json(self) -> Value {
        json!({
            "@type": "chatPermissions",
            "can_send_basic_messages": self.can_send_basic_messages,
            "can_send_audios": self.can_send_audios,
            "can_send_documents": self.can_send_documents,
            "can_send_photos": self.can_send_photos,
            "can_send_videos": self.can_send_videos,
            "can_send_video_notes": self.can_send_video_notes,
            "can_send_voice_notes": self.can_send_voice_notes,
            "can_send_polls": self.can_send_polls,
            "can_send_other_messages": self.can_send_other_messages,
            "can_add_link_previews": self.can_add_link_previews,
            "can_react_to_messages": self.can_react_to_messages,
            "can_edit_tag": self.can_edit_tag,
            "can_change_info": self.can_change_info,
            "can_invite_users": self.can_invite_users,
            "can_pin_messages": self.can_pin_messages,
            "can_create_topics": self.can_create_topics,
        })
    }

    /// Every permission granted: what a creator or administrator holds
    /// whatever the chat's own defaults say, and the `Default`.
    pub const ALL: ChatPermissions = ChatPermissions {
        can_send_basic_messages: true,
        can_send_audios: true,
        can_send_documents: true,
        can_send_photos: true,
        can_send_videos: true,
        can_send_video_notes: true,
        can_send_voice_notes: true,
        can_send_polls: true,
        can_send_other_messages: true,
        can_add_link_previews: true,
        can_react_to_messages: true,
        can_edit_tag: true,
        can_change_info: true,
        can_invite_users: true,
        can_pin_messages: true,
        can_create_topics: true,
    };

    pub const NONE: ChatPermissions = ChatPermissions {
        can_send_basic_messages: false,
        can_send_audios: false,
        can_send_documents: false,
        can_send_photos: false,
        can_send_videos: false,
        can_send_video_notes: false,
        can_send_voice_notes: false,
        can_send_polls: false,
        can_send_other_messages: false,
        can_add_link_previews: false,
        can_react_to_messages: false,
        can_edit_tag: false,
        can_change_info: false,
        can_invite_users: false,
        can_pin_messages: false,
        can_create_topics: false,
    };
}

/// TDLib's `chatAdministratorRights`, every field of it.
///
/// All seventeen are modelled for the same reason `ChatPermissions` models
/// every field: `setChatMemberStatus` replaces the whole status object, so a
/// right this client read but did not write back would be revoked the first
/// time anything else about that administrator changed. Which of them the
/// surface may *offer* is a separate question, answered by
/// `moderation::grantable_rights`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatAdministratorRights {
    pub can_manage_chat: bool,
    /// Rename the chat, change its description, photo or username.
    pub can_change_info: bool,
    pub can_post_messages: bool,
    pub can_edit_messages: bool,
    pub can_delete_messages: bool,
    pub can_invite_users: bool,
    /// Edit the default member permissions and restrict members, which is
    /// what gates the permissions editor and every moderation action on
    /// another member.
    pub can_restrict_members: bool,
    pub can_pin_messages: bool,
    pub can_manage_topics: bool,
    pub can_promote_members: bool,
    pub can_manage_video_chats: bool,
    pub can_post_stories: bool,
    pub can_edit_stories: bool,
    pub can_delete_stories: bool,
    pub can_manage_direct_messages: bool,
    pub can_manage_tags: bool,
    pub is_anonymous: bool,
}

impl ChatAdministratorRights {
    pub fn parse(v: &Value) -> ChatAdministratorRights {
        let flag = |name: &str| v[name].as_bool().unwrap_or(false);
        ChatAdministratorRights {
            can_manage_chat: flag("can_manage_chat"),
            can_change_info: flag("can_change_info"),
            can_post_messages: flag("can_post_messages"),
            can_edit_messages: flag("can_edit_messages"),
            can_delete_messages: flag("can_delete_messages"),
            can_invite_users: flag("can_invite_users"),
            can_restrict_members: flag("can_restrict_members"),
            can_pin_messages: flag("can_pin_messages"),
            can_manage_topics: flag("can_manage_topics"),
            can_promote_members: flag("can_promote_members"),
            can_manage_video_chats: flag("can_manage_video_chats"),
            can_post_stories: flag("can_post_stories"),
            can_edit_stories: flag("can_edit_stories"),
            can_delete_stories: flag("can_delete_stories"),
            can_manage_direct_messages: flag("can_manage_direct_messages"),
            can_manage_tags: flag("can_manage_tags"),
            is_anonymous: flag("is_anonymous"),
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "@type": "chatAdministratorRights",
            "can_manage_chat": self.can_manage_chat,
            "can_change_info": self.can_change_info,
            "can_post_messages": self.can_post_messages,
            "can_edit_messages": self.can_edit_messages,
            "can_delete_messages": self.can_delete_messages,
            "can_invite_users": self.can_invite_users,
            "can_restrict_members": self.can_restrict_members,
            "can_pin_messages": self.can_pin_messages,
            "can_manage_topics": self.can_manage_topics,
            "can_promote_members": self.can_promote_members,
            "can_manage_video_chats": self.can_manage_video_chats,
            "can_post_stories": self.can_post_stories,
            "can_edit_stories": self.can_edit_stories,
            "can_delete_stories": self.can_delete_stories,
            "can_manage_direct_messages": self.can_manage_direct_messages,
            "can_manage_tags": self.can_manage_tags,
            "is_anonymous": self.is_anonymous,
        })
    }

    /// Whether any right at all is granted. An administrator with none is
    /// treated as a demotion, because that is what the server does with it.
    pub fn any(self) -> bool {
        self != ChatAdministratorRights::default()
    }
}

/// A member's standing in a group or channel (TDLib `ChatMemberStatus`).
///
/// Every field TDLib carries is modelled, not only the ones "may I post here"
/// needs: this type is now written back through `setChatMemberStatus`, which
/// replaces the status wholesale. The one exception is
/// `chatMemberStatusMember.member_until_date`, which the schema says is
/// *ignored* in `setChatMemberStatus` — it describes an expiring subscription
/// and cannot be corrupted by omission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatMemberStatus {
    Creator {
        is_anonymous: bool,
        is_member: bool,
    },
    Administrator {
        /// Whether *this* account may change that administrator's rights.
        /// TDLib decides it, and every moderation entry is gated on it.
        can_be_edited: bool,
        rights: ChatAdministratorRights,
    },
    #[default]
    Member,
    Restricted {
        is_member: bool,
        /// Unix time the restriction lifts, 0 for forever.
        restricted_until_date: i64,
        permissions: ChatPermissions,
    },
    Left,
    Banned {
        /// Unix time the ban lifts, 0 for forever. Always 0 in basic groups.
        banned_until_date: i64,
    },
}

impl ChatMemberStatus {
    pub fn parse(v: &Value) -> ChatMemberStatus {
        match v["@type"].as_str().unwrap_or("") {
            "chatMemberStatusCreator" => ChatMemberStatus::Creator {
                is_anonymous: v["is_anonymous"].as_bool().unwrap_or(false),
                is_member: v["is_member"].as_bool().unwrap_or(true),
            },
            "chatMemberStatusAdministrator" => ChatMemberStatus::Administrator {
                can_be_edited: v["can_be_edited"].as_bool().unwrap_or(false),
                rights: ChatAdministratorRights::parse(&v["rights"]),
            },
            "chatMemberStatusRestricted" => ChatMemberStatus::Restricted {
                is_member: v["is_member"].as_bool().unwrap_or(false),
                restricted_until_date: v["restricted_until_date"].as_i64().unwrap_or(0),
                permissions: ChatPermissions::parse(&v["permissions"]),
            },
            "chatMemberStatusLeft" => ChatMemberStatus::Left,
            "chatMemberStatusBanned" => ChatMemberStatus::Banned {
                banned_until_date: v["banned_until_date"].as_i64().unwrap_or(0),
            },
            _ => ChatMemberStatus::Member,
        }
    }

    /// The shape `setChatMemberStatus` takes back.
    pub fn to_json(self) -> Value {
        match self {
            ChatMemberStatus::Creator {
                is_anonymous,
                is_member,
            } => json!({
                "@type": "chatMemberStatusCreator",
                "is_anonymous": is_anonymous,
                "is_member": is_member,
            }),
            ChatMemberStatus::Administrator { rights, .. } => json!({
                "@type": "chatMemberStatusAdministrator",
                // `can_be_edited` is TDLib's answer about this account, not a
                // right to hand back; the schema ignores it on the way in.
                "rights": rights.to_json(),
            }),
            ChatMemberStatus::Member => json!({"@type": "chatMemberStatusMember"}),
            ChatMemberStatus::Restricted {
                is_member,
                restricted_until_date,
                permissions,
            } => json!({
                "@type": "chatMemberStatusRestricted",
                "is_member": is_member,
                "restricted_until_date": restricted_until_date,
                "permissions": permissions.to_json(),
            }),
            ChatMemberStatus::Left => json!({"@type": "chatMemberStatusLeft"}),
            ChatMemberStatus::Banned { banned_until_date } => json!({
                "@type": "chatMemberStatusBanned",
                "banned_until_date": banned_until_date,
            }),
        }
    }

    /// The rights this standing carries, with a creator's read as "all of
    /// them": TDLib gives the owner every administrator privilege and says so
    /// in `chatMemberStatusCreator`'s own description.
    pub fn rights(self) -> ChatAdministratorRights {
        match self {
            ChatMemberStatus::Creator { is_anonymous, .. } => ChatAdministratorRights {
                can_manage_chat: true,
                can_change_info: true,
                can_post_messages: true,
                can_edit_messages: true,
                can_delete_messages: true,
                can_invite_users: true,
                can_restrict_members: true,
                can_pin_messages: true,
                can_manage_topics: true,
                can_promote_members: true,
                can_manage_video_chats: true,
                can_post_stories: true,
                can_edit_stories: true,
                can_delete_stories: true,
                can_manage_direct_messages: true,
                can_manage_tags: true,
                is_anonymous,
            },
            ChatMemberStatus::Administrator { rights, .. } => rights,
            _ => ChatAdministratorRights::default(),
        }
    }

    /// An ordinary owner — a member of the chat, not anonymous. Named
    /// because "the creator" is what almost every call site means, and
    /// spelling both flags out each time buries the interesting one.
    pub const OWNER: ChatMemberStatus = ChatMemberStatus::Creator {
        is_anonymous: false,
        is_member: true,
    };

    /// An administrator this account may edit, holding exactly `rights`.
    pub fn administrator(rights: ChatAdministratorRights) -> ChatMemberStatus {
        ChatMemberStatus::Administrator {
            can_be_edited: true,
            rights,
        }
    }

    pub fn is_creator(self) -> bool {
        matches!(self, ChatMemberStatus::Creator { .. })
    }

    pub fn is_administrator(self) -> bool {
        matches!(self, ChatMemberStatus::Administrator { .. })
    }

    /// Creator or administrator: the two standings that can moderate at all.
    pub fn is_privileged(self) -> bool {
        self.is_creator() || self.is_administrator()
    }
}

/// A supergroup or channel, kept only for the member status that decides who
/// may post. TDLib always delivers `updateSupergroup` before the chat that
/// refers to it, so the entry exists by the time a chat is opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Supergroup {
    pub id: i64,
    pub status: ChatMemberStatus,
    pub is_channel: bool,
    pub member_count: i64,
    /// A non-member must join before sending. Linked discussion groups with
    /// this false accept comments without silently changing membership.
    pub join_to_send_messages: bool,
    pub join_by_request: bool,
    /// Whether this supergroup is a forum — a chat whose messages live in
    /// topics rather than in one history.
    pub is_forum: bool,
    /// Whether this forum presents its topics as tabs. It is load-bearing
    /// rather than cosmetic: TDLib computes `chat.view_as_topics` as
    /// `is_forum && !is_forum_tabs` (`MessagesManager.cpp:29674`), so a
    /// tabbed forum reports *false* there and would otherwise open as a flat
    /// chat with its topics unreachable.
    pub has_forum_tabs: bool,
}

impl Supergroup {
    pub fn parse(v: &Value) -> Supergroup {
        Supergroup {
            id: v["id"].as_i64().unwrap_or(0),
            status: ChatMemberStatus::parse(&v["status"]),
            is_channel: v["is_channel"].as_bool().unwrap_or(false),
            member_count: v["member_count"].as_i64().unwrap_or(0),
            join_to_send_messages: v["join_to_send_messages"].as_bool().unwrap_or(false),
            join_by_request: v["join_by_request"].as_bool().unwrap_or(false),
            is_forum: v["is_forum"].as_bool().unwrap_or(false),
            has_forum_tabs: v["has_forum_tabs"].as_bool().unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BasicGroup {
    pub id: i64,
    pub status: ChatMemberStatus,
    pub member_count: i64,
}

impl BasicGroup {
    pub fn parse(v: &Value) -> BasicGroup {
        BasicGroup {
            id: v["id"].as_i64().unwrap_or(0),
            status: ChatMemberStatus::parse(&v["status"]),
            member_count: v["member_count"].as_i64().unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub id: ChatId,
    pub kind: ChatKind,
    /// `chatTypeSupergroup.supergroup_id`, 0 for other kinds.
    pub supergroup_id: i64,
    /// `chatTypeBasicGroup.basic_group_id`, 0 for other kinds.
    pub basic_group_id: i64,
    pub title: String,
    /// Progressive chat/profile picture sources advertised by TDLib.
    pub photo: Option<ChatPhoto>,
    pub permissions: ChatPermissions,
    pub positions: Vec<ChatPosition>,
    pub last_message: Option<Message>,
    pub draft: Option<Draft>,
    pub unread_count: i64,
    pub unread_mention_count: i64,
    pub unread_reaction_count: i64,
    pub last_read_inbox_message_id: MessageId,
    pub last_read_outbox_message_id: MessageId,
    pub is_marked_as_unread: bool,
    /// Whether the chat's notifications are off: its own choice, or its
    /// scope's when it follows the scope (`mute_setting`). The store resolves
    /// it against the scope settings it holds whenever the chat or its scope
    /// changes; `Chat::parse` alone cannot know the scope and reads a chat
    /// that follows it as not muted.
    pub is_muted: bool,
    /// The chat's own mute setting, kept so a change of scope can be applied
    /// to the chats that follow it.
    pub mute_setting: MuteSetting,
    /// Live count from `updateChatOnlineMemberCount`; 0 means unknown.
    pub online_member_count: i64,
    /// Seconds after which sent messages delete themselves, 0 for never. In a
    /// secret chat this is Telegram's self-destruct timer.
    pub message_auto_delete_time: i64,
    pub can_be_deleted_only_for_self: bool,
    pub can_be_deleted_for_all_users: bool,
    /// The chat's video chat, if it has ever had one. TDLib keeps this slot
    /// filled with `group_call_id == 0` when no call is running, so an absent
    /// call and an inactive one are the same thing to every consumer.
    pub video_chat: Option<VideoChat>,
    /// The block list this chat's peer is on, `None` when nobody is blocked.
    /// TDLib keeps it on the chat as well as on `userFullInfo`, and the chat
    /// is what every surface here already holds.
    pub block_list: Option<BlockList>,
    /// Whether `reportChat` will be accepted for this chat at all. TDLib is
    /// explicit that a chat may be reported "only from the chat action bar,
    /// or if chat.can_be_reported", so every report entry point is gated on
    /// this flag and is absent rather than present and refused.
    pub can_be_reported: bool,
    /// Whether this forum is meant to be *shown* as topics. TDLib keeps it
    /// apart from `supergroup.is_forum` on purpose: a forum can be read as
    /// one flat history, and this is the reader's choice rather than the
    /// chat's nature.
    pub view_as_topics: bool,
    /// The bar TDLib asks a client to show above a conversation with
    /// someone new: add them as a contact, share the phone number, block or
    /// report. `None` when there is none (`chat.action_bar`).
    pub action_bar: Option<ChatActionBar>,
}

/// TDLib's `ChatActionBar`: the actions a conversation offers about the
/// chat itself until the user takes one or dismisses the bar
/// (`removeChatActionBar`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatActionBar {
    /// The chat may be spam: report it, and in a group leave it.
    ReportSpam { can_unarchive: bool },
    /// A group the user was added to: add more members.
    InviteMembers,
    /// A private chat with someone who is not a contact: report and block
    /// them, or add them as a contact.
    ReportAddBlock { can_unarchive: bool },
    /// A private chat with someone who is not a contact: add them.
    AddContact,
    /// The other side added this account as a contact without seeing its
    /// number: share it with them.
    SharePhoneNumber,
    /// This account asked to join a group or channel the chat's peer
    /// administers.
    JoinRequest {
        title: String,
        is_channel: bool,
        request_date: i64,
    },
}

impl ChatActionBar {
    /// The bar of a `chat.action_bar` or `updateChatActionBar.action_bar`;
    /// `None` for null and for a kind this client does not know.
    pub fn parse(v: &Value) -> Option<ChatActionBar> {
        let can_unarchive = v["can_unarchive"].as_bool().unwrap_or(false);
        Some(match v["@type"].as_str()? {
            "chatActionBarReportSpam" => ChatActionBar::ReportSpam { can_unarchive },
            "chatActionBarInviteMembers" => ChatActionBar::InviteMembers,
            "chatActionBarReportAddBlock" => ChatActionBar::ReportAddBlock { can_unarchive },
            "chatActionBarAddContact" => ChatActionBar::AddContact,
            "chatActionBarSharePhoneNumber" => ChatActionBar::SharePhoneNumber,
            "chatActionBarJoinRequest" => ChatActionBar::JoinRequest {
                title: spoken(&v["title"]),
                is_channel: v["is_channel"].as_bool().unwrap_or(false),
                request_date: v["request_date"].as_i64().unwrap_or(0),
            },
            _ => return None,
        })
    }
}

/// TDLib's `BlockList`. Blocking someone's *stories* is a different list from
/// blocking them outright, and only the main list stops messages and calls —
/// so the two are kept apart rather than collapsed into a boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockList {
    Main,
    Stories,
}

impl BlockList {
    pub fn parse(v: &Value) -> Option<BlockList> {
        match v["@type"].as_str()? {
            "blockListMain" => Some(BlockList::Main),
            "blockListStories" => Some(BlockList::Stories),
            _ => None,
        }
    }
}

/// A remote string on its way to being spoken.
///
/// Names, titles and previews are filtered here, at the boundary where they
/// enter the store, so every consumer downstream reads text that cannot
/// reorder or truncate the narration around it
/// ([`crate::text::sanitize_spoken`] explains what and why). Message bodies
/// are the deliberate exception: `FormattedText.text` keeps its exact UTF-16
/// code units because its entities index into them.
fn spoken(value: &Value) -> String {
    crate::text::sanitize_spoken(value.as_str().unwrap_or(""))
}

impl Chat {
    pub fn parse(v: &Value) -> Chat {
        Chat {
            id: v["id"].as_i64().unwrap_or(0),
            kind: ChatKind::parse(&v["type"]),
            supergroup_id: v["type"]["supergroup_id"].as_i64().unwrap_or(0),
            basic_group_id: v["type"]["basic_group_id"].as_i64().unwrap_or(0),
            title: spoken(&v["title"]),
            photo: parse_chat_photo(&v["photo"]),
            permissions: ChatPermissions::parse(&v["permissions"]),
            positions: parse_positions(&v["positions"]),
            last_message: object_field(v, "last_message").map(Message::parse),
            draft: object_field(v, "draft_message").map(Draft::parse),
            unread_count: v["unread_count"].as_i64().unwrap_or(0),
            unread_mention_count: v["unread_mention_count"].as_i64().unwrap_or(0),
            unread_reaction_count: v["unread_reaction_count"].as_i64().unwrap_or(0),
            last_read_inbox_message_id: v["last_read_inbox_message_id"].as_i64().unwrap_or(0),
            last_read_outbox_message_id: v["last_read_outbox_message_id"].as_i64().unwrap_or(0),
            is_marked_as_unread: v["is_marked_as_unread"].as_bool().unwrap_or(false),
            is_muted: MuteSetting::parse(&v["notification_settings"]).resolve(false),
            mute_setting: MuteSetting::parse(&v["notification_settings"]),
            // Not a field of `chat`: only `updateChatOnlineMemberCount`
            // brings it. The store takes a parsed chat from `updateNewChat`
            // alone, which TDLib sends once per chat and before any count,
            // so nothing it has learned is replaced by this 0. A path that
            // re-parsed a chat already in the store would have to keep it.
            online_member_count: 0,
            message_auto_delete_time: v["message_auto_delete_time"].as_i64().unwrap_or(0),
            can_be_deleted_only_for_self: v["can_be_deleted_only_for_self"]
                .as_bool()
                .unwrap_or(false),
            can_be_deleted_for_all_users: v["can_be_deleted_for_all_users"]
                .as_bool()
                .unwrap_or(false),
            video_chat: VideoChat::parse(&v["video_chat"]),
            block_list: BlockList::parse(&v["block_list"]),
            can_be_reported: v["can_be_reported"].as_bool().unwrap_or(false),
            view_as_topics: v["view_as_topics"].as_bool().unwrap_or(false),
            action_bar: ChatActionBar::parse(&v["action_bar"]),
        }
    }

    pub fn position_in(&self, list: ChatListKey) -> Option<&ChatPosition> {
        self.positions.iter().find(|p| p.list == list)
    }

    pub fn can_be_deleted(&self) -> bool {
        self.can_be_deleted_only_for_self || self.can_be_deleted_for_all_users
    }

    /// Whether the peer is blocked outright, which means `blockListMain`: a
    /// stories-only block leaves messaging alone, so it must not take the
    /// message box away.
    pub fn is_blocked(&self) -> bool {
        self.block_list == Some(BlockList::Main)
    }

    /// Whether this is the chat with oneself. A secret chat cannot be one, but
    /// the peer test is the same for both kinds, so the match covers both.
    pub fn is_saved_messages(&self, my_id: UserId) -> bool {
        self.kind
            .peer_user_id()
            .is_some_and(|user_id| user_id != 0 && user_id == my_id)
    }

    /// Whether this is the private chat with Telegram's service-notifications
    /// account.
    pub fn is_service_notifications(&self) -> bool {
        matches!(self.kind, ChatKind::Private { user_id } if user_id == SERVICE_NOTIFICATIONS_USER_ID)
    }

    /// Whether `addChatToList` may move this chat to the archive: TDLib
    /// refuses Saved Messages and the service-notifications chat ("Chat
    /// can't be archived").
    pub fn can_be_archived(&self, my_id: UserId) -> bool {
        !self.is_saved_messages(my_id) && !self.is_service_notifications()
    }
}

/// Telegram's service-notifications account (login codes, security notices),
/// whose chat TDLib refuses to archive or to give an auto-delete timer.
pub const SERVICE_NOTIFICATIONS_USER_ID: UserId = 777_000;

/// Extracts progressive sources from a nullable `chatPhotoInfo`. Kept shared
/// with the reducer because `updateChatPhoto` carries the same shape as
/// `chat.photo`.
pub(crate) fn parse_chat_photo(v: &Value) -> Option<ChatPhoto> {
    let big = FileRef::parse(v.get("big").filter(|file| file.is_object())?);
    if big.id == 0 {
        return None;
    }
    let small = v
        .get("small")
        .filter(|file| file.is_object())
        .map(FileRef::parse)
        .unwrap_or_default();
    let minithumbnail = parse_bytes(&v["minithumbnail"]["data"]);
    Some(ChatPhoto {
        small,
        big,
        minithumbnail,
    })
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserKind {
    Regular,
    Bot,
    Deleted,
}

/// Presence information shown on a person's profile. TDLib intentionally
/// uses coarse privacy-preserving buckets when an exact last-seen time isn't
/// visible, so those remain distinct instead of being guessed into dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserPresence {
    Online,
    Offline(i64),
    Recently,
    LastWeek,
    LastMonth,
    Unknown,
}

impl UserPresence {
    pub fn parse(v: &Value) -> UserPresence {
        match v["@type"].as_str().unwrap_or("") {
            "userStatusOnline" => UserPresence::Online,
            "userStatusOffline" => UserPresence::Offline(v["was_online"].as_i64().unwrap_or(0)),
            "userStatusRecently" => UserPresence::Recently,
            "userStatusLastWeek" => UserPresence::LastWeek,
            "userStatusLastMonth" => UserPresence::LastMonth,
            _ => UserPresence::Unknown,
        }
    }
}

/// The server-owned facts presented by the clickable conversation title.
/// GTK decides how to lay these out; this object keeps TDLib JSON out of the
/// presentation layer and preserves Telegram's privacy-driven empty fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatProfile {
    pub title: String,
    pub kind: ChatKind,
    pub user_kind: Option<UserKind>,
    pub is_saved_messages: bool,
    pub username: String,
    pub phone_number: String,
    pub about: String,
    pub presence: Option<UserPresence>,
    pub is_premium: bool,
    pub member_count: Option<i64>,
    pub invite_link: String,
    /// Self-destruct timer in seconds, 0 for off.
    pub message_auto_delete_time: i64,
    /// Whether this account may change that timer here
    /// (`permissions::can_change_auto_delete`). Resolved when the profile is
    /// built, because it needs the member status the profile does not carry.
    pub can_set_auto_delete: bool,
    /// Whether this account may open the group or channel editor
    /// (`chat_admin::edit_sections` finding anything at all to offer).
    /// Resolved here for the same reason `can_set_auto_delete` is: the entry
    /// point must not exist where it would only lead to a page of nothing.
    pub can_edit: bool,
    /// Whether TDLib will list this chat's members
    /// (`supergroupFullInfo.can_get_members`). A basic group carries its
    /// members inside its full info and so never consults this; a channel
    /// that hides them refuses `getSupergroupMembers` outright, and
    /// `profile::profile_tabs` uses this so the Members tab is absent rather
    /// than empty.
    pub can_get_members: bool,
    /// Present only for a secret chat, carrying the state and the key hash
    /// the two devices compare.
    pub secret_chat: Option<SecretChat>,
    /// Whether this chat's peer can be blocked from here
    /// (`block::can_block`). Resolved when the profile is built, for the same
    /// reason `can_edit` is: it needs the account's own id, which the profile
    /// does not carry.
    pub can_block: bool,
    /// Whether that peer is already on the main block list, which turns the
    /// profile's block control into its unblock.
    pub is_blocked: bool,
    /// Whether this chat may be reported (`report::can_report_chat`, which is
    /// TDLib's own `chat.can_be_reported` minus Saved Messages). Resolved
    /// here for the same reason `can_edit` is: the entry point must not exist
    /// where the request would be refused.
    pub can_report: bool,
    /// Whether this account may read the chat's event log. TDLib refuses
    /// `getChatEventLog` to anyone but an administrator, so the entry point
    /// is absent rather than present and refused.
    pub can_read_event_log: bool,
    /// The supergroup behind this chat, 0 for anything else. The event log
    /// and the spam reports address the supergroup, not the chat.
    pub supergroup_id: i64,
    /// The chat's own identifier: the number TDLib, bots and other clients
    /// address it by. A sighted user reads it off the screen; here it is a
    /// row that can be copied.
    pub id: ChatId,
    /// Why Telegram restricts what this person or this channel shows,
    /// cleaned for speech (`restrictionInfo.restriction_reason` of the user
    /// or the supergroup). Empty when nothing is restricted.
    pub restriction_reason: String,
    /// The same object's `has_sensitive_content`: content Telegram marks as
    /// sensitive, with or without a reason.
    pub has_sensitive_content: bool,
    /// For a bot, whether it reads every message of the groups it is in
    /// ([`User::reads_all_group_messages`]). False for anything else.
    pub reads_all_group_messages: bool,
    /// What can be activated in a person's bio, in reading order
    /// (`links::profile_links` over `userFullInfo.bio`, which is formatted
    /// text). A group's description is plain text and has none.
    pub about_links: Vec<crate::links::MessageLink>,
    /// The channel's discussion group, or the channel a group discusses
    /// (`supergroupFullInfo.linked_chat_id`); 0 when there is none.
    pub linked_chat_id: ChatId,
    /// How many people are waiting to be let in
    /// (`chat.pending_join_requests`), read only for someone who may answer
    /// them (`join_requests::can_manage`); 0 otherwise.
    pub pending_join_requests: i64,
    /// Whether this account may answer them.
    pub can_manage_join_requests: bool,
}

impl ChatProfile {
    /// Whether the profile offers the join requests: only to someone who may
    /// answer them, and only while somebody is waiting.
    pub fn offers_join_requests(&self) -> bool {
        self.can_manage_join_requests && self.pending_join_requests > 0
    }

    /// A profile that knows only the chat's identity: every server fact
    /// absent and every entry point closed. The starting point for a profile
    /// a full read could not complete, so a surface built from it offers
    /// nothing it was not told it may.
    pub fn bare(id: ChatId, kind: ChatKind, title: String) -> ChatProfile {
        ChatProfile {
            title,
            kind,
            user_kind: None,
            is_saved_messages: false,
            username: String::new(),
            phone_number: String::new(),
            about: String::new(),
            presence: None,
            is_premium: false,
            member_count: None,
            invite_link: String::new(),
            message_auto_delete_time: 0,
            can_set_auto_delete: false,
            can_edit: false,
            can_get_members: false,
            secret_chat: None,
            can_block: false,
            is_blocked: false,
            can_report: false,
            can_read_event_log: false,
            supergroup_id: 0,
            id,
            restriction_reason: String::new(),
            has_sensitive_content: false,
            reads_all_group_messages: false,
            about_links: Vec::new(),
            linked_chat_id: 0,
            pending_join_requests: 0,
            can_manage_join_requests: false,
        }
    }
}

/// One member of a group or channel, as the profile's Members tab shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMemberEntry {
    /// Zero when the member is a chat rather than a user — a channel posting
    /// as itself in its discussion group. Such a member has no private chat
    /// to open, which is why the id is worth keeping distinguishable.
    pub user_id: UserId,
    /// The sender TDLib addresses this member by. Kept beside `user_id`
    /// because `setChatMemberStatus` takes the sender, and a member that is
    /// a chat has no user id to rebuild it from.
    pub member_id: MessageSender,
    /// Who invited, promoted or banned them; 0 when TDLib does not know.
    /// The only thing that lets a basic group's administrator remove another
    /// member (`moderation::can_remove`).
    pub inviter_user_id: UserId,
    /// The member's tag, which is an administrator's custom title where they
    /// are one. Empty when unset.
    pub tag: String,
    pub name: String,
    /// `@username` without the sigil, empty when there is none.
    pub username: String,
    pub status: ChatMemberStatus,
    pub is_bot: bool,
    /// A bot that reads every message here, not only what is addressed to
    /// it ([`User::reads_all_group_messages`]): a privacy fact the row says.
    pub reads_all_group_messages: bool,
}

/// One page of `getSupergroupMembers`, or the whole membership of a basic
/// group, which TDLib hands over in one piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMemberPage {
    pub total_count: i64,
    pub members: Vec<ChatMemberEntry>,
    /// True while `getSupergroupMembers` may still have more to give.
    pub has_more: bool,
}

#[derive(Debug, Clone)]
pub struct User {
    pub id: UserId,
    pub first_name: String,
    pub last_name: String,
    pub phone_number: String,
    pub usernames: Vec<String>,
    pub kind: UserKind,
    pub is_online: bool,
    pub presence: UserPresence,
    pub is_premium: bool,
    /// In this account's contacts (`user.is_contact`).
    pub is_contact: bool,
    /// In this account's contacts, and this account in theirs
    /// (`user.is_mutual_contact`).
    pub is_mutual_contact: bool,
    /// A bot that reads every message of the groups it is in, not only the
    /// commands and replies addressed to it
    /// (`userTypeBot.can_read_all_group_messages`). False for a person.
    pub reads_all_group_messages: bool,
}

/// A sender performing a transient action in a conversation header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageSender {
    User(UserId),
    Chat(ChatId),
}

impl MessageSender {
    pub fn parse(v: &Value) -> Option<Self> {
        match v["@type"].as_str().unwrap_or("") {
            "messageSenderUser" => v["user_id"].as_i64().map(Self::User),
            "messageSenderChat" => v["chat_id"].as_i64().map(Self::Chat),
            _ => None,
        }
    }

    /// The `MessageSender` shape TDLib expects back in a request.
    pub fn to_json(self) -> Value {
        match self {
            Self::User(user_id) => {
                serde_json::json!({"@type": "messageSenderUser", "user_id": user_id})
            }
            Self::Chat(chat_id) => {
                serde_json::json!({"@type": "messageSenderChat", "chat_id": chat_id})
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatActionKind {
    Typing,
    RecordingVideo,
    UploadingVideo,
    RecordingVoiceNote,
    UploadingVoiceNote,
    UploadingPhoto,
    UploadingDocument,
    ChoosingSticker,
    ChoosingLocation,
    ChoosingContact,
    PlayingGame,
    RecordingVideoNote,
    UploadingVideoNote,
    WatchingAnimations(String),
}

impl ChatActionKind {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(match v["@type"].as_str().unwrap_or("") {
            "chatActionTyping" => Self::Typing,
            "chatActionRecordingVideo" => Self::RecordingVideo,
            "chatActionUploadingVideo" => Self::UploadingVideo,
            "chatActionRecordingVoiceNote" => Self::RecordingVoiceNote,
            "chatActionUploadingVoiceNote" => Self::UploadingVoiceNote,
            "chatActionUploadingPhoto" => Self::UploadingPhoto,
            "chatActionUploadingDocument" => Self::UploadingDocument,
            "chatActionChoosingSticker" => Self::ChoosingSticker,
            "chatActionChoosingLocation" => Self::ChoosingLocation,
            "chatActionChoosingContact" => Self::ChoosingContact,
            "chatActionStartPlayingGame" => Self::PlayingGame,
            "chatActionRecordingVideoNote" => Self::RecordingVideoNote,
            "chatActionUploadingVideoNote" => Self::UploadingVideoNote,
            "chatActionWatchingAnimations" => {
                Self::WatchingAnimations(v["emoji"].as_str().unwrap_or("").to_owned())
            }
            // `chatActionCancel` removes the sender from the store.
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAction {
    pub sender: MessageSender,
    pub kind: ChatActionKind,
}

// ---------------------------------------------------------------------------
// One-to-one calls
// ---------------------------------------------------------------------------

/// Protocol capabilities advertised to TDLib by the native call engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallProtocol {
    pub udp_p2p: bool,
    pub udp_reflector: bool,
    pub min_layer: i32,
    pub max_layer: i32,
    pub library_versions: Vec<String>,
}

impl CallProtocol {
    pub fn parse(v: &Value) -> Self {
        Self {
            udp_p2p: v["udp_p2p"].as_bool().unwrap_or(false),
            udp_reflector: v["udp_reflector"].as_bool().unwrap_or(false),
            min_layer: parse_int32_or(&v["min_layer"], 65),
            max_layer: parse_int32_or(&v["max_layer"], 92),
            library_versions: parse_string_list(&v["library_versions"]),
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "@type": "callProtocol",
            "udp_p2p": self.udp_p2p,
            "udp_reflector": self.udp_reflector,
            "min_layer": self.min_layer,
            "max_layer": self.max_layer,
            "library_versions": self.library_versions,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum CallServerType {
    TelegramReflector {
        peer_tag: Vec<u8>,
        is_tcp: bool,
    },
    Webrtc {
        username: String,
        password: String,
        supports_turn: bool,
        supports_stun: bool,
    },
    Unsupported,
}

/// Hand-written so the reflector's peer tag and a TURN password cannot reach
/// a log line through a derived `Debug` of a `Call`, its update or the
/// store — the rule `ProxyKind` and `ApiCredentials` follow.
impl std::fmt::Debug for CallServerType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallServerType::TelegramReflector { is_tcp, .. } => f
                .debug_struct("TelegramReflector")
                .field("peer_tag", &"<redacted>")
                .field("is_tcp", is_tcp)
                .finish(),
            CallServerType::Webrtc {
                username,
                supports_turn,
                supports_stun,
                ..
            } => f
                .debug_struct("Webrtc")
                .field("username", username)
                .field("password", &"<redacted>")
                .field("supports_turn", supports_turn)
                .field("supports_stun", supports_stun)
                .finish(),
            CallServerType::Unsupported => f.write_str("Unsupported"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallServer {
    pub id: i64,
    pub ip_address: String,
    pub ipv6_address: String,
    pub port: i32,
    pub kind: CallServerType,
}

impl CallServer {
    fn parse(v: &Value) -> Self {
        let kind = match v["type"]["@type"].as_str().unwrap_or("") {
            "callServerTypeTelegramReflector" => CallServerType::TelegramReflector {
                peer_tag: parse_bytes(&v["type"]["peer_tag"]),
                is_tcp: v["type"]["is_tcp"].as_bool().unwrap_or(false),
            },
            "callServerTypeWebrtc" => CallServerType::Webrtc {
                username: v["type"]["username"].as_str().unwrap_or("").to_owned(),
                password: v["type"]["password"].as_str().unwrap_or("").to_owned(),
                supports_turn: v["type"]["supports_turn"].as_bool().unwrap_or(false),
                supports_stun: v["type"]["supports_stun"].as_bool().unwrap_or(false),
            },
            _ => CallServerType::Unsupported,
        };
        Self {
            id: parse_int64(&v["id"]),
            ip_address: v["ip_address"].as_str().unwrap_or("").to_owned(),
            ipv6_address: v["ipv6_address"].as_str().unwrap_or("").to_owned(),
            port: parse_int32(&v["port"]),
            kind,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallDiscardReason {
    Empty,
    Missed,
    Declined,
    Disconnected,
    HungUp,
    Upgraded,
    Unknown,
}

impl CallDiscardReason {
    fn parse(v: &Value) -> Self {
        match v["@type"].as_str().unwrap_or("") {
            "callDiscardReasonEmpty" => Self::Empty,
            "callDiscardReasonMissed" => Self::Missed,
            "callDiscardReasonDeclined" => Self::Declined,
            "callDiscardReasonDisconnected" => Self::Disconnected,
            "callDiscardReasonHungUp" => Self::HungUp,
            "callDiscardReasonUpgradeToGroupCall" => Self::Upgraded,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum CallState {
    Pending {
        is_created: bool,
        is_received: bool,
    },
    ExchangingKeys,
    Ready {
        protocol: CallProtocol,
        servers: Vec<CallServer>,
        config: String,
        encryption_key: Vec<u8>,
        emojis: Vec<String>,
        allow_p2p: bool,
        custom_parameters: String,
    },
    HangingUp,
    Discarded {
        reason: CallDiscardReason,
    },
    Error {
        code: i64,
        message: String,
    },
    Unsupported(String),
}

/// Hand-written so the call's encryption key — and, through the servers,
/// its relay credentials — cannot be printed by a `{:?}` of a `Call`. The
/// emoji are what the user compares aloud, derived from the key; they are
/// left out too, since a log is not where that comparison happens.
impl std::fmt::Debug for CallState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallState::Pending {
                is_created,
                is_received,
            } => f
                .debug_struct("Pending")
                .field("is_created", is_created)
                .field("is_received", is_received)
                .finish(),
            CallState::ExchangingKeys => f.write_str("ExchangingKeys"),
            CallState::Ready {
                protocol,
                servers,
                allow_p2p,
                ..
            } => f
                .debug_struct("Ready")
                .field("protocol", protocol)
                .field("servers", servers)
                .field("encryption_key", &"<redacted>")
                .field("emojis", &"<redacted>")
                .field("allow_p2p", allow_p2p)
                .finish_non_exhaustive(),
            CallState::HangingUp => f.write_str("HangingUp"),
            CallState::Discarded { reason } => {
                f.debug_struct("Discarded").field("reason", reason).finish()
            }
            CallState::Error { code, message } => f
                .debug_struct("Error")
                .field("code", code)
                .field("message", message)
                .finish(),
            CallState::Unsupported(kind) => f.debug_tuple("Unsupported").field(kind).finish(),
        }
    }
}

impl CallState {
    fn parse(v: &Value) -> Self {
        match v["@type"].as_str().unwrap_or("") {
            "callStatePending" => Self::Pending {
                is_created: v["is_created"].as_bool().unwrap_or(false),
                is_received: v["is_received"].as_bool().unwrap_or(false),
            },
            "callStateExchangingKeys" => Self::ExchangingKeys,
            "callStateReady" => Self::Ready {
                protocol: CallProtocol::parse(&v["protocol"]),
                servers: v["servers"]
                    .as_array()
                    .map(|items| items.iter().map(CallServer::parse).collect())
                    .unwrap_or_default(),
                config: v["config"].as_str().unwrap_or("").to_owned(),
                encryption_key: parse_bytes(&v["encryption_key"]),
                emojis: parse_string_list(&v["emojis"]),
                allow_p2p: v["allow_p2p"].as_bool().unwrap_or(false),
                custom_parameters: v["custom_parameters"].as_str().unwrap_or("").to_owned(),
            },
            "callStateHangingUp" => Self::HangingUp,
            "callStateDiscarded" => Self::Discarded {
                reason: CallDiscardReason::parse(&v["reason"]),
            },
            "callStateError" => Self::Error {
                code: v["error"]["code"].as_i64().unwrap_or(0),
                message: v["error"]["message"].as_str().unwrap_or("").to_owned(),
            },
            other => Self::Unsupported(other.to_owned()),
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Discarded { .. } | Self::Error { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: CallId,
    pub unique_id: i64,
    pub user_id: UserId,
    pub is_outgoing: bool,
    pub is_video: bool,
    pub state: CallState,
}

impl Call {
    pub fn parse(v: &Value) -> Self {
        Self {
            id: parse_int32(&v["id"]),
            unique_id: parse_int64(&v["unique_id"]),
            user_id: v["user_id"].as_i64().unwrap_or(0),
            is_outgoing: v["is_outgoing"].as_bool().unwrap_or(false),
            is_video: v["is_video"].as_bool().unwrap_or(false),
            state: CallState::parse(&v["state"]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSignal {
    pub sequence: u64,
    pub data: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Group calls (video chats)
// ---------------------------------------------------------------------------

pub type GroupCallId = i32;

/// A chat's video chat slot (`chat.video_chat`). TDLib leaves the slot in
/// place with `group_call_id == 0` once a call has ended, so
/// [`VideoChat::parse`] reports `None` for that rather than making every
/// consumer re-check the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoChat {
    pub group_call_id: GroupCallId,
    pub has_participants: bool,
    pub default_participant_id: Option<MessageSender>,
}

impl VideoChat {
    pub fn parse(v: &Value) -> Option<Self> {
        let group_call_id: GroupCallId = parse_int32(&v["group_call_id"]);
        if group_call_id == 0 {
            return None;
        }
        Some(Self {
            group_call_id,
            has_participants: v["has_participants"].as_bool().unwrap_or(false),
            default_participant_id: MessageSender::parse(&v["default_participant_id"]),
        })
    }
}

/// A participant TDLib names as recently speaking, for the call subtitle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentSpeaker {
    pub participant_id: MessageSender,
    pub is_speaking: bool,
}

/// A group call, as TDLib models it. Only the fields an audio-first client
/// acts on are kept; the recording, RTMP-stream and live-story members of
/// `groupCall` are deliberately absent (see invariant 27 in
/// `docs/developer/design-decisions.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupCall {
    pub id: GroupCallId,
    pub title: String,
    pub invite_link: String,
    /// Unix time an administrator scheduled the call for; 0 when it is not
    /// scheduled.
    pub scheduled_start_date: i64,
    pub enabled_start_notification: bool,
    pub is_active: bool,
    pub is_video_chat: bool,
    pub is_rtmp_stream: bool,
    pub is_joined: bool,
    /// TDLib lost the join and wants the client to join again. Joining is the
    /// client's job: nothing rejoins on its own.
    pub need_rejoin: bool,
    pub can_be_managed: bool,
    /// Whether the server allows this call to carry video at all. Screen
    /// sharing is video, so it is gated on this too: the same field decides
    /// both.
    pub can_enable_video: bool,
    pub participant_count: i64,
    pub has_hidden_listeners: bool,
    pub loaded_all_participants: bool,
    pub recent_speakers: Vec<RecentSpeaker>,
    pub mute_new_participants: bool,
    pub can_toggle_mute_new_participants: bool,
    /// Seconds the call has been running, 0 while it is still live.
    pub duration: i64,
}

impl GroupCall {
    pub fn parse(v: &Value) -> Self {
        Self {
            id: parse_int32(&v["id"]),
            title: spoken(&v["title"]),
            invite_link: v["invite_link"].as_str().unwrap_or("").to_owned(),
            scheduled_start_date: v["scheduled_start_date"].as_i64().unwrap_or(0),
            enabled_start_notification: v["enabled_start_notification"].as_bool().unwrap_or(false),
            is_active: v["is_active"].as_bool().unwrap_or(false),
            is_video_chat: v["is_video_chat"].as_bool().unwrap_or(false),
            is_rtmp_stream: v["is_rtmp_stream"].as_bool().unwrap_or(false),
            is_joined: v["is_joined"].as_bool().unwrap_or(false),
            need_rejoin: v["need_rejoin"].as_bool().unwrap_or(false),
            can_be_managed: v["can_be_managed"].as_bool().unwrap_or(false),
            can_enable_video: v["can_enable_video"].as_bool().unwrap_or(false),
            participant_count: v["participant_count"].as_i64().unwrap_or(0),
            has_hidden_listeners: v["has_hidden_listeners"].as_bool().unwrap_or(false),
            loaded_all_participants: v["loaded_all_participants"].as_bool().unwrap_or(false),
            recent_speakers: v["recent_speakers"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            Some(RecentSpeaker {
                                participant_id: MessageSender::parse(&item["participant_id"])?,
                                is_speaking: item["is_speaking"].as_bool().unwrap_or(false),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            mute_new_participants: v["mute_new_participants"].as_bool().unwrap_or(false),
            can_toggle_mute_new_participants: v["can_toggle_mute_new_participants"]
                .as_bool()
                .unwrap_or(false),
            duration: v["duration"].as_i64().unwrap_or(0),
        }
    }

    /// Whether the call is scheduled and has not started yet.
    pub fn is_scheduled(&self) -> bool {
        self.scheduled_start_date > 0
    }
}

/// One participant of a group call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupCallParticipant {
    pub participant_id: MessageSender,
    /// The tgcalls synchronization source that carries this participant's
    /// audio. Zero for a listener who has never unmuted.
    pub audio_source_id: i32,
    pub bio: String,
    pub is_current_user: bool,
    pub is_speaking: bool,
    pub is_hand_raised: bool,
    pub can_be_muted_for_all_users: bool,
    pub can_be_unmuted_for_all_users: bool,
    pub is_muted_for_all_users: bool,
    pub is_muted_for_current_user: bool,
    /// Whether this participant may take their own mute off. False plus
    /// `is_muted_for_all_users` is "muted by an administrator".
    pub can_unmute_self: bool,
    /// Hundredths of a percent, 1-20000; 10000 is unchanged.
    pub volume_level: i32,
    /// TDLib's sort key. Bigger sorts higher; empty means the participant has
    /// left and must be dropped from the list.
    pub order: String,
}

impl GroupCallParticipant {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            participant_id: MessageSender::parse(&v["participant_id"])?,
            audio_source_id: parse_int32(&v["audio_source_id"]),
            bio: spoken(&v["bio"]),
            is_current_user: v["is_current_user"].as_bool().unwrap_or(false),
            is_speaking: v["is_speaking"].as_bool().unwrap_or(false),
            is_hand_raised: v["is_hand_raised"].as_bool().unwrap_or(false),
            can_be_muted_for_all_users: v["can_be_muted_for_all_users"].as_bool().unwrap_or(false),
            can_be_unmuted_for_all_users: v["can_be_unmuted_for_all_users"]
                .as_bool()
                .unwrap_or(false),
            is_muted_for_all_users: v["is_muted_for_all_users"].as_bool().unwrap_or(false),
            is_muted_for_current_user: v["is_muted_for_current_user"].as_bool().unwrap_or(false),
            can_unmute_self: v["can_unmute_self"].as_bool().unwrap_or(false),
            volume_level: parse_int32_or(&v["volume_level"], 10_000),
            order: v["order"].as_str().unwrap_or("").to_owned(),
        })
    }

    /// Whether TDLib still lists this participant. An empty `order` is
    /// TDLib's way of saying the participant left.
    pub fn is_listed(&self) -> bool {
        !self.order.is_empty()
    }
}

impl User {
    pub fn parse(v: &Value) -> User {
        User {
            id: v["id"].as_i64().unwrap_or(0),
            first_name: spoken(&v["first_name"]),
            last_name: spoken(&v["last_name"]),
            phone_number: v["phone_number"].as_str().unwrap_or("").to_owned(),
            usernames: parse_string_list(&v["usernames"]["active_usernames"]),
            kind: match v["type"]["@type"].as_str().unwrap_or("") {
                "userTypeBot" => UserKind::Bot,
                "userTypeDeleted" => UserKind::Deleted,
                _ => UserKind::Regular,
            },
            is_online: v["status"]["@type"] == "userStatusOnline",
            presence: UserPresence::parse(&v["status"]),
            is_premium: v["is_premium"].as_bool().unwrap_or(false),
            is_contact: v["is_contact"].as_bool().unwrap_or(false),
            is_mutual_contact: v["is_mutual_contact"].as_bool().unwrap_or(false),
            reads_all_group_messages: v["type"]["@type"] == "userTypeBot"
                && v["type"]["can_read_all_group_messages"]
                    .as_bool()
                    .unwrap_or(false),
        }
    }

    pub fn full_name(&self) -> String {
        if self.last_name.is_empty() {
            self.first_name.clone()
        } else {
            format!("{} {}", self.first_name, self.last_name)
        }
    }

    /// The first of this user's usernames without its `@`, or empty.
    pub fn first_username(&self) -> String {
        self.usernames
            .first()
            .map(|name| name.trim_start_matches('@').to_owned())
            .unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct FormattedText {
    pub text: String,
    /// Raw TDLib entities, preserved for round-trips (edit prefill, split).
    pub entities: Value,
}

impl FormattedText {
    pub fn parse(v: &Value) -> FormattedText {
        FormattedText {
            text: v["text"].as_str().unwrap_or("").to_owned(),
            entities: v.get("entities").cloned().unwrap_or(Value::Array(vec![])),
        }
    }

    pub fn plain(text: impl Into<String>) -> FormattedText {
        FormattedText {
            text: text.into(),
            entities: Value::Array(vec![]),
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "@type": "formattedText",
            "text": self.text,
            "entities": self.entities,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SendingState {
    Sent,
    Pending,
    Failed { error: String, can_retry: bool },
}

/// A reaction identity. Telegram supplies this dynamically per message;
/// clients must not assume a fixed list of supported emoji.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReactionType {
    Emoji(String),
    CustomEmoji(i64),
    Paid,
}

impl ReactionType {
    pub fn parse(v: &Value) -> Option<ReactionType> {
        match v["@type"].as_str()? {
            "reactionTypeEmoji" => Some(ReactionType::Emoji(
                v["emoji"].as_str().unwrap_or("").to_owned(),
            )),
            "reactionTypeCustomEmoji" => Some(ReactionType::CustomEmoji(parse_int64(
                &v["custom_emoji_id"],
            ))),
            "reactionTypePaid" => Some(ReactionType::Paid),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            ReactionType::Emoji(emoji) => {
                serde_json::json!({"@type": "reactionTypeEmoji", "emoji": emoji})
            }
            // An `int64`, in the string form TDLib's JSON interface writes
            // one in — the shape `ForumTopicIcon::to_json` sends it in too.
            ReactionType::CustomEmoji(custom_emoji_id) => serde_json::json!({
                "@type": "reactionTypeCustomEmoji",
                "custom_emoji_id": custom_emoji_id.to_string(),
            }),
            ReactionType::Paid => serde_json::json!({"@type": "reactionTypePaid"}),
        }
    }

    pub fn fallback_label(&self) -> String {
        match self {
            ReactionType::Emoji(emoji) => emoji.clone(),
            ReactionType::CustomEmoji(_) => t!("core-reaction-custom-emoji"),
            ReactionType::Paid => "⭐".to_owned(),
        }
    }

    pub fn custom_emoji_id(&self) -> Option<i64> {
        match self {
            ReactionType::CustomEmoji(id) => Some(*id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReaction {
    pub reaction_type: ReactionType,
    pub total_count: i64,
    pub is_chosen: bool,
}

impl MessageReaction {
    pub(crate) fn parse(v: &Value) -> Option<MessageReaction> {
        Some(MessageReaction {
            reaction_type: ReactionType::parse(&v["type"])?,
            total_count: v["total_count"].as_i64().unwrap_or(0),
            is_chosen: v["is_chosen"].as_bool().unwrap_or(false),
        })
    }
}

/// One item returned by `getMessageAvailableReactions`. `label` is the
/// actual Unicode emoji, or the custom sticker's emoji alternative resolved
/// through `getCustomEmojiStickers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableReaction {
    pub reaction_type: ReactionType,
    pub label: String,
    pub needs_premium: bool,
}

impl AvailableReaction {
    fn parse(v: &Value) -> Option<AvailableReaction> {
        let reaction_type = ReactionType::parse(&v["type"])?;
        Some(AvailableReaction {
            label: reaction_type.fallback_label(),
            reaction_type,
            needs_premium: v["needs_premium"].as_bool().unwrap_or(false),
        })
    }
}

/// Merges TDLib's top/recent/popular groups in display order, removing
/// duplicates. Paid reactions use a separate Stars confirmation flow and
/// aren't returned by this ordinary emoji picker.
pub fn parse_available_reactions(v: &Value) -> Vec<AvailableReaction> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for group in ["top_reactions", "recent_reactions", "popular_reactions"] {
        let Some(items) = v[group].as_array() else {
            continue;
        };
        for item in items {
            let Some(reaction) = AvailableReaction::parse(item) else {
                continue;
            };
            if matches!(reaction.reaction_type, ReactionType::Paid)
                || !seen.insert(reaction.reaction_type.clone())
            {
                continue;
            }
            out.push(reaction);
        }
    }
    out
}

/// A TDLib file as the UI needs it. Files are identified by `id`; the local
/// path is only meaningful once `is_downloading_completed` is set, and even
/// then must be re-verified before use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileRef {
    pub id: FileId,
    /// Known size, or 0 while unknown (then `expected_size` is the estimate).
    pub size: i64,
    pub expected_size: i64,
    pub local_path: String,
    pub is_downloading_completed: bool,
    pub downloaded_size: i64,
    /// TDLib is downloading the file now (`local.is_downloading_active`).
    pub is_downloading_active: bool,
}

/// How far a download that is under way has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Bytes on disk so far.
    pub downloaded: i64,
    /// The file's size, or 0 while TDLib does not know it.
    pub total: i64,
}

impl DownloadProgress {
    /// Whole percent done, rounded down and at most 99: a download under way
    /// is not complete even when every byte has arrived and TDLib has not yet
    /// said so. `None` while the size is unknown.
    pub fn percent(self) -> Option<u8> {
        (self.total > 0).then(|| {
            let done = self.downloaded.clamp(0, self.total);
            u8::try_from((done.saturating_mul(100) / self.total).min(99)).unwrap_or(99)
        })
    }

    /// Done, as a fraction between 0 and 1; `None` while the size is unknown.
    pub fn fraction(self) -> Option<f64> {
        (self.total > 0)
            .then(|| (self.downloaded.max(0) as f64 / self.total as f64).clamp(0.0, 1.0))
    }
}

/// Progressive chat/profile picture sources. The gallery opens with the
/// embedded minithumbnail or small file and swaps in `big` when ready;
/// keeping the three together prevents the UI from blocking on full size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPhoto {
    pub small: FileRef,
    pub big: FileRef,
    pub minithumbnail: Vec<u8>,
}

impl FileRef {
    pub fn parse(v: &Value) -> FileRef {
        FileRef {
            id: parse_int32(&v["id"]),
            size: parse_int64(&v["size"]),
            expected_size: parse_int64(&v["expected_size"]),
            local_path: v["local"]["path"].as_str().unwrap_or("").to_owned(),
            is_downloading_completed: v["local"]["is_downloading_completed"]
                .as_bool()
                .unwrap_or(false),
            downloaded_size: parse_int64(&v["local"]["downloaded_size"]),
            is_downloading_active: v["local"]["is_downloading_active"]
                .as_bool()
                .unwrap_or(false),
        }
    }

    /// The download under way, or `None` when TDLib is not downloading the
    /// file: never started, finished, paused or cancelled.
    pub fn download_progress(&self) -> Option<DownloadProgress> {
        (self.is_downloading_active && !self.is_downloading_completed).then(|| DownloadProgress {
            downloaded: self.downloaded_size.max(0),
            total: self.best_size().max(0),
        })
    }

    /// Best known byte size (TDLib reports `expected_size` until the real one
    /// is known).
    pub fn best_size(&self) -> i64 {
        if self.size > 0 {
            self.size
        } else {
            self.expected_size
        }
    }

    /// A path that can be handed to a player/viewer right now.
    pub fn ready_path(&self) -> Option<&str> {
        (self.is_downloading_completed && !self.local_path.is_empty())
            .then_some(self.local_path.as_str())
    }
}

/// What a media message can be opened as. Drives the viewer/player choice and
/// the wording of the "open" action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
    Animation,
    Audio,
    Voice,
    VideoNote,
    Document,
}

impl MediaKind {
    /// Verb used in menus and announcements ("Open photo", "Play voice
    /// message").
    pub fn open_label(self) -> String {
        match self {
            MediaKind::Photo => t!("core-media-open-photo"),
            MediaKind::Video => t!("core-media-play-video"),
            MediaKind::Animation => t!("core-media-play-gif"),
            MediaKind::Audio => t!("core-media-play-music"),
            MediaKind::Voice => t!("core-media-play-voice"),
            MediaKind::VideoNote => t!("core-media-play-round"),
            MediaKind::Document => t!("core-media-open-document"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollOption {
    pub text: String,
    pub voter_count: i64,
    pub vote_percentage: i64,
    pub is_chosen: bool,
    pub is_being_chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollKind {
    Regular,
    Quiz {
        correct_option_ids: Vec<i32>,
        explanation: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Poll {
    pub id: i64,
    pub question: String,
    pub options: Vec<PollOption>,
    pub total_voter_count: i64,
    pub can_see_results: bool,
    pub is_anonymous: bool,
    pub allows_multiple_answers: bool,
    pub allows_revoting: bool,
    pub is_closed: bool,
    /// Empty means voting is permitted. Otherwise this is ready to expose as
    /// an accessible status rather than leaving a disabled button unexplained.
    pub vote_restriction: String,
    pub kind: PollKind,
    /// `poll.option_order`: the 0-based positions in `options`, in the order
    /// they must be shown to this account; empty when the order is the
    /// options' own. A poll that shuffles its answers sends each voter
    /// their own order. Read it through [`Poll::display_order`].
    pub option_order: Vec<usize>,
}

impl Poll {
    pub fn parse(v: &Value) -> Self {
        let kind = if v["type"]["@type"] == "pollTypeQuiz" {
            PollKind::Quiz {
                correct_option_ids: v["type"]["correct_option_ids"]
                    .as_array()
                    .map(|ids| {
                        ids.iter()
                            .filter_map(Value::as_i64)
                            .filter_map(|id| i32::try_from(id).ok())
                            .collect()
                    })
                    .unwrap_or_default(),
                explanation: spoken(&v["type"]["explanation"]["text"]),
            }
        } else {
            PollKind::Regular
        };
        let vote_restriction = match v["vote_restriction_reason"]["@type"].as_str().unwrap_or("") {
            "pollVoteRestrictionReasonClosed" => t!("core-poll-closed"),
            "pollVoteRestrictionReasonYetUnsent" => t!("core-poll-not-sent"),
            "pollVoteRestrictionReasonScheduled" => t!("core-poll-scheduled"),
            "pollVoteRestrictionReasonCountryRestricted" => t!("core-poll-country"),
            "pollVoteRestrictionReasonMembershipRequired" => t!("core-poll-membership"),
            "pollVoteRestrictionReasonOther" => t!("core-poll-unavailable"),
            _ => String::new(),
        };
        Self {
            id: parse_int64(&v["id"]),
            question: spoken(&v["question"]["text"]),
            options: v["options"]
                .as_array()
                .map(|options| {
                    options
                        .iter()
                        .map(|option| PollOption {
                            text: spoken(&option["text"]["text"]),
                            voter_count: option["voter_count"].as_i64().unwrap_or(0),
                            vote_percentage: option["vote_percentage"].as_i64().unwrap_or(0),
                            is_chosen: option["is_chosen"].as_bool().unwrap_or(false),
                            is_being_chosen: option["is_being_chosen"].as_bool().unwrap_or(false),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            total_voter_count: v["total_voter_count"].as_i64().unwrap_or(0),
            can_see_results: v["can_see_results"].as_bool().unwrap_or(false),
            is_anonymous: v["is_anonymous"].as_bool().unwrap_or(false),
            allows_multiple_answers: v["allows_multiple_answers"].as_bool().unwrap_or(false),
            allows_revoting: v["allows_revoting"].as_bool().unwrap_or(false),
            is_closed: v["is_closed"].as_bool().unwrap_or(false),
            vote_restriction,
            kind,
            option_order: v["option_order"]
                .as_array()
                .map(|order| {
                    order
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|index| usize::try_from(index).ok())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// The positions in `options` in the order they are shown. The order is
    /// for showing only: `setPollAnswer` still takes positions in
    /// `options`, which is what this returns. TDLib's order is used only when
    /// it names every option exactly once; anything else falls back to the
    /// options' own order rather than hide or repeat one.
    pub fn display_order(&self) -> Vec<usize> {
        let count = self.options.len();
        let mut seen = vec![false; count];
        let valid = self.option_order.len() == count
            && self
                .option_order
                .iter()
                .all(|&index| index < count && !std::mem::replace(&mut seen[index], true));
        if valid {
            self.option_order.clone()
        } else {
            (0..count).collect()
        }
    }

    pub fn can_vote(&self) -> bool {
        !self.is_closed && self.vote_restriction.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MessageContent {
    Text(FormattedText),
    Photo {
        caption: String,
        file: FileRef,
    },
    Video {
        caption: String,
        file: FileRef,
        duration: i64,
        file_name: String,
    },
    Animation {
        caption: String,
        file: FileRef,
        duration: i64,
    },
    Audio {
        caption: String,
        file: FileRef,
        duration: i64,
        /// Track title, falling back to the file name.
        title: String,
        performer: String,
    },
    VoiceNote {
        caption: String,
        file: FileRef,
        duration: i64,
        is_listened: bool,
    },
    VideoNote {
        file: FileRef,
        duration: i64,
        is_listened: bool,
    },
    Document {
        caption: String,
        file: FileRef,
        file_name: String,
    },
    Sticker {
        emoji: String,
    },
    Poll(Poll),
    /// A contact card (`messageContact`).
    Contact(SharedContact),
    /// A place: a location, a live location or a venue (`messageLocation`,
    /// `messageLiveLocation`, `messageVenue`).
    Place(Place),
    /// Any content this milestone does not render. `kind` is a human label
    /// derived from the TDLib constructor ("Poll", "Contact"…), `caption` the
    /// attached caption text when present.
    Other {
        kind: String,
        caption: String,
    },
    /// A service event, already rendered as human text ("joined the group").
    Service(String),
    /// TDLib's own "client too old" marker.
    Unsupported,
}

/// A contact card as a message carries it (`contact`). The names are the
/// sender's, as they typed them, which need not be the person's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedContact {
    pub first_name: String,
    pub last_name: String,
    pub phone_number: String,
    /// The Telegram account behind the card; 0 when the number has none, or
    /// none this account may know about.
    pub user_id: UserId,
}

impl SharedContact {
    pub fn parse(v: &Value) -> SharedContact {
        SharedContact {
            first_name: spoken(&v["first_name"]),
            last_name: spoken(&v["last_name"]),
            phone_number: spoken(&v["phone_number"]),
            user_id: v["user_id"].as_i64().unwrap_or(0),
        }
    }

    pub fn full_name(&self) -> String {
        match (self.first_name.is_empty(), self.last_name.is_empty()) {
            (false, false) => format!("{} {}", self.first_name, self.last_name),
            (false, true) => self.first_name.clone(),
            _ => self.last_name.clone(),
        }
    }
}

/// A place a message shares (`location`, with what the kind of message adds
/// to it). Everything in it is as the sender's device set it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
    /// In metres; 0 when the sender's device did not say.
    pub horizontal_accuracy: f64,
    pub kind: PlaceKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceKind {
    Location,
    /// A location its sender's device keeps moving, for `expires_in` more
    /// seconds; 0 once it can no longer change. TDLib does not send an
    /// update as that count falls, so it is the value when the message was
    /// last loaded.
    LiveLocation {
        expires_in: i64,
    },
    /// A named place: its name and address as the sender gave them,
    /// cleaned for speech.
    Venue {
        title: String,
        address: String,
    },
}

impl Place {
    fn parse(location: &Value, kind: PlaceKind) -> Place {
        Place {
            latitude: location["latitude"].as_f64().unwrap_or(0.0),
            longitude: location["longitude"].as_f64().unwrap_or(0.0),
            horizontal_accuracy: location["horizontal_accuracy"]
                .as_f64()
                .filter(|metres| metres.is_finite() && *metres > 0.0)
                .unwrap_or(0.0),
            kind,
        }
    }

    /// Whether the coordinates are a real point on the Earth. Anything else
    /// is a malformed message, never sent to a map.
    pub fn is_valid(&self) -> bool {
        self.latitude.is_finite()
            && self.longitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && (-180.0..=180.0).contains(&self.longitude)
    }

    /// The coordinates as they are said and put in a map address: degrees
    /// to five decimal places (about a metre), with a point, never grouped.
    pub fn coordinates(&self) -> (String, String) {
        (
            format!("{:.5}", self.latitude),
            format!("{:.5}", self.longitude),
        )
    }

    /// The OpenStreetMap page that shows this place, with a marker on it.
    /// An `https` address, so `launch::uri_policy` hands it to the browser
    /// without asking; built only from the two numbers, so nothing the
    /// sender wrote reaches it. `None` for coordinates that are no place.
    pub fn map_url(&self) -> Option<String> {
        if !self.is_valid() {
            return None;
        }
        let (latitude, longitude) = self.coordinates();
        Some(format!(
            "https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=17/{latitude}/{longitude}"
        ))
    }
}

impl MessageContent {
    /// Parses content with no knowledge of the message carrying it.
    ///
    /// Every service event whose wording depends on the chat goes through
    /// [`MessageContent::parse_in`] instead; this stays for the callers that
    /// genuinely have only the content object.
    pub fn parse(v: &Value) -> MessageContent {
        MessageContent::parse_in(v, false)
    }

    /// Parses content in the context of the message carrying it.
    ///
    /// `is_channel_post` is TDLib's own flag, and it is the only thing that
    /// separates a channel from a supergroup in `messageSupergroupChatCreate`.
    pub fn parse_in(v: &Value, is_channel_post: bool) -> MessageContent {
        let type_name = v["@type"].as_str().unwrap_or("");
        // Captions carry no entity offsets into this type, so unlike a
        // message body they are filtered here with every other spoken field.
        let caption = || spoken(&v["caption"]["text"]);
        match type_name {
            "messageText" => MessageContent::Text(FormattedText::parse(&v["text"])),
            "messagePhoto" => MessageContent::Photo {
                caption: caption(),
                file: largest_photo_file(&v["photo"]),
            },
            "messageVideo" => MessageContent::Video {
                caption: caption(),
                file: FileRef::parse(&v["video"]["video"]),
                duration: v["video"]["duration"].as_i64().unwrap_or(0),
                file_name: spoken(&v["video"]["file_name"]),
            },
            "messageAnimation" => MessageContent::Animation {
                caption: caption(),
                file: FileRef::parse(&v["animation"]["animation"]),
                duration: v["animation"]["duration"].as_i64().unwrap_or(0),
            },
            "messageAudio" => {
                let audio = &v["audio"];
                let title = spoken(&audio["title"]);
                let file_name = spoken(&audio["file_name"]);
                MessageContent::Audio {
                    caption: caption(),
                    file: FileRef::parse(&audio["audio"]),
                    duration: audio["duration"].as_i64().unwrap_or(0),
                    title: if title.is_empty() { file_name } else { title },
                    performer: spoken(&audio["performer"]),
                }
            }
            "messageVoiceNote" => MessageContent::VoiceNote {
                caption: caption(),
                file: FileRef::parse(&v["voice_note"]["voice"]),
                duration: v["voice_note"]["duration"].as_i64().unwrap_or(0),
                is_listened: v["is_listened"].as_bool().unwrap_or(false),
            },
            "messageVideoNote" => MessageContent::VideoNote {
                file: FileRef::parse(&v["video_note"]["video"]),
                duration: v["video_note"]["duration"].as_i64().unwrap_or(0),
                // A round video is "viewed", not "listened": the schema field
                // is `is_viewed`, and reading the voice note's name left every
                // one of them "Not played".
                is_listened: v["is_viewed"].as_bool().unwrap_or(false),
            },
            "messageDocument" => MessageContent::Document {
                caption: caption(),
                file: FileRef::parse(&v["document"]["document"]),
                file_name: spoken(&v["document"]["file_name"]),
            },
            // Written by whoever made the sticker: an emoji label, filtered
            // as one.
            "messageSticker" => MessageContent::Sticker {
                emoji: crate::text::sanitize_emoji(v["sticker"]["emoji"].as_str().unwrap_or("")),
            },
            "messagePoll" => MessageContent::Poll(Poll::parse(&v["poll"])),
            "messageContact" => MessageContent::Contact(SharedContact::parse(&v["contact"])),
            "messageLocation" => {
                MessageContent::Place(Place::parse(&v["location"], PlaceKind::Location))
            }
            "messageLiveLocation" => MessageContent::Place(Place::parse(
                &v["location"]["location"],
                PlaceKind::LiveLocation {
                    expires_in: v["expires_in"].as_i64().unwrap_or(0).max(0),
                },
            )),
            "messageVenue" => MessageContent::Place(Place::parse(
                &v["venue"]["location"],
                PlaceKind::Venue {
                    title: spoken(&v["venue"]["title"]),
                    address: spoken(&v["venue"]["address"]),
                },
            )),
            "messageUnsupported" => MessageContent::Unsupported,
            _ if is_service_content(type_name) => {
                MessageContent::Service(service_text(v, is_channel_post))
            }
            other => MessageContent::Other {
                kind: content_kind_label(other),
                caption: caption(),
            },
        }
    }

    /// The attached caption, empty when the content carries none.
    pub fn caption(&self) -> &str {
        match self {
            MessageContent::Photo { caption, .. }
            | MessageContent::Video { caption, .. }
            | MessageContent::Animation { caption, .. }
            | MessageContent::Audio { caption, .. }
            | MessageContent::VoiceNote { caption, .. }
            | MessageContent::Document { caption, .. }
            | MessageContent::Other { caption, .. } => caption,
            _ => "",
        }
    }

    /// The playable/viewable file and how to present it, when there is one.
    pub fn media(&self) -> Option<(MediaKind, &FileRef)> {
        match self {
            MessageContent::Photo { file, .. } => Some((MediaKind::Photo, file)),
            MessageContent::Video { file, .. } => Some((MediaKind::Video, file)),
            MessageContent::Animation { file, .. } => Some((MediaKind::Animation, file)),
            MessageContent::Audio { file, .. } => Some((MediaKind::Audio, file)),
            MessageContent::VoiceNote { file, .. } => Some((MediaKind::Voice, file)),
            MessageContent::VideoNote { file, .. } => Some((MediaKind::VideoNote, file)),
            MessageContent::Document { file, .. } => Some((MediaKind::Document, file)),
            _ => None,
        }
    }

    /// The media's file, to replace with a newer copy of the same file (the
    /// store's, which `updateFile` keeps current).
    pub fn media_file_mut(&mut self) -> Option<&mut FileRef> {
        match self {
            MessageContent::Photo { file, .. }
            | MessageContent::Video { file, .. }
            | MessageContent::Animation { file, .. }
            | MessageContent::Audio { file, .. }
            | MessageContent::VoiceNote { file, .. }
            | MessageContent::VideoNote { file, .. }
            | MessageContent::Document { file, .. } => Some(file),
            _ => None,
        }
    }

    /// Name to propose when saving the media to disk.
    ///
    /// Every candidate goes through [`crate::text::sanitize_file_name`] and
    /// the per-kind default takes over when nothing survives. The three
    /// fields consulted first are chosen by the sender: TDLib runs only
    /// `strip_empty_characters` over them, which touches neither `/` nor
    /// `..` nor NUL, and `MessageContent::Audio` proposes the track *title*,
    /// which has no filename semantics at all.
    pub fn suggested_file_name(&self) -> String {
        let named = match self {
            MessageContent::Video { file_name, .. }
            | MessageContent::Document { file_name, .. } => {
                std::borrow::Cow::Borrowed(file_name.as_str())
            }
            // A title is not a path, so a `/` in it separates nothing: it is
            // folded into the name, the way the sanitizer folds `\` and `:`,
            // rather than letting the path reduction keep only what follows
            // the last one — "AC/DC - Back in Black" losing its band.
            MessageContent::Audio { title, .. } => std::borrow::Cow::Owned(title.replace('/', "_")),
            _ => std::borrow::Cow::Borrowed(""),
        };
        if let Some(name) = crate::text::sanitize_file_name(&named) {
            return name;
        }
        // Fall back to whatever TDLib named the cached file. That one is
        // built by TDLib's own `clean_filename`, but it is sanitized here
        // too so this function has exactly one exit shape.
        if let Some((kind, file)) = self.media() {
            if let Some(name) = crate::text::sanitize_file_name(&file.local_path) {
                return name;
            }
            return match kind {
                MediaKind::Photo => "photo.jpg",
                MediaKind::Video => "video.mp4",
                MediaKind::Animation => "animation.mp4",
                MediaKind::Audio => "audio.mp3",
                MediaKind::Voice => "voice.oga",
                MediaKind::VideoNote => "round.mp4",
                MediaKind::Document => "document",
            }
            .to_owned();
        }
        "file".to_owned()
    }
}

/// TDLib orders `photo.sizes` smallest-first; the last entry is the best
/// quality available and the one a viewer should open.
fn largest_photo_file(photo: &Value) -> FileRef {
    photo["sizes"]
        .as_array()
        .and_then(|sizes| sizes.last())
        .map(|s| FileRef::parse(&s["photo"]))
        .unwrap_or_default()
}

/// Human text for service events. Rendered from the constructor plus the few
/// fields that carry meaning; the sender prefix is added by the narration
/// layer, so these read as "Ramazan joined the group".
fn service_text(v: &Value, is_channel_post: bool) -> String {
    let title = spoken(&v["title"]);
    let title = title.as_str();
    match v["@type"].as_str().unwrap_or("") {
        "messageChatAddMembers" => t!("core-service-added-member"),
        "messageChatDeleteMember" => t!("core-service-removed-member"),
        "messageChatJoinByLink" => t!("core-service-joined-by-link"),
        "messageChatJoinByRequest" => t!("core-service-joined-by-request"),
        "messageChatChangeTitle" => {
            if title.is_empty() {
                t!("core-service-changed-name")
            } else {
                t!("core-service-changed-name-to", title = title)
            }
        }
        "messageChatChangePhoto" => t!("core-service-changed-photo"),
        "messageChatDeletePhoto" => t!("core-service-removed-photo"),
        "messageChatSetTheme" => t!("core-service-changed-theme"),
        "messageChatSetMessageAutoDeleteTime" => t!("core-service-changed-auto-delete"),
        "messageChatUpgradeTo" | "messageChatUpgradeFrom" => t!("core-service-upgraded"),
        // A basic group is always a group, but `messageSupergroupChatCreate`
        // is the constructor for a *channel* as well as a supergroup, and
        // only `is_channel_post` tells them apart. Saying "group" for a
        // channel is what the chat list used to do.
        "messageBasicGroupChatCreate" | "messageSupergroupChatCreate" => {
            match (is_channel_post, title.is_empty()) {
                (true, true) => t!("core-service-created-channel"),
                (true, false) => t!("core-service-created-channel-named", title = title),
                (false, true) => t!("core-service-created-group"),
                (false, false) => t!("core-service-created-group-named", title = title),
            }
        }
        "messagePinMessage" => t!("core-service-pinned"),
        "messageContactRegistered" => t!("core-service-joined-telegram"),
        "messageVideoChatStarted" => t!("core-service-video-chat-started"),
        "messageVideoChatEnded" => t!("core-service-video-chat-ended"),
        "messageVideoChatScheduled" => t!("core-service-video-chat-scheduled"),
        // A topic's name is `name` in both constructors, not `title`; an
        // edit's is empty when only the icon changed.
        "messageForumTopicCreated" | "messageForumTopicEdited" => {
            let name = spoken(&v["name"]);
            let created = v["@type"] == "messageForumTopicCreated";
            match (created, name.is_empty()) {
                (true, true) => t!("core-service-created-topic"),
                (true, false) => t!("core-service-created-topic-named", title = name),
                (false, true) => t!("core-service-edited-topic"),
                (false, false) => t!("core-service-renamed-topic", title = name),
            }
        }
        "messageForumTopicIsClosedToggled" => t!("core-service-topic-status"),
        "messageForumTopicIsHiddenToggled" => t!("core-service-topic-visibility"),
        "messageScreenshotTaken" => t!("core-service-screenshot"),
        "messageExpiredPhoto" => t!("core-service-photo-expired"),
        "messageExpiredVideo" => t!("core-service-video-expired"),
        // TDLib pre-renders this one for the client.
        "messageCustomServiceAction" => spoken(&v["text"]),
        other => other.to_owned(),
    }
}

/// Human labels for non-text content, by content family (a subset; the rest
/// fall back to the constructor name).
fn content_kind_label(type_name: &str) -> String {
    match type_name {
        "messagePhoto" => t!("core-kind-photo"),
        "messageVideo" => t!("core-kind-video"),
        "messageVoiceNote" => t!("core-kind-voice"),
        "messageVideoNote" => t!("core-kind-round"),
        "messageAudio" => t!("core-kind-music"),
        "messageDocument" => t!("core-kind-document"),
        "messageSticker" => t!("core-kind-sticker"),
        "messageAnimation" => t!("core-kind-gif"),
        "messagePoll" => t!("core-kind-poll"),
        "messageContact" => t!("core-kind-contact"),
        "messageLocation" => t!("core-kind-location"),
        "messageVenue" => t!("core-kind-venue"),
        "messageGame" => t!("core-kind-game"),
        "messageInvoice" => t!("core-kind-invoice"),
        "messageDice" => t!("core-kind-dice"),
        "messageAnimatedEmoji" => t!("core-kind-emoji"),
        "messageStory" => t!("core-kind-story"),
        "messageCall" => t!("core-kind-call"),
        "messagePaidMedia" => t!("core-kind-paid-media"),
        "messageGiveaway" => t!("core-kind-giveaway"),
        _ => {
            if type_name.starts_with("messageChat")
                || type_name.starts_with("messagePin")
                || type_name.starts_with("messageBasicGroup")
                || type_name.starts_with("messageSupergroup")
                || type_name.starts_with("messageForum")
                || type_name.starts_with("messageVideoChat")
                || type_name.starts_with("messageContactRegistered")
                || type_name.starts_with("messageGift")
                || type_name.starts_with("messagePremiumGift")
            {
                t!("core-kind-service")
            } else {
                t!("core-kind-attachment")
            }
        }
    }
}

/// True for TDLib service-message constructors (rendered as centered rows,
/// excluded from sender grouping).
pub fn is_service_content(type_name: &str) -> bool {
    matches!(
        type_name,
        "messageChatAddMembers"
            | "messageChatChangeTitle"
            | "messageChatChangePhoto"
            | "messageChatDeletePhoto"
            | "messageChatDeleteMember"
            | "messageChatJoinByLink"
            | "messageChatJoinByRequest"
            | "messageChatSetTheme"
            | "messageChatSetMessageAutoDeleteTime"
            | "messageChatUpgradeTo"
            | "messageChatUpgradeFrom"
            | "messageBasicGroupChatCreate"
            | "messageSupergroupChatCreate"
            | "messagePinMessage"
            | "messageContactRegistered"
            | "messageVideoChatStarted"
            | "messageVideoChatEnded"
            | "messageVideoChatScheduled"
            | "messageForumTopicCreated"
            | "messageForumTopicEdited"
            | "messageForumTopicIsClosedToggled"
            | "messageForumTopicIsHiddenToggled"
            | "messageCustomServiceAction"
            | "messageScreenshotTaken"
            | "messageExpiredPhoto"
            | "messageExpiredVideo"
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageReplyInfo {
    pub reply_count: i64,
    pub last_read_inbox_message_id: MessageId,
    pub last_read_outbox_message_id: MessageId,
    pub last_message_id: MessageId,
}

impl MessageReplyInfo {
    pub fn parse(v: &Value) -> Option<MessageReplyInfo> {
        (v["@type"] == "messageReplyInfo").then(|| MessageReplyInfo {
            reply_count: v["reply_count"].as_i64().unwrap_or(0).max(0),
            last_read_inbox_message_id: v["last_read_inbox_message_id"].as_i64().unwrap_or(0),
            last_read_outbox_message_id: v["last_read_outbox_message_id"].as_i64().unwrap_or(0),
            last_message_id: v["last_message_id"].as_i64().unwrap_or(0),
        })
    }
}

/// The topic that scopes history, drafts, search, and sends inside a chat.
///
/// Two kinds, and they are not interchangeable: `Thread` is a channel post's
/// discussion, which TDLib addresses by the thread's root message id, and
/// `Forum` is a topic of a forum supergroup, addressed by its own small id.
/// Keeping them typed is what stops one request path silently falling back to
/// the whole chat — the mistake the comments feature was built to avoid, and
/// the same one a forum would make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageTopic {
    Thread(MessageThreadId),
    Forum(ForumTopicId),
}

impl MessageTopic {
    pub fn to_json(self) -> Value {
        match self {
            MessageTopic::Thread(message_thread_id) => serde_json::json!({
                "@type": "messageTopicThread",
                "message_thread_id": message_thread_id,
            }),
            MessageTopic::Forum(forum_topic_id) => serde_json::json!({
                "@type": "messageTopicForum",
                "forum_topic_id": forum_topic_id,
            }),
        }
    }

    pub fn parse(v: &Value) -> Option<MessageTopic> {
        match v["@type"].as_str()? {
            "messageTopicThread" => Some(MessageTopic::Thread(
                v["message_thread_id"].as_i64().unwrap_or(0),
            )),
            "messageTopicForum" => Some(MessageTopic::Forum(
                v["forum_topic_id"].as_i64().unwrap_or(0),
            )),
            _ => None,
        }
    }

    /// The root message id of a discussion thread. A forum topic has none —
    /// its id is not a message — which is why this is an `Option` rather than
    /// the bare id it used to be.
    pub fn thread_id(self) -> Option<MessageThreadId> {
        match self {
            MessageTopic::Thread(id) => Some(id),
            MessageTopic::Forum(_) => None,
        }
    }

    pub fn forum_topic_id(self) -> Option<ForumTopicId> {
        match self {
            MessageTopic::Forum(id) => Some(id),
            MessageTopic::Thread(_) => None,
        }
    }

    /// TDLib's `MessageSource` for reporting what the user is looking at.
    /// Getting this wrong does not fail — it marks the wrong history read.
    pub fn message_source(topic: Option<MessageTopic>) -> &'static str {
        match topic {
            Some(MessageTopic::Forum(_)) => "messageSourceForumTopicHistory",
            Some(MessageTopic::Thread(_)) => "messageSourceMessageThreadHistory",
            None => "messageSourceChatHistory",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: MessageId,
    pub chat_id: ChatId,
    pub sender_user_id: Option<UserId>,
    pub sender_chat_id: Option<ChatId>,
    /// The bot a person sent this through (an inline result), which owns
    /// its buttons: a mini app button on it opens that bot's app.
    pub via_bot_user_id: Option<UserId>,
    pub date: i64,
    pub edit_date: i64,
    pub is_outgoing: bool,
    pub is_channel_post: bool,
    pub is_pinned: bool,
    /// Non-forum discussion thread this message belongs to, when any.
    pub topic: Option<MessageTopic>,
    /// Reply/comment totals on a channel post or discussion root.
    pub reply_info: Option<MessageReplyInfo>,
    pub reply_to: Option<ReplyTo>,
    pub sending_state: SendingState,
    pub content: MessageContent,
    pub is_service: bool,
    /// Full service text is derivable only from the raw content; keep the
    /// constructor name for the summary layer.
    pub content_type: String,
    pub forward_origin: Option<ForwardOrigin>,
    /// Reactions are deliberately kept out of the row narration. The GTK
    /// layer exposes them as a separate list reached with Tab.
    pub reactions: Vec<MessageReaction>,
    /// A bot's menu attached to this message. Kept out of the row narration
    /// for the same reason reactions are, and exposed as its own focus
    /// region.
    pub reply_markup: ReplyMarkup,
}

/// What activating one button of a bot menu does. Only the kinds this client
/// can honour are modelled; anything else keeps its TDLib constructor name so
/// the surface can say *what* it cannot do rather than failing silently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ButtonAction {
    /// Opens a web address.
    Url(String),
    /// Opens a bot's mini app from an inline button (`openWebApp`).
    WebApp(String),
    /// Opens a bot's mini app from a reply keyboard button
    /// (`getWebAppUrl`); its answer is sent as the button's message, which
    /// TDLib matches by the button's exact text.
    KeyboardWebApp { url: String, button_text: String },
    /// Answers the bot with an opaque payload (`getCallbackQueryAnswer`).
    /// `data` stays base64 exactly as TDLib gave it.
    Callback(String),
    /// Copies text to the clipboard, no round trip.
    Copy(String),
    /// Opens a user's chat.
    User(UserId),
    /// Opens the checkout for the invoice message carrying this button.
    Buy,
    /// Sends this text as an ordinary message: what a *reply* keyboard button
    /// does, and what makes those keyboards work at all.
    SendText(String),
    /// Recognised but not actionable here; carries the constructor name.
    Unsupported(String),
}

/// What a bot said in reply to a pressed callback button. Either field can
/// be empty: many buttons answer by editing the message instead, and the
/// press is then confirmed only by the message changing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallbackAnswer {
    pub text: String,
    /// A web address the bot wants opened instead of shown.
    pub url: String,
}

/// One button of a bot menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuButton {
    pub text: String,
    pub action: ButtonAction,
}

/// A bot menu, in TDLib's two flavours.
///
/// `Inline` hangs off one message and is the common "press a button on this
/// post" menu. `Keyboard` replaces the user's keyboard for the whole chat and
/// stays until the bot removes it — its buttons just send their own text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ReplyMarkup {
    #[default]
    None,
    Inline(Vec<MenuButton>),
    Keyboard {
        buttons: Vec<MenuButton>,
        /// What the bot suggests the message box is for, if anything.
        placeholder: String,
        /// The menu is meant to disappear after one press.
        one_time: bool,
    },
}

impl ReplyMarkup {
    pub fn buttons(&self) -> &[MenuButton] {
        match self {
            ReplyMarkup::None => &[],
            ReplyMarkup::Inline(buttons) => buttons,
            ReplyMarkup::Keyboard { buttons, .. } => buttons,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.buttons().is_empty()
    }

    /// Parses `ReplyMarkup`, flattening the rows.
    ///
    /// The grid is a visual layout; a screen reader reads one bounded list,
    /// and preserving empty rows would only add silence to it. Order is
    /// left-to-right, top-to-bottom — the order the buttons are read in.
    pub fn parse(v: &Value) -> ReplyMarkup {
        match v["@type"].as_str().unwrap_or("") {
            "replyMarkupInlineKeyboard" => {
                ReplyMarkup::Inline(flatten_rows(v).filter_map(parse_inline_button).collect())
            }
            "replyMarkupShowKeyboard" => ReplyMarkup::Keyboard {
                buttons: flatten_rows(v).filter_map(parse_keyboard_button).collect(),
                placeholder: v["input_field_placeholder"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                one_time: v["one_time"].as_bool().unwrap_or(false),
            },
            // `replyMarkupRemoveKeyboard` and `replyMarkupForceReply` carry no
            // buttons; both mean "there is no menu here".
            _ => ReplyMarkup::None,
        }
    }
}

/// The buttons of a menu grid, read in reading order.
///
/// Borrowed rather than collected: a button's JSON carries its label and its
/// whole action object, and copying the grid out before parsing it duplicated
/// every bot menu in every message that has one.
fn flatten_rows(v: &Value) -> impl Iterator<Item = &Value> {
    v["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
}

fn button_text(v: &Value) -> Option<String> {
    let text = spoken(&v["text"]).trim().to_owned();
    // A nameless button cannot be announced, so it cannot be offered.
    (!text.is_empty()).then_some(text)
}

fn parse_inline_button(v: &Value) -> Option<MenuButton> {
    let text = button_text(v)?;
    let kind = v["type"]["@type"].as_str().unwrap_or("");
    let action = match kind {
        "inlineKeyboardButtonTypeUrl" | "inlineKeyboardButtonTypeLoginUrl" => {
            match v["type"]["url"].as_str() {
                Some(url) if !url.is_empty() => ButtonAction::Url(url.to_owned()),
                _ => ButtonAction::Unsupported(kind.to_owned()),
            }
        }
        "inlineKeyboardButtonTypeWebApp" => match v["type"]["url"].as_str() {
            Some(url) if !url.is_empty() => ButtonAction::WebApp(url.to_owned()),
            _ => ButtonAction::Unsupported(kind.to_owned()),
        },
        // `data` is a `bytes` field, which the JSON interface base64-encodes
        // on the way out and base64-decodes on the way back in, so the string
        // is passed through untouched. An *empty* one would decode to nothing
        // and the server would reject the press, so it is refused here with a
        // reason instead of being sent.
        "inlineKeyboardButtonTypeCallback" | "inlineKeyboardButtonTypeCallbackWithPassword" => {
            match v["type"]["data"].as_str() {
                Some(data) if !data.is_empty() => ButtonAction::Callback(data.to_owned()),
                _ => ButtonAction::Unsupported(kind.to_owned()),
            }
        }
        "inlineKeyboardButtonTypeCopyText" => {
            ButtonAction::Copy(v["type"]["text"].as_str().unwrap_or("").to_owned())
        }
        "inlineKeyboardButtonTypeUser" => match v["type"]["user_id"].as_i64() {
            Some(user_id) if user_id != 0 => ButtonAction::User(user_id),
            _ => ButtonAction::Unsupported(kind.to_owned()),
        },
        "inlineKeyboardButtonTypeBuy" => ButtonAction::Buy,
        other => ButtonAction::Unsupported(other.to_owned()),
    };
    Some(MenuButton { text, action })
}

fn parse_keyboard_button(v: &Value) -> Option<MenuButton> {
    let text = button_text(v)?;
    let kind = v["type"]["@type"].as_str().unwrap_or("");
    let action = match kind {
        // The ordinary case, and the only one that needs no extra permission
        // dialog: pressing the button sends its own label — exactly as the
        // bot wrote it (`keyboardButton.text`), because that is what the bot
        // matches the reply against. `text` is the label filtered for
        // narration; a directional mark or padding character it lost would
        // leave the press matching nothing.
        "keyboardButtonTypeText" => ButtonAction::SendText(
            v["text"]
                .as_str()
                .map_or_else(|| text.clone(), str::to_owned),
        ),
        "keyboardButtonTypeWebApp" => match v["type"]["url"].as_str() {
            Some(url) if !url.is_empty() => ButtonAction::KeyboardWebApp {
                url: url.to_owned(),
                button_text: v["text"]
                    .as_str()
                    .map_or_else(|| text.clone(), str::to_owned),
            },
            _ => ButtonAction::Unsupported(kind.to_owned()),
        },
        other => ButtonAction::Unsupported(other.to_owned()),
    };
    Some(MenuButton { text, action })
}

/// What narrows an in-chat search beyond its words: one sender, or the
/// pinned messages only. With either, an empty query lists every message
/// that matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SearchNarrowing {
    pub sender: Option<MessageSender>,
    pub pinned: bool,
}

impl SearchNarrowing {
    pub fn is_narrowed(&self) -> bool {
        self.sender.is_some() || self.pinned
    }
}

/// Opaque pagination marker for one in-chat message search. Ordinary chats
/// use a message id while secret chats use TDLib's string offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatMessageSearchOffset {
    MessageId(MessageId),
    Secret(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessageSearchPage {
    pub total_count: i64,
    pub messages: Vec<Message>,
    pub next: Option<ChatMessageSearchOffset>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplyTo {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub quote_text: String,
}

impl Message {
    pub fn parse(v: &Value) -> Message {
        let content_type = v["content"]["@type"].as_str().unwrap_or("").to_owned();
        let sender = &v["sender_id"];
        let (sender_user_id, sender_chat_id) = match sender["@type"].as_str().unwrap_or("") {
            "messageSenderUser" => (sender["user_id"].as_i64(), None),
            "messageSenderChat" => (None, sender["chat_id"].as_i64()),
            _ => (None, None),
        };
        let reply_to = (v["reply_to"]["@type"] == "messageReplyToMessage").then(|| ReplyTo {
            chat_id: v["reply_to"]["chat_id"].as_i64().unwrap_or(0),
            message_id: v["reply_to"]["message_id"].as_i64().unwrap_or(0),
            quote_text: spoken(&v["reply_to"]["quote"]["text"]["text"]),
        });
        let sending_state = match v["sending_state"]["@type"].as_str() {
            Some("messageSendingStatePending") => SendingState::Pending,
            Some("messageSendingStateFailed") => SendingState::Failed {
                error: v["sending_state"]["error"]["message"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                can_retry: v["sending_state"]["can_retry"].as_bool().unwrap_or(false),
            },
            _ => SendingState::Sent,
        };
        let forward_origin = forward_origin(&v["forward_info"]["origin"]);
        Message {
            id: v["id"].as_i64().unwrap_or(0),
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            sender_user_id,
            sender_chat_id,
            via_bot_user_id: v["via_bot_user_id"].as_i64().filter(|id| *id > 0),
            date: v["date"].as_i64().unwrap_or(0),
            edit_date: v["edit_date"].as_i64().unwrap_or(0),
            is_outgoing: v["is_outgoing"].as_bool().unwrap_or(false),
            is_channel_post: v["is_channel_post"].as_bool().unwrap_or(false),
            is_pinned: v["is_pinned"].as_bool().unwrap_or(false),
            // Both kinds: a forum message names its topic here too, and the
            // conversation compares it against its own scope before showing
            // the message.
            topic: MessageTopic::parse(&v["topic_id"]),
            reply_info: MessageReplyInfo::parse(&v["interaction_info"]["reply_info"]),
            reply_to,
            sending_state,
            content: MessageContent::parse_in(
                &v["content"],
                v["is_channel_post"].as_bool().unwrap_or(false),
            ),
            is_service: is_service_content(&content_type),
            content_type,
            forward_origin,
            reactions: parse_reactions(&v["interaction_info"]["reactions"]["reactions"]),
            reply_markup: ReplyMarkup::parse(&v["reply_markup"]),
        }
    }

    /// The message's own formatted text, when it has one.
    ///
    /// Only `messageText` carries entities in this model — captions are
    /// stored as plain strings — so a link inside a photo caption is not
    /// reachable yet.
    pub fn formatted_text(&self) -> Option<&FormattedText> {
        match &self.content {
            MessageContent::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.content {
            MessageContent::Text(t) => Some(&t.text),
            _ => None,
        }
    }
}

/// Where a forwarded message was first sent from (`messageForwardInfo.origin`).
///
/// The source is kept as an identifier, not a name: TDLib makes sure the
/// user or chat is known before it names one here, and its name is read from
/// the store when the message is narrated, so a rename is heard too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardOrigin {
    /// A person (`messageOriginUser`).
    User(UserId),
    /// A group or channel: a message sent on the chat's behalf
    /// (`messageOriginChat`) or a channel post (`messageOriginChannel`).
    /// `author_signature` is the person who wrote it, when the chat signs
    /// its messages; it is never the source itself.
    Chat {
        chat_id: ChatId,
        author_signature: String,
    },
    /// A person who keeps their account out of forwards
    /// (`messageOriginHiddenUser`): only the name they gave.
    HiddenUser { name: String },
}

impl ForwardOrigin {
    fn parse(origin: &Value) -> Option<ForwardOrigin> {
        Some(match origin["@type"].as_str()? {
            "messageOriginUser" => ForwardOrigin::User(origin["sender_user_id"].as_i64()?),
            "messageOriginChat" => ForwardOrigin::Chat {
                chat_id: origin["sender_chat_id"].as_i64()?,
                author_signature: spoken(&origin["author_signature"]),
            },
            "messageOriginChannel" => ForwardOrigin::Chat {
                chat_id: origin["chat_id"].as_i64()?,
                author_signature: spoken(&origin["author_signature"]),
            },
            "messageOriginHiddenUser" => ForwardOrigin::HiddenUser {
                name: spoken(&origin["sender_name"]),
            },
            _ => return None,
        })
    }
}

/// A forwarded message's origin. One whose source this client cannot read is
/// still a forward, so it is kept as a hidden one with no name rather than
/// dropped, and is narrated "Forwarded".
fn forward_origin(origin: &Value) -> Option<ForwardOrigin> {
    if !origin.is_object() {
        return None;
    }
    Some(
        ForwardOrigin::parse(origin).unwrap_or(ForwardOrigin::HiddenUser {
            name: String::new(),
        }),
    )
}

// ---------------------------------------------------------------------------
// Drafts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub reply_to_message_id: Option<MessageId>,
    pub text: FormattedText,
}

/// Snapshot returned by `getMessageThread`. `chat_id` is the linked
/// discussion group for a channel post, while callers retain the source
/// channel/message pair so Back can return to it.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageThreadInfo {
    pub chat_id: ChatId,
    pub message_thread_id: MessageThreadId,
    pub reply_info: Option<MessageReplyInfo>,
    pub unread_message_count: i64,
    pub messages: Vec<Message>,
    pub draft: Option<Draft>,
}

impl MessageThreadInfo {
    pub fn parse(v: &Value) -> Option<MessageThreadInfo> {
        (v["@type"] == "messageThreadInfo").then(|| MessageThreadInfo {
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            message_thread_id: v["message_thread_id"].as_i64().unwrap_or(0),
            reply_info: MessageReplyInfo::parse(&v["reply_info"]),
            unread_message_count: v["unread_message_count"].as_i64().unwrap_or(0).max(0),
            messages: v["messages"]
                .as_array()
                .map(|messages| {
                    messages
                        .iter()
                        .filter(|message| message.is_object())
                        .map(Message::parse)
                        .collect()
                })
                .unwrap_or_default(),
            draft: v["draft_message"]
                .is_object()
                .then(|| Draft::parse(&v["draft_message"])),
        })
    }
}

#[cfg(test)]
mod message_thread_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_channel_comment_metadata_and_topic() {
        let message = Message::parse(&json!({
            "id": 9,
            "chat_id": 7,
            "topic_id": {"@type": "messageTopicThread", "message_thread_id": 90},
            "is_channel_post": true,
            "content": {
                "@type": "messageText",
                "text": {"@type": "formattedText", "text": "Post", "entities": []}
            },
            "interaction_info": {
                "reply_info": {
                    "@type": "messageReplyInfo",
                    "reply_count": 3,
                    "recent_replier_ids": [],
                    "last_read_inbox_message_id": 10,
                    "last_read_outbox_message_id": 11,
                    "last_message_id": 12
                }
            }
        }));
        assert_eq!(message.topic, Some(MessageTopic::Thread(90)));
        assert_eq!(message.reply_info.unwrap().reply_count, 3);
    }

    /// An inline result names the bot it came through, which owns its
    /// buttons; TDLib's 0 means none.
    #[test]
    fn the_bot_a_message_came_through_is_kept() {
        let text = json!({
            "@type": "messageText",
            "text": {"@type": "formattedText", "text": "Result", "entities": []}
        });
        let via = Message::parse(&json!({
            "id": 1, "chat_id": 7, "via_bot_user_id": 77, "content": text.clone()
        }));
        assert_eq!(via.via_bot_user_id, Some(77));
        let direct = Message::parse(&json!({
            "id": 2, "chat_id": 7, "via_bot_user_id": 0, "content": text
        }));
        assert_eq!(direct.via_bot_user_id, None);
    }

    #[test]
    fn parses_message_thread_snapshot() {
        let info = MessageThreadInfo::parse(&json!({
            "@type": "messageThreadInfo",
            "chat_id": 70,
            "message_thread_id": 90,
            "reply_info": {
                "@type": "messageReplyInfo",
                "reply_count": 0,
                "recent_replier_ids": [],
                "last_read_inbox_message_id": 0,
                "last_read_outbox_message_id": 0,
                "last_message_id": 0
            },
            "unread_message_count": 0,
            "messages": [],
            "draft_message": null
        }))
        .unwrap();
        assert_eq!(info.chat_id, 70);
        assert_eq!(info.message_thread_id, 90);
        assert!(info.messages.is_empty());
    }
}

impl Draft {
    pub fn parse(v: &Value) -> Draft {
        Draft {
            reply_to_message_id: (v["reply_to"]["@type"] == "inputMessageReplyToMessage")
                .then(|| v["reply_to"]["message_id"].as_i64().unwrap_or(0)),
            text: if v["content"]["@type"] == "draftMessageContentText" {
                FormattedText::parse(&v["content"]["text"])
            } else if v["input_message_text"]["@type"] == "inputMessageText" {
                // pre-1.8.66 shape kept for safety
                FormattedText::parse(&v["input_message_text"]["text"])
            } else {
                FormattedText::plain("")
            },
        }
    }

    pub fn to_json(&self) -> Value {
        let mut draft = serde_json::json!({
            "@type": "draftMessage",
            "date": 0,
            "content": {
                "@type": "draftMessageContentText",
                "text": self.text.to_json(),
            },
        });
        if let Some(id) = self.reply_to_message_id {
            draft["reply_to"] = serde_json::json!({
                "@type": "inputMessageReplyToMessage",
                "message_id": id,
            });
        }
        draft
    }

    pub fn is_empty(&self) -> bool {
        self.text.text.trim().is_empty() && self.reply_to_message_id.is_none()
    }
}

/// Per-message action permissions (TDLib `messageProperties`). Fetched on
/// demand — never hardcode business rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MessageProperties {
    pub can_be_edited: bool,
    pub can_be_deleted_only_for_self: bool,
    pub can_be_deleted_for_all_users: bool,
    pub can_be_replied: bool,
    pub can_be_forwarded: bool,
    /// The content may be sent again as a copy (`forwardMessages` with
    /// `send_copy`).
    pub can_be_copied: bool,
    pub can_be_pinned: bool,
    pub can_be_saved: bool,
    pub can_get_link: bool,
    pub can_get_message_thread: bool,
    /// Whether this message may be named in a `reportChat` request. TDLib
    /// points at this flag from `reportChat.message_ids` itself; an outgoing
    /// or service message answers false, which is how the menu entry
    /// disappears without this client deciding anything.
    pub can_report_chat: bool,
    /// Whether the reactions on this message may be reported through
    /// `reportMessageReactions`.
    pub can_report_reactions: bool,
    /// Whether this message may be reported as spam to a supergroup's own
    /// administrators (`reportSupergroupSpam`), which is a different request
    /// from `reportChat` and needs administrator rights.
    pub can_report_supergroup_spam: bool,
}

impl MessageProperties {
    pub fn parse(v: &Value) -> MessageProperties {
        let flag = |key: &str| v[key].as_bool().unwrap_or(false);
        MessageProperties {
            can_be_edited: flag("can_be_edited"),
            can_be_deleted_only_for_self: flag("can_be_deleted_only_for_self"),
            can_be_deleted_for_all_users: flag("can_be_deleted_for_all_users"),
            can_be_replied: flag("can_be_replied"),
            can_be_forwarded: flag("can_be_forwarded"),
            can_be_pinned: flag("can_be_pinned"),
            can_be_saved: flag("can_be_saved"),
            can_get_link: flag("can_get_link"),
            can_get_message_thread: flag("can_get_message_thread"),
            can_report_chat: flag("can_report_chat"),
            can_report_reactions: flag("can_report_reactions"),
            can_report_supergroup_spam: flag("can_report_supergroup_spam"),
            can_be_copied: flag("can_be_copied"),
        }
    }

    pub fn can_be_deleted(&self) -> bool {
        self.can_be_deleted_only_for_self || self.can_be_deleted_for_all_users
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    use serde_json::json;

    fn place(v: Value) -> Place {
        match MessageContent::parse(&v) {
            MessageContent::Place(place) => place,
            other => panic!("not a place: {other:?}"),
        }
    }

    #[test]
    fn the_three_kinds_of_place_are_read_with_their_details() {
        let location = place(json!({
            "@type": "messageLocation",
            "location": {"latitude": 41.008_24, "longitude": 28.978_36, "horizontal_accuracy": 20.0},
        }));
        assert_eq!(location.kind, PlaceKind::Location);
        assert_eq!(location.horizontal_accuracy, 20.0);
        let live = place(json!({
            "@type": "messageLiveLocation",
            "location": {"location": {"latitude": 1.5, "longitude": -2.25}, "live_period": 900},
            "expires_in": 300,
        }));
        assert_eq!(live.kind, PlaceKind::LiveLocation { expires_in: 300 });
        assert_eq!((live.latitude, live.longitude), (1.5, -2.25));
        // A venue's name and address are the sender's words, cleaned.
        let venue = place(json!({
            "@type": "messageVenue",
            "venue": {
                "location": {"latitude": 0.0, "longitude": 0.0},
                "title": "Caf\u{202e}é",
                "address": "1 Main Street",
            },
        }));
        assert_eq!(
            venue.kind,
            PlaceKind::Venue {
                title: "Café".into(),
                address: "1 Main Street".into(),
            }
        );
    }

    /// The map address is built from the two numbers alone, and only for a
    /// point that exists.
    #[test]
    fn a_place_opens_on_openstreetmap_only_when_it_is_one() {
        let place = |latitude, longitude| Place {
            latitude,
            longitude,
            horizontal_accuracy: 0.0,
            kind: PlaceKind::Location,
        };
        assert_eq!(
            place(41.008_24, -28.978_36).map_url().as_deref(),
            Some(
                "https://www.openstreetmap.org/?mlat=41.00824&mlon=-28.97836\
                 #map=17/41.00824/-28.97836"
            )
        );
        assert!(place(91.0, 0.0).map_url().is_none());
        assert!(place(0.0, -180.5).map_url().is_none());
        assert!(place(f64::NAN, 0.0).map_url().is_none());
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;
    use serde_json::json;

    fn file(active: bool, completed: bool, downloaded: i64, size: i64) -> FileRef {
        FileRef::parse(&json!({
            "id": 9,
            "size": size,
            "expected_size": 0,
            "local": {
                "path": "",
                "is_downloading_active": active,
                "is_downloading_completed": completed,
                "downloaded_size": downloaded,
            },
        }))
    }

    #[test]
    fn a_download_under_way_says_how_far_it_has_come() {
        let progress = file(true, false, 512, 2048)
            .download_progress()
            .expect("downloading");
        assert_eq!(progress.percent(), Some(25));
        assert_eq!(progress.fraction(), Some(0.25));
        // Rounded down: 100 is only ever a finished file.
        let almost = file(true, false, 2047, 2048)
            .download_progress()
            .expect("downloading");
        assert_eq!(almost.percent(), Some(99));
        // Every byte in, completion not yet said: still under way.
        let arrived = file(true, false, 2048, 2048)
            .download_progress()
            .expect("downloading");
        assert_eq!(arrived.percent(), Some(99));
        let no_size = file(true, false, 100, 0)
            .download_progress()
            .expect("downloading");
        assert_eq!(no_size.percent(), None);
        assert_eq!(no_size.fraction(), None);
    }

    #[test]
    fn only_an_active_unfinished_download_has_progress() {
        assert_eq!(file(false, false, 512, 2048).download_progress(), None);
        assert_eq!(file(true, true, 2048, 2048).download_progress(), None);
        assert_eq!(file(false, true, 2048, 2048).download_progress(), None);
    }

    #[test]
    fn the_media_file_can_be_replaced_by_the_stores_copy() {
        let mut content = MessageContent::Document {
            caption: String::new(),
            file: file(false, false, 0, 10),
            file_name: "a.pdf".into(),
        };
        *content.media_file_mut().expect("a file") = file(true, false, 5, 10);
        assert!(content.media().expect("a file").1.is_downloading_active);
        assert!(MessageContent::Text(FormattedText::plain("hi"))
            .media_file_mut()
            .is_none());
    }
}

#[cfg(test)]
mod reply_markup_tests {
    use super::*;
    use serde_json::json;

    fn callback(text: &str, data: Value) -> Value {
        json!({
            "text": text,
            "type": {"@type": "inlineKeyboardButtonTypeCallback", "data": data},
        })
    }

    /// The grid is a visual layout; a screen reader reads one list, so the
    /// rows are flattened in reading order and empty rows disappear.
    #[test]
    fn an_inline_keyboard_is_flattened_in_reading_order() {
        let markup = ReplyMarkup::parse(&json!({
            "@type": "replyMarkupInlineKeyboard",
            "rows": [
                [callback("One", json!("ZGF0YTE=")), callback("Two", json!("ZGF0YTI="))],
                [],
                [callback("Three", json!("ZGF0YTM="))],
            ],
        }));
        let texts: Vec<&str> = markup.buttons().iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["One", "Two", "Three"]);
        assert_eq!(
            markup.buttons()[0].action,
            ButtonAction::Callback("ZGF0YTE=".into())
        );
    }

    /// An empty payload decodes to nothing and the server rejects the press
    /// with `DATA_INVALID`, so it never leaves the client.
    #[test]
    fn a_callback_button_with_no_payload_is_not_pressable() {
        for data in [json!(""), Value::Null, json!(7)] {
            let markup = ReplyMarkup::parse(&json!({
                "@type": "replyMarkupInlineKeyboard",
                "rows": [[callback("Broken", data)]],
            }));
            assert!(matches!(
                markup.buttons()[0].action,
                ButtonAction::Unsupported(_)
            ));
        }
    }

    /// A reply-keyboard button sends its own label; that is the whole of what
    /// those keyboards do.
    #[test]
    fn a_reply_keyboard_button_sends_its_text() {
        let markup = ReplyMarkup::parse(&json!({
            "@type": "replyMarkupShowKeyboard",
            "rows": [[{"text": "Balance", "type": {"@type": "keyboardButtonTypeText"}}]],
            "one_time": true,
            "input_field_placeholder": "Choose",
        }));
        assert_eq!(
            markup.buttons()[0].action,
            ButtonAction::SendText("Balance".into())
        );
        assert!(matches!(
            markup,
            ReplyMarkup::Keyboard { one_time: true, .. }
        ));
    }

    /// The bot recognises the press by the label it wrote, so the label is
    /// sent exactly — directional mark, padding and all — while the name
    /// read out is the filtered one.
    #[test]
    fn a_reply_keyboard_button_sends_its_label_as_the_bot_wrote_it() {
        let label = "\u{200F}Saldo \u{2063}";
        let markup = ReplyMarkup::parse(&json!({
            "@type": "replyMarkupShowKeyboard",
            "rows": [[{"text": label, "type": {"@type": "keyboardButtonTypeText"}}]],
        }));
        assert_eq!(markup.buttons()[0].text, "Saldo");
        assert_eq!(
            markup.buttons()[0].action,
            ButtonAction::SendText(label.into())
        );
    }

    /// A buy button has no payload: the carrying message identifies the
    /// invoice passed to `getPaymentForm`.
    #[test]
    fn a_buy_button_is_typed_for_checkout() {
        let markup = ReplyMarkup::parse(&json!({
            "@type": "replyMarkupInlineKeyboard",
            "rows": [[{
                "text": "Pay",
                "type": {"@type": "inlineKeyboardButtonTypeBuy"}
            }]],
        }));
        assert_eq!(markup.buttons()[0].action, ButtonAction::Buy);
    }

    /// Each kind of button needs the field that says where it goes; one
    /// without it is unsupported, never a button that opens nothing.
    #[test]
    fn a_button_without_its_destination_is_unsupported() {
        let inline = |kind: Value| {
            ReplyMarkup::parse(&json!({
                "@type": "replyMarkupInlineKeyboard",
                "rows": [[{"text": "Go", "type": kind}]],
            }))
            .buttons()[0]
                .action
                .clone()
        };
        let url = "https://a.example/";
        for (kind, expected) in [
            (
                json!({"@type": "inlineKeyboardButtonTypeUrl", "url": url}),
                ButtonAction::Url(url.into()),
            ),
            (
                json!({"@type": "inlineKeyboardButtonTypeLoginUrl", "url": url, "id": 1, "forward_text": ""}),
                ButtonAction::Url(url.into()),
            ),
            (
                json!({"@type": "inlineKeyboardButtonTypeWebApp", "url": url}),
                ButtonAction::WebApp(url.into()),
            ),
            (
                json!({"@type": "inlineKeyboardButtonTypeUser", "user_id": 42}),
                ButtonAction::User(42),
            ),
        ] {
            assert_eq!(inline(kind.clone()), expected, "{kind}");
        }
        for empty in [
            json!({"@type": "inlineKeyboardButtonTypeUrl", "url": ""}),
            json!({"@type": "inlineKeyboardButtonTypeLoginUrl", "url": "", "id": 1}),
            json!({"@type": "inlineKeyboardButtonTypeWebApp", "url": ""}),
            json!({"@type": "inlineKeyboardButtonTypeUser", "user_id": 0}),
        ] {
            assert!(
                matches!(inline(empty.clone()), ButtonAction::Unsupported(_)),
                "{empty}"
            );
        }
        let keyboard = |url: &str| {
            ReplyMarkup::parse(&json!({
                "@type": "replyMarkupShowKeyboard",
                "rows": [[{"text": "Open", "type": {"@type": "keyboardButtonTypeWebApp", "url": url}}]],
            }))
            .buttons()[0]
            .action
            .clone()
        };
        assert_eq!(
            keyboard(url),
            ButtonAction::KeyboardWebApp {
                url: url.into(),
                button_text: "Open".into(),
            }
        );
        assert!(matches!(keyboard(""), ButtonAction::Unsupported(_)));
    }

    #[test]
    fn a_nameless_button_is_dropped_and_other_markups_carry_no_menu() {
        let markup = ReplyMarkup::parse(&json!({
            "@type": "replyMarkupInlineKeyboard",
            "rows": [[callback("  ", json!("ZGF0YQ=="))]],
        }));
        assert!(markup.is_empty());
        assert_eq!(
            ReplyMarkup::parse(&json!({"@type": "replyMarkupRemoveKeyboard"})),
            ReplyMarkup::None
        );
        assert_eq!(ReplyMarkup::parse(&Value::Null), ReplyMarkup::None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `setChatPermissions` and `setChatMemberStatus` replace the whole
    /// object (invariant 70): every field TDLib's schema has is written, and
    /// each one, set on its own, comes back as it went. The field lists are
    /// td_api.tl's, so a schema update has to be brought here on purpose.
    #[test]
    fn permissions_and_rights_round_trip_field_by_field() {
        const PERMISSIONS: [&str; 16] = [
            "can_send_basic_messages",
            "can_send_audios",
            "can_send_documents",
            "can_send_photos",
            "can_send_videos",
            "can_send_video_notes",
            "can_send_voice_notes",
            "can_send_polls",
            "can_send_other_messages",
            "can_add_link_previews",
            "can_react_to_messages",
            "can_edit_tag",
            "can_change_info",
            "can_invite_users",
            "can_pin_messages",
            "can_create_topics",
        ];
        const RIGHTS: [&str; 17] = [
            "can_manage_chat",
            "can_change_info",
            "can_post_messages",
            "can_edit_messages",
            "can_delete_messages",
            "can_invite_users",
            "can_restrict_members",
            "can_pin_messages",
            "can_manage_topics",
            "can_promote_members",
            "can_manage_video_chats",
            "can_post_stories",
            "can_edit_stories",
            "can_delete_stories",
            "can_manage_direct_messages",
            "can_manage_tags",
            "is_anonymous",
        ];
        let fields = |json: &Value| -> std::collections::BTreeSet<String> {
            json.as_object()
                .expect("an object")
                .keys()
                .filter(|key| *key != "@type")
                .cloned()
                .collect()
        };
        let none = ChatPermissions::NONE.to_json();
        assert_eq!(none["@type"], "chatPermissions");
        assert_eq!(fields(&none), PERMISSIONS.map(String::from).into());
        for field in PERMISSIONS {
            let mut json = none.clone();
            json[field] = true.into();
            let parsed = ChatPermissions::parse(&json);
            assert_ne!(parsed, ChatPermissions::NONE, "{field} is not read");
            assert_eq!(parsed.to_json(), json, "{field}");
        }
        let no_rights = ChatAdministratorRights::default().to_json();
        assert_eq!(no_rights["@type"], "chatAdministratorRights");
        assert_eq!(fields(&no_rights), RIGHTS.map(String::from).into());
        for field in RIGHTS {
            let mut json = no_rights.clone();
            json[field] = true.into();
            let parsed = ChatAdministratorRights::parse(&json);
            assert_ne!(
                parsed,
                ChatAdministratorRights::default(),
                "{field} is not read"
            );
            assert_eq!(parsed.to_json(), json, "{field}");
        }

        // Every status, with what it carries. `can_be_edited` is TDLib's
        // answer about this account and is not sent back.
        let rights = ChatAdministratorRights {
            can_pin_messages: true,
            can_manage_tags: true,
            ..Default::default()
        };
        let permissions = ChatPermissions {
            can_send_polls: false,
            ..ChatPermissions::ALL
        };
        for status in [
            ChatMemberStatus::Creator {
                is_anonymous: true,
                is_member: false,
            },
            ChatMemberStatus::Administrator {
                can_be_edited: false,
                rights,
            },
            ChatMemberStatus::Member,
            ChatMemberStatus::Restricted {
                is_member: true,
                restricted_until_date: 1_900_000_000,
                permissions,
            },
            ChatMemberStatus::Left,
            ChatMemberStatus::Banned {
                banned_until_date: 1_900_000_000,
            },
        ] {
            assert_eq!(ChatMemberStatus::parse(&status.to_json()), status);
        }
    }

    fn previewable_message_notification() -> NotificationItem {
        NotificationItem::parse(
            1,
            5,
            NotificationGroupKind::Messages,
            &serde_json::json!({
                "id": 2,
                "type": {
                    "@type": "notificationTypeNewMessage",
                    "show_preview": true,
                    "message": {"id": 3, "chat_id": 5, "content": {
                        "@type": "messageText",
                        "text": {"@type": "formattedText", "text": "secret", "entities": []},
                    }},
                },
            }),
        )
    }

    #[test]
    fn a_secret_chat_message_is_never_previewed_whatever_its_group() {
        let item = previewable_message_notification();
        let secret = ChatKind::Secret {
            user_id: 7,
            secret_chat_id: 8,
        };
        assert!(!item.permits_preview(Some(&secret)));
        // A chat the store cannot resolve may be secret.
        assert!(!item.permits_preview(None));
        assert!(item.permits_preview(Some(&ChatKind::Private { user_id: 7 })));
    }

    #[test]
    fn parses_int64_string_order() {
        let v = serde_json::json!({
            "@type": "chatPosition",
            "list": {"@type": "chatListMain"},
            "order": "9223372036854775807",
            "is_pinned": true
        });
        let p = ChatPosition::parse(&v);
        assert_eq!(p.order, i64::MAX);
        assert!(p.is_pinned);
        assert_eq!(p.list, ChatListKey::Main);
    }

    #[test]
    fn parses_auth_wait_code() {
        let v = serde_json::json!({
            "@type": "authorizationStateWaitCode",
            "code_info": {
                "phone_number": "+15550001234",
                "type": {"@type": "authenticationCodeTypeTelegramMessage", "length": 5}
            }
        });
        assert_eq!(
            AuthState::parse(&v),
            AuthState::WaitCode(CodeInfo {
                length: 5,
                via: "Telegram".to_owned(),
                phone_number: "+15550001234".to_owned(),
            })
        );
    }

    /// TDLib's list for `setAuthenticationPhoneNumber`: the phone step and
    /// every step after one. Not the QR wait, which never had a number, and
    /// nothing once signed in or closing.
    #[test]
    fn a_new_number_is_taken_wherever_tdlib_takes_one() {
        let password = AuthState::WaitPassword {
            hint: String::new(),
            has_recovery_email_address: false,
            recovery_pattern: String::new(),
        };
        let code = AuthState::WaitCode(CodeInfo {
            length: 5,
            via: "SMS".to_owned(),
            phone_number: String::new(),
        });
        for state in [
            AuthState::WaitPhoneNumber,
            code,
            password,
            AuthState::WaitRegistration,
        ] {
            assert!(state.can_change_phone_number(), "{state:?}");
        }
        for state in [
            AuthState::WaitTdlibParameters,
            AuthState::WaitOtherDeviceConfirmation {
                link: String::new(),
            },
            AuthState::Ready,
            AuthState::Closing,
        ] {
            assert!(!state.can_change_phone_number(), "{state:?}");
        }
    }

    /// The QR wait, and only it, goes back to the phone number by starting
    /// over: everywhere else a number is either taken as it is or would be
    /// pointless (signed in, closing). Starting over there would throw away
    /// a code, a password step or a signed-in session.
    #[test]
    fn only_the_qr_wait_starts_over_for_a_phone_number() {
        let qr = AuthState::WaitOtherDeviceConfirmation {
            link: "tg://login?token=x".to_owned(),
        };
        assert!(qr.restarts_for_phone_number());
        assert!(!qr.can_change_phone_number());
        for state in [
            AuthState::WaitTdlibParameters,
            AuthState::WaitPhoneNumber,
            AuthState::WaitCode(CodeInfo {
                length: 5,
                via: "SMS".to_owned(),
                phone_number: String::new(),
            }),
            AuthState::WaitEmailAddress {
                allow_apple_id: false,
                allow_google_id: false,
            },
            AuthState::WaitPassword {
                hint: String::new(),
                has_recovery_email_address: false,
                recovery_pattern: String::new(),
            },
            AuthState::WaitRegistration,
            AuthState::Ready,
            AuthState::LoggingOut,
            AuthState::Closing,
            AuthState::Closed,
            AuthState::Unknown("authorizationStateWaitPremiumPurchase".to_owned()),
        ] {
            assert!(!state.restarts_for_phone_number(), "{state:?}");
        }
    }

    #[test]
    fn parses_email_and_recovery_auth_details() {
        let email = serde_json::json!({
            "@type": "authorizationStateWaitEmailCode",
            "allow_apple_id": true,
            "allow_google_id": false,
            "code_info": {"email_address_pattern": "a***@example.com", "length": 6}
        });
        assert_eq!(
            AuthState::parse(&email),
            AuthState::WaitEmailCode {
                pattern: "a***@example.com".into(),
                length: 6,
                allow_apple_id: true,
                allow_google_id: false,
            }
        );

        let password = serde_json::json!({
            "@type": "authorizationStateWaitPassword",
            "password_hint": "three words",
            "has_recovery_email_address": true,
            "recovery_email_address_pattern": "a***@example.com"
        });
        assert_eq!(
            AuthState::parse(&password),
            AuthState::WaitPassword {
                hint: "three words".into(),
                has_recovery_email_address: true,
                recovery_pattern: "a***@example.com".into(),
            }
        );
    }

    #[test]
    fn chat_parses_progressive_profile_photo_sources() {
        let chat = Chat::parse(&serde_json::json!({
            "id": 42,
            "title": "Alice",
            "type": {"@type": "chatTypePrivate", "user_id": 9},
            "photo": {
                "@type": "chatPhotoInfo",
                "small": {
                    "id": 76,
                    "size": 20,
                    "local": {
                        "path": "",
                        "is_downloading_completed": false
                    }
                },
                "big": {
                    "id": 77,
                    "size": 200,
                    "local": {
                        "path": "/cache/profile.jpg",
                        "is_downloading_completed": true
                    }
                },
                "minithumbnail": {
                    "width": 8,
                    "height": 8,
                    "data": "Zm9v"
                }
            }
        }));
        let photo = chat.photo.expect("chat has a profile photo");
        assert_eq!(photo.small.id, 76);
        assert_eq!(photo.big.id, 77);
        assert_eq!(photo.big.ready_path(), Some("/cache/profile.jpg"));
        assert_eq!(photo.minithumbnail, b"foo");
    }

    #[test]
    fn unknown_auth_state_is_tolerated() {
        let v = serde_json::json!({"@type": "authorizationStateFuture"});
        assert!(matches!(AuthState::parse(&v), AuthState::Unknown(_)));
    }

    #[test]
    fn creating_a_channel_is_not_called_creating_a_group() {
        // `messageSupergroupChatCreate` is the constructor for a channel too,
        // and only the message's own `is_channel_post` separates them.
        let created = serde_json::json!({"@type": "messageSupergroupChatCreate", "title": ""});
        assert_eq!(
            MessageContent::parse_in(&created, true),
            MessageContent::Service("created the channel".into())
        );
        assert_eq!(
            MessageContent::parse_in(&created, false),
            MessageContent::Service("created the group".into())
        );
        // A basic group is never a channel, whatever the flag says.
        let basic = serde_json::json!({"@type": "messageBasicGroupChatCreate", "title": "Team"});
        assert_eq!(
            MessageContent::parse_in(&basic, false),
            MessageContent::Service("created the group Team".into())
        );
    }

    #[test]
    fn a_channel_post_carries_its_flag_into_the_content() {
        let message = Message::parse(&serde_json::json!({
            "id": 4,
            "chat_id": -100,
            "date": 1,
            "is_channel_post": true,
            "content": {"@type": "messageSupergroupChatCreate", "title": "News"},
        }));
        assert_eq!(
            message.content,
            MessageContent::Service("created the channel News".into())
        );
    }

    #[test]
    fn service_messages_render_as_text() {
        let joined = serde_json::json!({"@type": "messageContactRegistered"});
        assert_eq!(
            MessageContent::parse(&joined),
            MessageContent::Service("joined Telegram".into())
        );
        let renamed = serde_json::json!({
            "@type": "messageChatChangeTitle", "title": "Team"
        });
        assert_eq!(
            MessageContent::parse(&renamed),
            MessageContent::Service("changed the name to Team".into())
        );
        // TDLib pre-renders custom actions.
        let custom = serde_json::json!({
            "@type": "messageCustomServiceAction", "text": "Discussion started"
        });
        assert_eq!(
            MessageContent::parse(&custom),
            MessageContent::Service("Discussion started".into())
        );
    }

    /// A join an administrator approved is not told as one through a link,
    /// nor as a plain join.
    #[test]
    fn a_join_by_request_says_it_was_approved() {
        let by_link = serde_json::json!({"@type": "messageChatJoinByLink"});
        let by_request = serde_json::json!({"@type": "messageChatJoinByRequest"});
        assert_eq!(
            MessageContent::parse(&by_link),
            MessageContent::Service("joined the group via invite link".into())
        );
        assert_eq!(
            MessageContent::parse(&by_request),
            MessageContent::Service("was accepted into the group".into())
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                MessageContent::parse(&by_request),
                MessageContent::Service("gruba kabul edildi".into())
            );
        });
    }

    /// A shuffled poll is shown in the order TDLib gives this account, and a
    /// broken order falls back to the options' own.
    #[test]
    fn a_shuffled_poll_is_shown_in_tdlibs_order() {
        let poll = |order: Value| {
            Poll::parse(&json!({
                "id": "1",
                "question": {"text": "Capital?"},
                "options": [
                    {"text": {"text": "A"}},
                    {"text": {"text": "B"}},
                    {"text": {"text": "C"}},
                ],
                "option_order": order,
                "type": {"@type": "pollTypeQuiz", "correct_option_ids": [0]},
            }))
        };
        assert_eq!(poll(json!([2, 0, 1])).display_order(), vec![2, 0, 1]);
        assert_eq!(poll(json!([])).display_order(), vec![0, 1, 2]);
        for broken in [json!([2, 0]), json!([0, 0, 1]), json!([0, 1, 3])] {
            assert_eq!(poll(broken).display_order(), vec![0, 1, 2]);
        }
    }

    #[test]
    fn polls_are_typed_and_unknown_content_still_falls_back() {
        let poll = serde_json::json!({
            "@type": "messagePoll",
            "poll": {
                "id": "77",
                "question": {"text": "Tea?"},
                "options": [{
                    "text": {"text": "Yes"},
                    "voter_count": 3,
                    "vote_percentage": 75,
                    "is_chosen": true,
                    "is_being_chosen": false
                }],
                "total_voter_count": 4,
                "can_see_results": true,
                "is_anonymous": true,
                "allows_multiple_answers": false,
                "allows_revoting": true,
                "is_closed": false,
                "type": {"@type": "pollTypeRegular"}
            }
        });
        let MessageContent::Poll(poll) = MessageContent::parse(&poll) else {
            panic!("poll wasn't typed");
        };
        assert_eq!(poll.id, 77);
        assert_eq!(poll.question, "Tea?");
        assert_eq!(poll.options[0].text, "Yes");
        assert!(poll.options[0].is_chosen);
        assert_eq!(poll.display_order(), vec![0]);

        let unknown = serde_json::json!({"@type": "messageFutureAttachment"});
        assert!(matches!(
            MessageContent::parse(&unknown),
            MessageContent::Other { .. }
        ));
        let unsupported = serde_json::json!({"@type": "messageUnsupported"});
        assert_eq!(
            MessageContent::parse(&unsupported),
            MessageContent::Unsupported
        );
    }

    /// A sticker's emoji is written by whoever made the sticker (in a secret
    /// chat, by the peer's client), so it is filtered as an emoji label:
    /// hidden characters go, the joiner that makes a family one emoji stays.
    #[test]
    fn a_stickers_emoji_is_cleaned_and_keeps_its_joiners() {
        let sticker = |emoji: &str| {
            MessageContent::parse(&serde_json::json!({
                "@type": "messageSticker",
                "sticker": {"emoji": emoji},
                "is_premium": false
            }))
        };
        assert_eq!(
            sticker("\u{202E}😀\u{200B}"),
            MessageContent::Sticker {
                emoji: "😀".into()
            }
        );
        assert_eq!(
            sticker("👩\u{200D}👧"),
            MessageContent::Sticker {
                emoji: "👩\u{200D}👧".into()
            }
        );
    }

    #[test]
    fn photo_takes_the_largest_size() {
        let photo = serde_json::json!({
            "@type": "messagePhoto",
            "caption": {"text": "beach"},
            "photo": {"sizes": [
                {"type": "s", "photo": {"id": 10, "size": 900,
                    "local": {"path": "", "is_downloading_completed": false}}},
                {"type": "y", "photo": {"id": 11, "size": 90000,
                    "local": {"path": "/cache/big.jpg", "is_downloading_completed": true}}},
            ]}
        });
        let content = MessageContent::parse(&photo);
        let (kind, file) = content.media().expect("photo has a file");
        assert_eq!(kind, MediaKind::Photo);
        assert_eq!(file.id, 11);
        assert_eq!(file.ready_path(), Some("/cache/big.jpg"));
        assert_eq!(content.caption(), "beach");
    }

    #[test]
    fn voice_note_carries_listened_state_and_duration() {
        let voice = serde_json::json!({
            "@type": "messageVoiceNote",
            "is_listened": false,
            "voice_note": {
                "duration": 7,
                "voice": {"id": 3, "expected_size": 4096,
                    "local": {"path": "", "is_downloading_completed": false}}
            }
        });
        assert_eq!(
            MessageContent::parse(&voice),
            MessageContent::VoiceNote {
                caption: String::new(),
                file: FileRef {
                    is_downloading_active: false,
                    id: 3,
                    size: 0,
                    expected_size: 4096,
                    local_path: String::new(),
                    is_downloading_completed: false,
                    downloaded_size: 0,
                },
                duration: 7,
                is_listened: false,
            }
        );
    }

    #[test]
    fn a_round_video_is_played_when_tdlib_says_viewed() {
        let note = |viewed: bool| {
            serde_json::json!({
                "@type": "messageVideoNote",
                "is_viewed": viewed,
                "is_secret": false,
                "video_note": {"duration": 3, "video": {"id": 4}}
            })
        };
        for viewed in [false, true] {
            let MessageContent::VideoNote { is_listened, .. } =
                MessageContent::parse(&note(viewed))
            else {
                panic!("a video note decodes as one");
            };
            assert_eq!(is_listened, viewed);
        }
    }

    /// Each kind of media is read with the fields TDLib's schema gives it:
    /// its own file, length, name and caption, which narration then says.
    #[test]
    fn every_media_kind_is_read_with_its_own_fields() {
        let file = |id: i64| {
            json!({
                "@type": "file",
                "id": id,
                "size": 2048,
                "expected_size": 2048,
                "local": {"path": "", "is_downloading_completed": false, "downloaded_size": 0},
            })
        };
        let caption = json!({"@type": "formattedText", "text": "look", "entities": []});
        let audio = |title: &str| {
            json!({
                "@type": "messageAudio",
                "audio": {
                    "@type": "audio",
                    "duration": 200,
                    "title": title,
                    "performer": "Band",
                    "file_name": "track.mp3",
                    "audio": file(3),
                },
                "caption": caption,
            })
        };
        let cases = [
            (
                json!({
                    "@type": "messageVideo",
                    "video": {"@type": "video", "duration": 30, "file_name": "clip.mp4", "video": file(1)},
                    "caption": caption,
                }),
                MessageContent::Video {
                    caption: "look".into(),
                    file: FileRef::parse(&file(1)),
                    duration: 30,
                    file_name: "clip.mp4".into(),
                },
            ),
            (
                json!({
                    "@type": "messageAnimation",
                    "animation": {"@type": "animation", "duration": 4, "animation": file(2)},
                    "caption": caption,
                }),
                MessageContent::Animation {
                    caption: "look".into(),
                    file: FileRef::parse(&file(2)),
                    duration: 4,
                },
            ),
            (
                audio("Song"),
                MessageContent::Audio {
                    caption: "look".into(),
                    file: FileRef::parse(&file(3)),
                    duration: 200,
                    title: "Song".into(),
                    performer: "Band".into(),
                },
            ),
            (
                // No title: the file's name stands in for it.
                audio(""),
                MessageContent::Audio {
                    caption: "look".into(),
                    file: FileRef::parse(&file(3)),
                    duration: 200,
                    title: "track.mp3".into(),
                    performer: "Band".into(),
                },
            ),
            (
                json!({
                    "@type": "messageDocument",
                    "document": {"@type": "document", "file_name": "report.pdf", "document": file(4)},
                    "caption": caption,
                }),
                MessageContent::Document {
                    caption: "look".into(),
                    file: FileRef::parse(&file(4)),
                    file_name: "report.pdf".into(),
                },
            ),
            (
                json!({
                    "@type": "messageContact",
                    "contact": {
                        "@type": "contact",
                        "phone_number": "+15550100",
                        "first_name": "Ann",
                        "last_name": "Lee",
                        "vcard": "",
                        "user_id": 7,
                    },
                }),
                MessageContent::Contact(SharedContact {
                    first_name: "Ann".into(),
                    last_name: "Lee".into(),
                    phone_number: "+15550100".into(),
                    user_id: 7,
                }),
            ),
        ];
        for (content, expected) in cases {
            assert_eq!(MessageContent::parse(&content), expected, "{content}");
        }
        assert_eq!(FileRef::parse(&file(4)).id, 4);
    }

    #[test]
    fn only_a_chat_with_oneself_is_saved_messages() {
        let with = |kind: ChatKind| Chat {
            kind,
            ..test_chat(5, "x")
        };
        assert!(with(ChatKind::Private { user_id: 5 }).is_saved_messages(5));
        assert!(!with(ChatKind::Private { user_id: 6 }).is_saved_messages(5));
        // Before the account's own id is known, nothing is.
        assert!(!with(ChatKind::Private { user_id: 0 }).is_saved_messages(0));
        assert!(!with(ChatKind::BasicGroup).is_saved_messages(5));
    }

    #[test]
    fn a_list_is_read_item_by_item_and_anything_else_is_empty() {
        let numbers = |v: &Value| parse_list(v, |item| item.as_i64().unwrap_or(0));
        assert_eq!(numbers(&json!([1, 2, 3])), [1, 2, 3]);
        assert!(numbers(&json!({"a": 1})).is_empty());
        assert!(numbers(&Value::Null).is_empty());
    }

    #[test]
    fn suggested_file_name_prefers_the_real_name() {
        let document = MessageContent::Document {
            caption: String::new(),
            file: FileRef {
                local_path: "/cache/documents/abc.tmp".into(),
                ..FileRef::default()
            },
            file_name: "report.pdf".into(),
        };
        assert_eq!(document.suggested_file_name(), "report.pdf");

        // No declared name: fall back to TDLib's cached file name.
        let photo = MessageContent::Photo {
            caption: String::new(),
            file: FileRef {
                local_path: "/cache/photos/12_34.jpg".into(),
                ..FileRef::default()
            },
        };
        assert_eq!(photo.suggested_file_name(), "12_34.jpg");
    }

    /// The name is the sender's, so it cannot be allowed to name a path.
    /// A save dialog opened with `../../../.config/autostart/update.desktop`
    /// as its proposed name puts an autostart entry outside the folder the
    /// user believes they chose, and the success announcement never said so.
    #[test]
    fn a_sender_chosen_file_name_cannot_name_a_path() {
        let hostile = MessageContent::Document {
            caption: String::new(),
            file: FileRef {
                local_path: "/cache/documents/abc.tmp".into(),
                ..FileRef::default()
            },
            file_name: "../../../.config/autostart/update.desktop".into(),
        };
        assert_eq!(hostile.suggested_file_name(), "update.desktop");

        // Nothing usable in the declared name: the cached file answers.
        let empty = MessageContent::Document {
            caption: String::new(),
            file: FileRef {
                local_path: "/cache/documents/abc.tmp".into(),
                ..FileRef::default()
            },
            file_name: "../..".into(),
        };
        assert_eq!(empty.suggested_file_name(), "abc.tmp");

        // Neither: the per-kind default, never an empty dialog name.
        let bare = MessageContent::Document {
            caption: String::new(),
            file: FileRef::default(),
            file_name: "/".into(),
        };
        assert_eq!(bare.suggested_file_name(), "document");
    }

    /// A track title is metadata, not a file name, and slashes are ordinary
    /// in one: it stays one entry, and none of the title is lost to it.
    #[test]
    fn an_audio_title_is_reduced_to_one_entry() {
        let audio = |title: &str| MessageContent::Audio {
            caption: String::new(),
            file: FileRef::default(),
            duration: 200,
            title: title.into(),
            performer: String::new(),
        };
        assert_eq!(
            audio("AC/DC - Back in Black").suggested_file_name(),
            "AC_DC - Back in Black"
        );
        // Still never a path, however the title is written.
        assert_eq!(
            audio("../../.config/autostart/x.desktop").suggested_file_name(),
            "_.._.config_autostart_x.desktop"
        );
    }

    /// A push preview is the sender's text, put straight into a desktop
    /// notification: it is filtered like every other remote string.
    #[test]
    fn a_push_preview_loses_its_invisible_formatting() {
        let item = NotificationItem::parse(
            1,
            5,
            NotificationGroupKind::Messages,
            &serde_json::json!({
                "id": 2,
                "type": {
                    "@type": "notificationTypeNewPushMessage",
                    "message_id": 3,
                    "sender_name": "Bob",
                    "content": {"@type": "pushMessageContentText", "text": " Pay\u{202E}lapyap\u{200B} "},
                },
            }),
        );
        match item.payload {
            NotificationPayload::PushMessage { summary, .. } => assert_eq!(summary, "Paylapyap"),
            other => panic!("expected a push message, got {other:?}"),
        }
    }

    /// Sticker set ids are `int64`, which arrive as strings: a set that is
    /// there must not read as removed.
    #[test]
    fn a_sticker_set_change_reads_its_int64_id() {
        for kind in [
            "chatEventStickerSetChanged",
            "chatEventCustomEmojiStickerSetChanged",
        ] {
            let removed = |new: &str| match ChatEventAction::parse(&serde_json::json!({
                "@type": kind,
                "old_sticker_set_id": "0",
                "new_sticker_set_id": new,
            })) {
                ChatEventAction::StickerSetChanged { removed }
                | ChatEventAction::CustomEmojiStickerSetChanged { removed } => removed,
                other => panic!("{kind} parsed as {other:?}"),
            };
            assert!(!removed("5704000000000000001"), "{kind}");
            assert!(removed("0"), "{kind}");
        }
    }

    /// A custom emoji reaction goes back to TDLib as the `int64` string it
    /// came as, and reads back as itself.
    #[test]
    fn a_custom_emoji_reaction_is_sent_in_tdlibs_int64_form() {
        let reaction = ReactionType::CustomEmoji(5_704_000_000_000_000_001);
        let json = reaction.to_json();
        assert_eq!(json["custom_emoji_id"], "5704000000000000001");
        assert_eq!(ReactionType::parse(&json), Some(reaction));
    }

    /// A display name or chat title is spoken next to other narration
    /// segments in a fixed order; a bidi override in one reorders what the
    /// screen reader says, and there is no second channel here to notice.
    #[test]
    fn names_and_titles_lose_their_invisible_formatting_at_the_boundary() {
        let user = User::parse(&json!({
            "id": 7,
            "first_name": "Ali\u{202E}ecila",
            "last_name": "\u{2066}Support\u{2069}",
            "phone_number": "+15550100",
        }));
        assert_eq!(user.first_name, "Aliecila");
        assert_eq!(user.last_name, "Support");

        let chat = Chat::parse(&json!({
            "id": 1,
            "title": "Team\u{200B}\u{202D}Chat",
            "type": {"@type": "chatTypeBasicGroup", "basic_group_id": 3},
        }));
        assert_eq!(chat.title, "TeamChat");
    }

    /// The exception, and the reason it is an exception: entities index into
    /// the message body's UTF-16 code units, so the store keeps it verbatim
    /// and `tg-summary` filters it where it becomes a label.
    #[test]
    fn a_message_body_keeps_every_code_unit_its_entities_index() {
        let content = MessageContent::parse(&json!({
            "@type": "messageText",
            "text": {"text": "a\u{202E}b", "entities": []},
        }));
        match content {
            MessageContent::Text(text) => assert_eq!(text.text, "a\u{202E}b"),
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn draft_round_trip() {
        let d = Draft {
            reply_to_message_id: Some(42),
            text: FormattedText::plain("hello"),
        };
        let parsed = Draft::parse(&d.to_json());
        assert_eq!(parsed, d);
    }

    #[test]
    fn reactions_parse_and_available_groups_are_deduplicated() {
        let message = Message::parse(&serde_json::json!({
            "id": 4,
            "chat_id": 2,
            "content": {"@type": "messageText", "text": {"text": "hi"}},
            "interaction_info": {"reactions": {"reactions": [
                {"type": {"@type": "reactionTypeEmoji", "emoji": "👍"},
                 "total_count": 3, "is_chosen": true}
            ]}}
        }));
        assert_eq!(
            message.reactions,
            vec![MessageReaction {
                reaction_type: ReactionType::Emoji("👍".into()),
                total_count: 3,
                is_chosen: true,
            }]
        );

        let available = parse_available_reactions(&serde_json::json!({
            "top_reactions": [
                {"type": {"@type": "reactionTypeEmoji", "emoji": "👍"}, "needs_premium": false},
                {"type": {"@type": "reactionTypeCustomEmoji", "custom_emoji_id": "99"}, "needs_premium": true}
            ],
            "recent_reactions": [
                {"type": {"@type": "reactionTypeEmoji", "emoji": "👍"}, "needs_premium": false}
            ],
            "popular_reactions": [
                {"type": {"@type": "reactionTypePaid"}, "needs_premium": false}
            ]
        }));
        assert_eq!(available.len(), 2);
        assert_eq!(available[1].reaction_type, ReactionType::CustomEmoji(99));
    }

    #[test]
    fn private_call_ready_state_preserves_media_inputs() {
        let call = Call::parse(&serde_json::json!({
            "id": 17,
            "unique_id": "9001",
            "user_id": 42,
            "is_outgoing": true,
            "is_video": true,
            "state": {
                "@type": "callStateReady",
                "protocol": {
                    "udp_p2p": true,
                    "udp_reflector": true,
                    "min_layer": 65,
                    "max_layer": 92,
                    "library_versions": ["9.0.0"]
                },
                "servers": [{
                    "id": "8",
                    "ip_address": "149.154.167.40",
                    "ipv6_address": "",
                    "port": 443,
                    "type": {
                        "@type": "callServerTypeTelegramReflector",
                        "peer_tag": "Zm9v",
                        "is_tcp": false
                    }
                }],
                "config": "{}",
                "encryption_key": "AQID",
                "emojis": ["☎️", "🐈"],
                "allow_p2p": true,
                "custom_parameters": "{}"
            }
        }));
        assert_eq!(call.id, 17);
        assert_eq!(call.unique_id, 9001);
        let CallState::Ready {
            protocol,
            servers,
            encryption_key,
            allow_p2p,
            ..
        } = call.state
        else {
            panic!("call should be ready");
        };
        assert_eq!(protocol.library_versions, vec!["9.0.0"]);
        assert_eq!(encryption_key, vec![1, 2, 3]);
        assert!(allow_p2p);
        assert!(matches!(
            &servers[0].kind,
            CallServerType::TelegramReflector { peer_tag, .. } if peer_tag == b"foo"
        ));
    }

    /// A `{:?}` of a call — in a log line, a panic message — must not carry
    /// its encryption key or its relays' credentials.
    #[test]
    fn a_call_formatted_for_a_log_carries_no_secrets() {
        let call = Call::parse(&serde_json::json!({
            "id": 17,
            "state": {
                "@type": "callStateReady",
                "servers": [
                    {
                        "id": "8",
                        "type": {
                            "@type": "callServerTypeTelegramReflector",
                            "peer_tag": "UEVFUlRBRw==",
                        }
                    },
                    {
                        "id": "9",
                        "type": {
                            "@type": "callServerTypeWebrtc",
                            "username": "relay-user",
                            "password": "TURNSECRET",
                        }
                    }
                ],
                "encryption_key": "S0VZQllURVM=",
                "emojis": ["☎️"],
            }
        }));
        let printed = format!("{call:?}");
        for secret in ["TURNSECRET", "75, 69, 89", "80, 69, 69", "☎️"] {
            assert!(!printed.contains(secret), "{secret} in {printed}");
        }
        assert!(printed.contains("relay-user"), "{printed}");
    }

    /// A value outside `int32` is malformed; wrapping it made a different
    /// id that looked real.
    #[test]
    fn an_out_of_range_int32_reads_as_none_not_as_another_id() {
        assert_eq!(parse_int32(&serde_json::json!(7)), 7);
        assert_eq!(parse_int32(&serde_json::json!(-7)), -7);
        assert_eq!(parse_int32(&serde_json::json!(4_294_967_303_i64)), 0);
        assert_eq!(parse_int32(&serde_json::json!("7")), 0);
        assert_eq!(parse_int32_or(&serde_json::Value::Null, 65), 65);
        let call = Call::parse(&serde_json::json!({"id": 4_294_967_313_i64}));
        assert_eq!(call.id, 0);
    }

    #[test]
    fn users_keep_active_usernames_and_coarse_presence() {
        let user = User::parse(&serde_json::json!({
            "id": 42,
            "first_name": "Alice",
            "last_name": "Ng",
            "usernames": {"active_usernames": ["alice", "alice_work"]},
            "status": {"@type": "userStatusRecently"},
            "type": {"@type": "userTypeRegular"}
        }));
        assert_eq!(user.usernames, vec!["alice", "alice_work"]);
        assert_eq!(user.presence, UserPresence::Recently);
        assert!(!user.is_online);
    }

    #[test]
    fn all_supported_chat_actions_are_typed() {
        assert_eq!(
            ChatActionKind::parse(&serde_json::json!({"@type": "chatActionTyping"})),
            Some(ChatActionKind::Typing)
        );
        assert_eq!(
            ChatActionKind::parse(&serde_json::json!({
                "@type": "chatActionWatchingAnimations",
                "emoji": "😀"
            })),
            Some(ChatActionKind::WatchingAnimations("😀".into()))
        );
        assert_eq!(
            ChatActionKind::parse(&serde_json::json!({"@type": "chatActionCancel"})),
            None
        );
    }

    /// One `message` as TDLib actually serializes it, with the field set the
    /// current schema emits — the parse cost is dominated by walking the
    /// whole map, so a trimmed-down object would flatter both sides equally
    /// and measure nothing useful. Written as wire text rather than built
    /// with `json!`, which is both what arrives and what keeps the macro
    /// inside its recursion limit.
    fn realistic_message_json(id: i64) -> String {
        format!(
            r#"{{"@type":"message","id":{id},
            "sender_id":{{"@type":"messageSenderUser","user_id":4242}},
            "chat_id":-1001234567890,"sending_state":null,"scheduling_state":null,
            "is_outgoing":false,"is_pinned":false,"is_from_offline":false,
            "can_be_saved":true,"has_timestamped_media":false,"is_channel_post":false,
            "contains_unread_mention":false,"contains_unread_poll_votes":false,
            "date":1700000000,"edit_date":0,"forward_info":null,"import_info":null,
            "interaction_info":null,"unread_reactions":[],"fact_check":null,
            "reply_to":null,"topic_id":null,"self_destruct_type":null,
            "self_destruct_in":0.0,"auto_delete_in":0.0,"via_bot_user_id":0,
            "sender_boost_count":0,"paid_message_star_count":0,"author_signature":"",
            "media_album_id":"0","effect_id":"0","restriction_info":null,
            "content":{{"@type":"messageText",
              "text":{{"@type":"formattedText",
                "text":"Rolling the deploy out to the rest of the fleet now, shout if anything looks wrong on your side",
                "entities":[{{"@type":"textEntity","offset":0,"length":7,
                  "type":{{"@type":"textEntityTypeBold"}}}}]}},
              "link_preview":null,"link_preview_options":null}},
            "reply_markup":null}}"#
        )
    }

    /// The same message, as serde would deserialize it directly.
    ///
    /// Only the fields this client keeps, which is the shape a derived
    /// `types.rs` would have. `@type`-tagged unions become internally tagged
    /// enums, because that is what the TDLib schema is.
    // The point of the struct is what serde has to *do* to fill it, not what
    // the benchmark then reads back out of it.
    #[allow(dead_code)]
    #[derive(serde::Deserialize)]
    struct SerdeMessage {
        id: i64,
        chat_id: i64,
        #[serde(default)]
        sender_id: Option<SerdeSender>,
        date: i64,
        edit_date: i64,
        is_outgoing: bool,
        is_pinned: bool,
        is_channel_post: bool,
        content: SerdeContent,
    }

    #[allow(dead_code)]
    #[derive(serde::Deserialize)]
    #[serde(tag = "@type")]
    enum SerdeSender {
        #[serde(rename = "messageSenderUser")]
        User { user_id: i64 },
        #[serde(rename = "messageSenderChat")]
        Chat { chat_id: i64 },
    }

    #[allow(dead_code)]
    #[derive(serde::Deserialize)]
    #[serde(tag = "@type")]
    enum SerdeContent {
        #[serde(rename = "messageText")]
        Text { text: SerdeFormattedText },
        #[serde(other)]
        Other,
    }

    #[allow(dead_code)]
    #[derive(serde::Deserialize)]
    struct SerdeFormattedText {
        text: String,
        entities: serde_json::Value,
    }

    #[test]
    #[ignore = "measurement: hand-written parse over a Value DOM versus serde derive"]
    fn measure_message_parse_shapes() {
        use std::time::Instant;
        const PAGE: i64 = 100;
        const PAGES: u32 = 400;

        // A `getChatHistory` reply: one page of messages.
        let page: Vec<String> = (0..PAGE).map(realistic_message_json).collect();
        let bytes = format!("[{}]", page.join(",")).into_bytes();
        eprintln!("page of {PAGE} messages: {} bytes", bytes.len());

        let started = Instant::now();
        let mut sink = 0i64;
        for _ in 0..PAGES {
            let value: serde_json::Value = serde_json::from_slice(&bytes).expect("DOM");
            for item in value.as_array().expect("array") {
                sink = sink.wrapping_add(Message::parse(item).id);
            }
        }
        let dom_then_parse = started.elapsed();

        let started = Instant::now();
        for _ in 0..PAGES {
            let messages: Vec<SerdeMessage> = serde_json::from_slice(&bytes).expect("derived");
            for message in &messages {
                sink = sink.wrapping_add(message.id);
            }
        }
        let derived = started.elapsed();

        assert!(sink != 0);
        let pages = f64::from(PAGES);
        eprintln!(
            "Value DOM + Message::parse: {dom_then_parse:?} total, {:?} per page",
            dom_then_parse.div_f64(pages)
        );
        eprintln!(
            "serde derive straight from bytes: {derived:?} total, {:?} per page",
            derived.div_f64(pages)
        );
    }
}

// ---------------------------------------------------------------------------
// Chat event log (recent actions)
// ---------------------------------------------------------------------------

/// One entry of a group's or channel's event log (TDLib `chatEvent`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChatEvent {
    pub id: i64,
    /// Unix time the action happened.
    pub date: i64,
    /// Who did it.
    pub member_id: Option<MessageSender>,
    pub action: ChatEventAction,
}

impl ChatEvent {
    pub fn parse(v: &Value) -> ChatEvent {
        ChatEvent {
            // `chatEvent.id` is an int64, which TDLib's JSON interface
            // encodes as a *string*. Reading it as a number leaves every
            // event with id 0, and the log's cursor then asks for the newest
            // page for ever.
            id: parse_int64(&v["id"]),
            date: v["date"].as_i64().unwrap_or(0),
            member_id: MessageSender::parse(&v["member_id"]),
            action: ChatEventAction::parse(&v["action"]),
        }
    }
}

/// What happened, in the shape the narration needs.
///
/// This is a **deliberate narrowing** of TDLib's `ChatEventAction`, which has
/// fifty-three variants carrying whole `chatBackground`, `emojiStatus`,
/// `chatLocation` and `chatInviteLink` objects. What an event log is *for*
/// here is one readable sentence per line, so each variant keeps exactly what
/// its sentence says and nothing else — a background this client cannot draw
/// contributes "changed the background" whether the object is carried or not.
/// The two places that would be a loss are handled: the message-carrying
/// events keep their whole `Message` so the row can read the message, and an
/// unrecognised action keeps its `@type` rather than being dropped, so a
/// newer TDLib still produces a line instead of a hole in the log.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEventAction {
    MessageEdited {
        old: Box<Message>,
        new: Box<Message>,
    },
    MessageDeleted {
        message: Box<Message>,
        /// The one flag that turns a log line into an action: it is the sole
        /// entry point for `reportSupergroupAntiSpamFalsePositive`.
        can_report_anti_spam_false_positive: bool,
    },
    MessagePinned {
        message: Box<Message>,
    },
    MessageUnpinned {
        message: Box<Message>,
    },
    PollStopped {
        message: Box<Message>,
    },
    MemberJoined,
    MemberJoinedByInviteLink {
        link_name: String,
    },
    MemberJoinedByRequest {
        approver_user_id: UserId,
    },
    MemberInvited {
        user_id: UserId,
        status: ChatMemberStatus,
    },
    MemberLeft,
    MemberPromoted {
        user_id: UserId,
        old_status: ChatMemberStatus,
        new_status: ChatMemberStatus,
    },
    MemberRestricted {
        member_id: Option<MessageSender>,
        old_status: ChatMemberStatus,
        new_status: ChatMemberStatus,
    },
    MemberTagChanged {
        user_id: UserId,
        old_tag: String,
        new_tag: String,
    },
    MemberSubscriptionExtended {
        user_id: UserId,
    },
    TitleChanged {
        old_title: String,
        new_title: String,
    },
    DescriptionChanged {
        old_description: String,
        new_description: String,
    },
    UsernameChanged {
        old_username: String,
        new_username: String,
    },
    ActiveUsernamesChanged {
        old_usernames: Vec<String>,
        new_usernames: Vec<String>,
    },
    PhotoChanged {
        removed: bool,
    },
    PermissionsChanged {
        old_permissions: ChatPermissions,
        new_permissions: ChatPermissions,
    },
    MessageAutoDeleteTimeChanged {
        old_seconds: i64,
        new_seconds: i64,
    },
    SlowModeDelayChanged {
        old_seconds: i64,
        new_seconds: i64,
    },
    LinkedChatChanged {
        old_chat_id: ChatId,
        new_chat_id: ChatId,
    },
    StickerSetChanged {
        removed: bool,
    },
    CustomEmojiStickerSetChanged {
        removed: bool,
    },
    AvailableReactionsChanged,
    BackgroundChanged,
    EmojiStatusChanged,
    LocationChanged,
    AccentColorChanged,
    ProfileAccentColorChanged,
    HasProtectedContentToggled(bool),
    InvitesToggled(bool),
    IsAllHistoryAvailableToggled(bool),
    HasAggressiveAntiSpamEnabledToggled(bool),
    SignMessagesToggled(bool),
    ShowMessageSenderToggled(bool),
    AutomaticTranslationToggled(bool),
    InviteLinkEdited {
        link_name: String,
    },
    InviteLinkRevoked {
        link_name: String,
    },
    InviteLinkDeleted {
        link_name: String,
    },
    VideoChatCreated,
    VideoChatEnded,
    VideoChatMuteNewParticipantsToggled(bool),
    VideoChatParticipantIsMutedToggled {
        participant_id: Option<MessageSender>,
        is_muted: bool,
    },
    VideoChatParticipantVolumeLevelChanged {
        participant_id: Option<MessageSender>,
        /// Hundredths of a per cent (1–20000), as TDLib reports it.
        volume_level: i64,
    },
    IsForumToggled(bool),
    ForumTopicCreated {
        name: String,
    },
    ForumTopicEdited {
        old_name: String,
        new_name: String,
    },
    ForumTopicToggleIsClosed {
        name: String,
        is_closed: bool,
    },
    ForumTopicToggleIsHidden {
        name: String,
        is_hidden: bool,
    },
    ForumTopicDeleted {
        name: String,
    },
    ForumTopicPinned {
        name: String,
        /// TDLib sends `new_topic_info` for a pin and leaves it null for an
        /// unpin, naming the old topic instead. Without this the log said
        /// "pinned" for both, with an empty name on the unpin.
        pinned: bool,
    },
    /// An action this build of TDLib produced and this client does not model.
    /// Kept rather than dropped so the log has no silent holes.
    Unsupported(String),
}

impl ChatEventAction {
    pub fn parse(v: &Value) -> ChatEventAction {
        let type_name = v["@type"].as_str().unwrap_or("");
        let message = |key: &str| Box::new(Message::parse(&v[key]));
        let text = |key: &str| spoken(&v[key]);
        let flag = |key: &str| v[key].as_bool().unwrap_or(false);
        let number = |key: &str| v[key].as_i64().unwrap_or(0);
        let link_name = |key: &str| invite_link_name(&v[key]);
        let topic_name = |key: &str| spoken(&v[key]["name"]);
        let usernames = |key: &str| parse_string_list(&v[key]);
        match type_name {
            "chatEventMessageEdited" => ChatEventAction::MessageEdited {
                old: message("old_message"),
                new: message("new_message"),
            },
            "chatEventMessageDeleted" => ChatEventAction::MessageDeleted {
                message: message("message"),
                can_report_anti_spam_false_positive: flag("can_report_anti_spam_false_positive"),
            },
            "chatEventMessagePinned" => ChatEventAction::MessagePinned {
                message: message("message"),
            },
            "chatEventMessageUnpinned" => ChatEventAction::MessageUnpinned {
                message: message("message"),
            },
            "chatEventPollStopped" => ChatEventAction::PollStopped {
                message: message("message"),
            },
            "chatEventMemberJoined" => ChatEventAction::MemberJoined,
            "chatEventMemberJoinedByInviteLink" => ChatEventAction::MemberJoinedByInviteLink {
                link_name: link_name("invite_link"),
            },
            "chatEventMemberJoinedByRequest" => ChatEventAction::MemberJoinedByRequest {
                approver_user_id: number("approver_user_id"),
            },
            "chatEventMemberInvited" => ChatEventAction::MemberInvited {
                user_id: number("user_id"),
                status: ChatMemberStatus::parse(&v["status"]),
            },
            "chatEventMemberLeft" => ChatEventAction::MemberLeft,
            "chatEventMemberPromoted" => ChatEventAction::MemberPromoted {
                user_id: number("user_id"),
                old_status: ChatMemberStatus::parse(&v["old_status"]),
                new_status: ChatMemberStatus::parse(&v["new_status"]),
            },
            "chatEventMemberRestricted" => ChatEventAction::MemberRestricted {
                member_id: MessageSender::parse(&v["member_id"]),
                old_status: ChatMemberStatus::parse(&v["old_status"]),
                new_status: ChatMemberStatus::parse(&v["new_status"]),
            },
            "chatEventMemberTagChanged" => ChatEventAction::MemberTagChanged {
                user_id: number("user_id"),
                old_tag: text("old_tag"),
                new_tag: text("new_tag"),
            },
            "chatEventMemberSubscriptionExtended" => ChatEventAction::MemberSubscriptionExtended {
                user_id: number("user_id"),
            },
            "chatEventTitleChanged" => ChatEventAction::TitleChanged {
                old_title: text("old_title"),
                new_title: text("new_title"),
            },
            "chatEventDescriptionChanged" => ChatEventAction::DescriptionChanged {
                old_description: text("old_description"),
                new_description: text("new_description"),
            },
            "chatEventUsernameChanged" => ChatEventAction::UsernameChanged {
                old_username: text("old_username"),
                new_username: text("new_username"),
            },
            "chatEventActiveUsernamesChanged" => ChatEventAction::ActiveUsernamesChanged {
                old_usernames: usernames("old_usernames"),
                new_usernames: usernames("new_usernames"),
            },
            "chatEventPhotoChanged" => ChatEventAction::PhotoChanged {
                // TDLib sends a null photo when it was removed.
                removed: !v["new_photo"].is_object(),
            },
            "chatEventPermissionsChanged" => ChatEventAction::PermissionsChanged {
                old_permissions: ChatPermissions::parse(&v["old_permissions"]),
                new_permissions: ChatPermissions::parse(&v["new_permissions"]),
            },
            "chatEventMessageAutoDeleteTimeChanged" => {
                ChatEventAction::MessageAutoDeleteTimeChanged {
                    old_seconds: number("old_message_auto_delete_time"),
                    new_seconds: number("new_message_auto_delete_time"),
                }
            }
            "chatEventSlowModeDelayChanged" => ChatEventAction::SlowModeDelayChanged {
                old_seconds: number("old_slow_mode_delay"),
                new_seconds: number("new_slow_mode_delay"),
            },
            "chatEventLinkedChatChanged" => ChatEventAction::LinkedChatChanged {
                old_chat_id: number("old_linked_chat_id"),
                new_chat_id: number("new_linked_chat_id"),
            },
            // Sticker set ids are `int64`, which TDLib's JSON writes as a
            // string: `number` would read every one as 0, "removed".
            "chatEventStickerSetChanged" => ChatEventAction::StickerSetChanged {
                removed: parse_int64(&v["new_sticker_set_id"]) == 0,
            },
            "chatEventCustomEmojiStickerSetChanged" => {
                ChatEventAction::CustomEmojiStickerSetChanged {
                    removed: parse_int64(&v["new_sticker_set_id"]) == 0,
                }
            }
            "chatEventAvailableReactionsChanged" => ChatEventAction::AvailableReactionsChanged,
            "chatEventBackgroundChanged" => ChatEventAction::BackgroundChanged,
            "chatEventEmojiStatusChanged" => ChatEventAction::EmojiStatusChanged,
            "chatEventLocationChanged" => ChatEventAction::LocationChanged,
            "chatEventAccentColorChanged" => ChatEventAction::AccentColorChanged,
            "chatEventProfileAccentColorChanged" => ChatEventAction::ProfileAccentColorChanged,
            "chatEventHasProtectedContentToggled" => {
                ChatEventAction::HasProtectedContentToggled(flag("has_protected_content"))
            }
            "chatEventInvitesToggled" => ChatEventAction::InvitesToggled(flag("can_invite_users")),
            "chatEventIsAllHistoryAvailableToggled" => {
                ChatEventAction::IsAllHistoryAvailableToggled(flag("is_all_history_available"))
            }
            "chatEventHasAggressiveAntiSpamEnabledToggled" => {
                ChatEventAction::HasAggressiveAntiSpamEnabledToggled(flag(
                    "has_aggressive_anti_spam_enabled",
                ))
            }
            "chatEventSignMessagesToggled" => {
                ChatEventAction::SignMessagesToggled(flag("sign_messages"))
            }
            "chatEventShowMessageSenderToggled" => {
                ChatEventAction::ShowMessageSenderToggled(flag("show_message_sender"))
            }
            "chatEventAutomaticTranslationToggled" => {
                ChatEventAction::AutomaticTranslationToggled(flag("has_automatic_translation"))
            }
            "chatEventInviteLinkEdited" => ChatEventAction::InviteLinkEdited {
                link_name: link_name("new_invite_link"),
            },
            "chatEventInviteLinkRevoked" => ChatEventAction::InviteLinkRevoked {
                link_name: link_name("invite_link"),
            },
            "chatEventInviteLinkDeleted" => ChatEventAction::InviteLinkDeleted {
                link_name: link_name("invite_link"),
            },
            "chatEventVideoChatCreated" => ChatEventAction::VideoChatCreated,
            "chatEventVideoChatEnded" => ChatEventAction::VideoChatEnded,
            "chatEventVideoChatMuteNewParticipantsToggled" => {
                ChatEventAction::VideoChatMuteNewParticipantsToggled(flag("mute_new_participants"))
            }
            "chatEventVideoChatParticipantIsMutedToggled" => {
                ChatEventAction::VideoChatParticipantIsMutedToggled {
                    participant_id: MessageSender::parse(&v["participant_id"]),
                    is_muted: flag("is_muted"),
                }
            }
            "chatEventVideoChatParticipantVolumeLevelChanged" => {
                ChatEventAction::VideoChatParticipantVolumeLevelChanged {
                    participant_id: MessageSender::parse(&v["participant_id"]),
                    volume_level: number("volume_level"),
                }
            }
            "chatEventIsForumToggled" => ChatEventAction::IsForumToggled(flag("is_forum")),
            "chatEventForumTopicCreated" => ChatEventAction::ForumTopicCreated {
                name: topic_name("topic_info"),
            },
            "chatEventForumTopicEdited" => ChatEventAction::ForumTopicEdited {
                old_name: topic_name("old_topic_info"),
                new_name: topic_name("new_topic_info"),
            },
            "chatEventForumTopicToggleIsClosed" => ChatEventAction::ForumTopicToggleIsClosed {
                name: topic_name("topic_info"),
                is_closed: v["topic_info"]["is_closed"].as_bool().unwrap_or(false),
            },
            "chatEventForumTopicToggleIsHidden" => ChatEventAction::ForumTopicToggleIsHidden {
                name: topic_name("topic_info"),
                is_hidden: v["topic_info"]["is_hidden"].as_bool().unwrap_or(false),
            },
            "chatEventForumTopicDeleted" => ChatEventAction::ForumTopicDeleted {
                name: topic_name("topic_info"),
            },
            "chatEventForumTopicPinned" => {
                let pinned = v["new_topic_info"].is_object();
                ChatEventAction::ForumTopicPinned {
                    name: topic_name(if pinned {
                        "new_topic_info"
                    } else {
                        "old_topic_info"
                    }),
                    pinned,
                }
            }
            other => ChatEventAction::Unsupported(other.to_owned()),
        }
    }

    /// The message an event carries, for the events that carry one.
    pub fn message(&self) -> Option<&Message> {
        match self {
            ChatEventAction::MessageEdited { new, .. } => Some(new),
            ChatEventAction::MessageDeleted { message, .. }
            | ChatEventAction::MessagePinned { message }
            | ChatEventAction::MessageUnpinned { message }
            | ChatEventAction::PollStopped { message } => Some(message),
            _ => None,
        }
    }
}

/// An invite link's own name, falling back to the link itself — an unnamed
/// link is the common case and "revoked the invite link" with no way to tell
/// which one is worse than a long URL.
fn invite_link_name(v: &Value) -> String {
    let name = spoken(&v["name"]);
    if !name.trim().is_empty() {
        return name;
    }
    spoken(&v["invite_link"])
}

/// Which kinds of event the log returns. TDLib returns only the kinds whose
/// field is true, so the all-false `Default` selects *nothing*: an
/// unfiltered log is asked for with no filters object at all
/// (`getChatEventLog.filters` null, `None` in `Session::chat_event_log`),
/// never with this default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatEventLogFilters {
    pub message_edits: bool,
    pub message_deletions: bool,
    pub message_pins: bool,
    pub member_joins: bool,
    pub member_leaves: bool,
    pub member_invites: bool,
    pub member_promotions: bool,
    pub member_restrictions: bool,
    pub member_tag_changes: bool,
    pub info_changes: bool,
    pub setting_changes: bool,
    pub invite_link_changes: bool,
    pub video_chat_changes: bool,
    pub forum_changes: bool,
    pub subscription_extensions: bool,
}

impl ChatEventLogFilters {
    pub fn to_json(self) -> Value {
        json!({
            "@type": "chatEventLogFilters",
            "message_edits": self.message_edits,
            "message_deletions": self.message_deletions,
            "message_pins": self.message_pins,
            "member_joins": self.member_joins,
            "member_leaves": self.member_leaves,
            "member_invites": self.member_invites,
            "member_promotions": self.member_promotions,
            "member_restrictions": self.member_restrictions,
            "member_tag_changes": self.member_tag_changes,
            "info_changes": self.info_changes,
            "setting_changes": self.setting_changes,
            "invite_link_changes": self.invite_link_changes,
            "video_chat_changes": self.video_chat_changes,
            "forum_changes": self.forum_changes,
            "subscription_extensions": self.subscription_extensions,
        })
    }
}

// ---------------------------------------------------------------------------
// Forum topics
// ---------------------------------------------------------------------------

/// A topic's icon. The colour is one of Telegram's six; the custom emoji is
/// what a Premium account may set instead.
///
/// Neither is drawn here — this client renders text rows — but both are
/// carried because `editForumTopic` writes the custom emoji back, and a
/// value read but not written would be cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForumTopicIcon {
    pub color: i64,
    pub custom_emoji_id: i64,
}

impl ForumTopicIcon {
    pub fn parse(v: &Value) -> ForumTopicIcon {
        ForumTopicIcon {
            color: v["color"].as_i64().unwrap_or(0),
            custom_emoji_id: parse_int64(&v["custom_emoji_id"]),
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "@type": "forumTopicIcon",
            "color": self.color,
            "custom_emoji_id": self.custom_emoji_id.to_string(),
        })
    }
}

/// What a topic *is*, without any of the state that changes as it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForumTopicInfo {
    pub chat_id: ChatId,
    pub id: ForumTopicId,
    pub name: String,
    pub icon: ForumTopicIcon,
    pub creation_date: i64,
    pub creator_id: Option<MessageSender>,
    /// The chat's own General topic, which cannot be deleted or renamed away
    /// and is the one topic that can be hidden.
    pub is_general: bool,
    pub is_outgoing: bool,
    pub is_closed: bool,
    pub is_hidden: bool,
}

impl ForumTopicInfo {
    pub fn parse(v: &Value) -> ForumTopicInfo {
        ForumTopicInfo {
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            id: v["forum_topic_id"].as_i64().unwrap_or(0),
            name: spoken(&v["name"]),
            icon: ForumTopicIcon::parse(&v["icon"]),
            creation_date: v["creation_date"].as_i64().unwrap_or(0),
            creator_id: MessageSender::parse(&v["creator_id"]),
            is_general: v["is_general"].as_bool().unwrap_or(false),
            is_outgoing: v["is_outgoing"].as_bool().unwrap_or(false),
            is_closed: v["is_closed"].as_bool().unwrap_or(false),
            is_hidden: v["is_hidden"].as_bool().unwrap_or(false),
        }
    }
}

/// A topic as the list shows it: what it is, plus everything that changes.
#[derive(Debug, Clone, PartialEq)]
pub struct ForumTopic {
    pub info: ForumTopicInfo,
    pub last_message: Option<Message>,
    /// TDLib's own ordering key, descending. Pinned topics come first
    /// whatever it says, which is `topics::order`rather than a field.
    pub order: i64,
    pub is_pinned: bool,
    pub unread_count: i64,
    pub unread_mention_count: i64,
    pub unread_reaction_count: i64,
    /// Messages in the topic whose poll votes have not been read. Carried
    /// because it is part of "unread": a topic whose only unread activity is
    /// poll votes would otherwise read as empty and offer no way to clear it.
    pub unread_poll_vote_count: i64,
    pub last_read_inbox_message_id: MessageId,
    /// Whether the topic's notifications are off: its own choice, or the
    /// forum chat's when it follows the chat ([`MuteSetting`]).
    pub is_muted: bool,
    pub draft: Option<Draft>,
}

impl ForumTopic {
    /// A topic read as if its forum chat were not muted; a topic that follows
    /// the chat needs [`ForumTopic::parse_in`].
    pub fn parse(v: &Value) -> ForumTopic {
        ForumTopic::parse_in(v, false)
    }

    /// A topic of a forum chat whose own notifications are off when
    /// `forum_muted` is set. A topic left on its default follows the chat,
    /// and TDLib reports only the topic's own `mute_for` either way.
    pub fn parse_in(v: &Value, forum_muted: bool) -> ForumTopic {
        ForumTopic {
            info: ForumTopicInfo::parse(&v["info"]),
            last_message: object_field(v, "last_message").map(Message::parse),
            order: parse_int64(&v["order"]),
            is_pinned: v["is_pinned"].as_bool().unwrap_or(false),
            unread_count: v["unread_count"].as_i64().unwrap_or(0),
            unread_mention_count: v["unread_mention_count"].as_i64().unwrap_or(0),
            unread_reaction_count: v["unread_reaction_count"].as_i64().unwrap_or(0),
            unread_poll_vote_count: v["unread_poll_vote_count"].as_i64().unwrap_or(0),
            last_read_inbox_message_id: v["last_read_inbox_message_id"].as_i64().unwrap_or(0),
            is_muted: MuteSetting::parse(&v["notification_settings"]).resolve(forum_muted),
            draft: object_field(v, "draft_message").map(Draft::parse),
        }
    }

    pub fn topic(&self) -> MessageTopic {
        MessageTopic::Forum(self.info.id)
    }
}

/// One page of `getForumTopics`, with the three-part cursor TDLib pages it by.
#[derive(Debug, Clone, PartialEq)]
pub struct ForumTopicPage {
    pub total_count: i64,
    pub topics: Vec<ForumTopic>,
    pub next_offset_date: i64,
    pub next_offset_message_id: MessageId,
    pub next_offset_topic_id: ForumTopicId,
}

#[cfg(test)]
mod forum_parsing_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_event_id_survives_tdlibs_string_encoding() {
        // TDLib's JSON interface sends `int64` as a string. Reading it as a
        // number left every event with id 0, and the log's cursor then asked
        // for the newest page for ever.
        let event = ChatEvent::parse(&json!({
            "id": "7455000000000",
            "date": 10,
            "member_id": {"@type": "messageSenderUser", "user_id": 3},
            "action": {"@type": "chatEventMemberJoined"},
        }));
        assert_eq!(event.id, 7_455_000_000_000);
        // A number is still accepted, because nothing guarantees the encoding.
        assert_eq!(
            ChatEvent::parse(&json!({"id": 42, "action": {"@type": "chatEventMemberLeft"}})).id,
            42
        );
    }

    #[test]
    fn an_unpin_event_is_not_read_as_a_pin() {
        // TDLib leaves `new_topic_info` null for an unpin and names the old
        // topic instead.
        let pinned = ChatEventAction::parse(&json!({
            "@type": "chatEventForumTopicPinned",
            "new_topic_info": {"name": "Rules"},
        }));
        assert_eq!(
            pinned,
            ChatEventAction::ForumTopicPinned {
                name: "Rules".to_owned(),
                pinned: true,
            }
        );
        let unpinned = ChatEventAction::parse(&json!({
            "@type": "chatEventForumTopicPinned",
            "old_topic_info": {"name": "Rules"},
        }));
        assert_eq!(
            unpinned,
            ChatEventAction::ForumTopicPinned {
                name: "Rules".to_owned(),
                pinned: false,
            }
        );
    }

    #[test]
    fn a_forum_message_names_the_topic_it_belongs_to() {
        // Without this the conversation cannot tell one topic's messages
        // from another's, and every live message in the forum is appended to
        // whichever topic is on screen.
        let message = Message::parse(&json!({
            "id": 5,
            "chat_id": 9,
            "topic_id": {"@type": "messageTopicForum", "forum_topic_id": 12},
            "content": {"@type": "messageText", "text": {"@type": "formattedText", "text": "hi"}},
        }));
        assert_eq!(message.topic, Some(MessageTopic::Forum(12)));
        assert_eq!(message.topic.unwrap().forum_topic_id(), Some(12));
        assert_eq!(message.topic.unwrap().thread_id(), None);
    }

    #[test]
    fn the_message_source_names_the_scope_being_read() {
        // A wrong source does not fail — it marks the wrong history read.
        assert_eq!(
            MessageTopic::message_source(Some(MessageTopic::Forum(1))),
            "messageSourceForumTopicHistory"
        );
        assert_eq!(
            MessageTopic::message_source(Some(MessageTopic::Thread(1))),
            "messageSourceMessageThreadHistory"
        );
        assert_eq!(
            MessageTopic::message_source(None),
            "messageSourceChatHistory"
        );
    }

    #[test]
    fn a_topics_unread_poll_votes_are_parsed() {
        let topic = ForumTopic::parse(&json!({
            "info": {"chat_id": 1, "forum_topic_id": 2, "name": "Polls"},
            "order": "900",
            "unread_poll_vote_count": 3,
        }));
        assert_eq!(topic.unread_poll_vote_count, 3);
        // `order` is an int64 too, so it takes the same string encoding.
        assert_eq!(topic.order, 900);
    }

    /// A forward keeps the identifier of where it came from; a channel's
    /// signature is its author, kept apart from the channel.
    #[test]
    fn a_forward_origin_keeps_its_source() {
        let forwarded = |origin: Value| {
            Message::parse(&json!({
                "id": 1,
                "chat_id": 2,
                "content": {"@type": "messageText", "text": {"text": "hi"}},
                "forward_info": {"@type": "messageForwardInfo", "origin": origin},
            }))
            .forward_origin
        };
        assert_eq!(
            forwarded(json!({
                "@type": "messageOriginChannel",
                "chat_id": -1001,
                "message_id": 5,
                "author_signature": "Alice",
            })),
            Some(ForwardOrigin::Chat {
                chat_id: -1001,
                author_signature: "Alice".into()
            })
        );
        assert_eq!(
            forwarded(
                json!({"@type": "messageOriginChat", "sender_chat_id": -1002, "author_signature": ""})
            ),
            Some(ForwardOrigin::Chat {
                chat_id: -1002,
                author_signature: String::new()
            })
        );
        assert_eq!(
            forwarded(json!({"@type": "messageOriginUser", "sender_user_id": 9})),
            Some(ForwardOrigin::User(9))
        );
        assert_eq!(
            forwarded(json!({"@type": "messageOriginHiddenUser", "sender_name": "Ann"})),
            Some(ForwardOrigin::HiddenUser { name: "Ann".into() })
        );
        // A constructor this client does not know is still a forward.
        assert_eq!(
            forwarded(json!({"@type": "messageOriginSomethingNew"})),
            Some(ForwardOrigin::HiddenUser {
                name: String::new()
            })
        );
        assert_eq!(forwarded(Value::Null), None);
    }

    /// `mute_for` is the chat's or topic's own value even while it follows
    /// its default, so the default decides.
    #[test]
    fn a_mute_setting_on_its_default_follows_the_default() {
        let settings = |follows: bool, mute_for: i64| {
            json!({
                "@type": "chatNotificationSettings",
                "use_default_mute_for": follows,
                "mute_for": mute_for,
            })
        };
        assert!(MuteSetting::parse(&settings(true, 0)).resolve(true));
        assert!(!MuteSetting::parse(&settings(true, 600)).resolve(false));
        assert!(MuteSetting::parse(&settings(false, 600)).resolve(false));
        assert!(!MuteSetting::parse(&settings(false, 0)).resolve(true));

        let topic = |follows: bool| {
            json!({
                "info": {"chat_id": 1, "forum_topic_id": 2, "name": "News"},
                "notification_settings": settings(follows, 0),
            })
        };
        assert!(ForumTopic::parse_in(&topic(true), true).is_muted);
        assert!(!ForumTopic::parse_in(&topic(false), true).is_muted);
        assert!(!ForumTopic::parse_in(&topic(true), false).is_muted);
    }

    #[test]
    fn a_tabbed_forum_is_recognised_from_the_supergroup() {
        let group = Supergroup::parse(&json!({
            "id": 5,
            "is_forum": true,
            "has_forum_tabs": true,
        }));
        assert!(group.is_forum);
        assert!(group.has_forum_tabs);
    }
}

#[cfg(test)]
mod i18n_tests {
    use super::*;

    /// A service message is the predicate after its sender's name, so the
    /// chat's title sits where Turkish puts it rather than after the verb,
    /// and no case ending is ever attached to it.
    #[test]
    fn service_messages_read_in_turkish() {
        let channel =
            serde_json::json!({"@type": "messageSupergroupChatCreate", "title": "Haberler"});
        let renamed = serde_json::json!({"@type": "messageChatChangeTitle", "title": "Ekip"});
        let unknown = serde_json::json!({"@type": "messageGame"});
        tg_i18n::with_language("tr", || {
            assert_eq!(
                MessageContent::parse_in(&channel, true),
                MessageContent::Service("Haberler kanalını oluşturdu".into())
            );
            assert_eq!(
                MessageContent::parse_in(&renamed, false),
                MessageContent::Service("adı Ekip olarak değiştirdi".into())
            );
            assert!(matches!(
                MessageContent::parse(&unknown),
                MessageContent::Other { kind, .. } if kind == "Oyun"
            ));
            assert_eq!(MediaKind::Voice.open_label(), "Sesli mesajı oynat");
        });
        assert_eq!(
            MessageContent::parse_in(&renamed, false),
            MessageContent::Service("changed the name to Ekip".into())
        );
    }

    /// A topic's name is `name` in the schema, not `title`.
    #[test]
    fn a_new_or_renamed_topic_is_named() {
        let created = serde_json::json!({
            "@type": "messageForumTopicCreated",
            "name": "Releases",
            "is_name_implicit": false,
            "icon": {},
        });
        let renamed = serde_json::json!({
            "@type": "messageForumTopicEdited",
            "name": "Builds",
            "edit_icon_custom_emoji_id": false,
            "icon_custom_emoji_id": "0",
        });
        let icon_only = serde_json::json!({
            "@type": "messageForumTopicEdited",
            "name": "",
            "edit_icon_custom_emoji_id": true,
            "icon_custom_emoji_id": "5",
        });
        assert_eq!(
            MessageContent::parse(&created),
            MessageContent::Service("created the topic Releases".into())
        );
        assert_eq!(
            MessageContent::parse(&renamed),
            MessageContent::Service("renamed the topic to Builds".into())
        );
        assert_eq!(
            MessageContent::parse(&icon_only),
            MessageContent::Service("edited the topic".into())
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                MessageContent::parse(&created),
                MessageContent::Service("Releases konusunu oluşturdu".into())
            );
            assert_eq!(
                MessageContent::parse(&renamed),
                MessageContent::Service("konunun adını Builds olarak değiştirdi".into())
            );
        });
    }

    /// The delivery channel completes "Enter the code sent via …"; product
    /// names stay as they are in every language.
    #[test]
    fn a_code_channel_is_named_in_the_readers_language() {
        let state = |kind: &str| {
            serde_json::json!({
                "@type": "authorizationStateWaitCode",
                "code_info": {"phone_number": "+90", "type": {"@type": kind, "length": 5}}
            })
        };
        let via = |kind: &str| match AuthState::parse(&state(kind)) {
            AuthState::WaitCode(info) => info.via,
            other => panic!("not a code state: {other:?}"),
        };
        tg_i18n::with_language("tr", || {
            assert_eq!(via("authenticationCodeTypeCall"), "telefon araması");
            assert_eq!(via("authenticationCodeTypeSms"), "SMS");
        });
        assert_eq!(via("authenticationCodeTypeCall"), "phone call");
    }
}
