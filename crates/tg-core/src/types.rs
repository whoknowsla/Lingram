//! Hand-typed domain subset of TDLib objects (ADR-1 option 2).
//!
//! Parsed from `serde_json::Value` with tolerant accessors: unknown
//! constructors degrade to explicit `Unsupported`/`Other` variants instead of
//! failing the update stream. int64-typed TDLib fields arrive as JSON strings
//! (`order`, `media_album_id`) and are parsed here.

use serde_json::Value;

pub type ChatId = i64;
pub type MessageId = i64;
pub type UserId = i64;
pub type FileId = i32;

fn i64_field(v: &Value, key: &str) -> i64 {
    match &v[key] {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Authorization
// ---------------------------------------------------------------------------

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
    WaitEmailAddress,
    WaitEmailCode,
    WaitPassword {
        hint: String,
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

#[derive(Debug, Clone, PartialEq)]
pub struct CodeInfo {
    /// Code length (0 = unknown).
    pub length: i64,
    /// Human description of the delivery channel ("Telegram", "SMS"…).
    pub via: &'static str,
}

impl AuthState {
    pub fn parse(state: &Value) -> AuthState {
        match state["@type"].as_str().unwrap_or("") {
            "authorizationStateWaitTdlibParameters" => AuthState::WaitTdlibParameters,
            "authorizationStateWaitPhoneNumber" => AuthState::WaitPhoneNumber,
            "authorizationStateWaitCode" => {
                let ty = &state["code_info"]["type"];
                let via = match ty["@type"].as_str().unwrap_or("") {
                    "authenticationCodeTypeTelegramMessage" => "Telegram",
                    "authenticationCodeTypeSms"
                    | "authenticationCodeTypeSmsWord"
                    | "authenticationCodeTypeSmsPhrase" => "SMS",
                    "authenticationCodeTypeCall" => "phone call",
                    "authenticationCodeTypeFlashCall" => "flash call",
                    "authenticationCodeTypeMissedCall" => "missed call",
                    "authenticationCodeTypeFragment" => "Fragment",
                    "authenticationCodeTypeFirebaseAndroid"
                    | "authenticationCodeTypeFirebaseIos" => "app",
                    _ => "message",
                };
                AuthState::WaitCode(CodeInfo {
                    length: ty["length"].as_i64().unwrap_or(0),
                    via,
                })
            }
            "authorizationStateWaitOtherDeviceConfirmation" => {
                AuthState::WaitOtherDeviceConfirmation {
                    link: state["link"].as_str().unwrap_or("").to_owned(),
                }
            }
            "authorizationStateWaitEmailAddress" => AuthState::WaitEmailAddress,
            "authorizationStateWaitEmailCode" => AuthState::WaitEmailCode,
            "authorizationStateWaitPassword" => AuthState::WaitPassword {
                hint: state["password_hint"].as_str().unwrap_or("").to_owned(),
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
            order: i64_field(v, "order"),
            is_pinned: v["is_pinned"].as_bool().unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChatKind {
    Private { user_id: UserId },
    BasicGroup,
    Supergroup { is_channel: bool },
    Secret { user_id: UserId },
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
            },
            _ => ChatKind::Private {
                user_id: v["user_id"].as_i64().unwrap_or(0),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub id: ChatId,
    pub kind: ChatKind,
    pub title: String,
    pub positions: Vec<ChatPosition>,
    pub last_message: Option<Message>,
    pub draft: Option<Draft>,
    pub unread_count: i64,
    pub unread_mention_count: i64,
    pub unread_reaction_count: i64,
    pub last_read_inbox_message_id: MessageId,
    pub last_read_outbox_message_id: MessageId,
    pub is_marked_as_unread: bool,
    /// `notification_settings.mute_for > 0`.
    pub is_muted: bool,
}

impl Chat {
    pub fn parse(v: &Value) -> Chat {
        Chat {
            id: v["id"].as_i64().unwrap_or(0),
            kind: ChatKind::parse(&v["type"]),
            title: v["title"].as_str().unwrap_or("").to_owned(),
            positions: v["positions"]
                .as_array()
                .map(|a| a.iter().map(ChatPosition::parse).collect())
                .unwrap_or_default(),
            last_message: v
                .get("last_message")
                .filter(|m| m.is_object())
                .map(Message::parse),
            draft: v
                .get("draft_message")
                .filter(|d| d.is_object())
                .map(Draft::parse),
            unread_count: v["unread_count"].as_i64().unwrap_or(0),
            unread_mention_count: v["unread_mention_count"].as_i64().unwrap_or(0),
            unread_reaction_count: v["unread_reaction_count"].as_i64().unwrap_or(0),
            last_read_inbox_message_id: v["last_read_inbox_message_id"].as_i64().unwrap_or(0),
            last_read_outbox_message_id: v["last_read_outbox_message_id"].as_i64().unwrap_or(0),
            is_marked_as_unread: v["is_marked_as_unread"].as_bool().unwrap_or(false),
            is_muted: v["notification_settings"]["mute_for"].as_i64().unwrap_or(0) > 0,
        }
    }

    pub fn position_in(&self, list: ChatListKey) -> Option<&ChatPosition> {
        self.positions.iter().find(|p| p.list == list)
    }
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

#[derive(Debug, Clone)]
pub struct User {
    pub id: UserId,
    pub first_name: String,
    pub last_name: String,
    pub phone_number: String,
    pub kind: UserKind,
    pub is_online: bool,
}

impl User {
    pub fn parse(v: &Value) -> User {
        User {
            id: v["id"].as_i64().unwrap_or(0),
            first_name: v["first_name"].as_str().unwrap_or("").to_owned(),
            last_name: v["last_name"].as_str().unwrap_or("").to_owned(),
            phone_number: v["phone_number"].as_str().unwrap_or("").to_owned(),
            kind: match v["type"]["@type"].as_str().unwrap_or("") {
                "userTypeBot" => UserKind::Bot,
                "userTypeDeleted" => UserKind::Deleted,
                _ => UserKind::Regular,
            },
            is_online: v["status"]["@type"] == "userStatusOnline",
        }
    }

    pub fn full_name(&self) -> String {
        if self.last_name.is_empty() {
            self.first_name.clone()
        } else {
            format!("{} {}", self.first_name, self.last_name)
        }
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

/// A TDLib file as the UI needs it. Files are identified by `id`; the local
/// path is only meaningful once `is_downloading_completed` is set, and even
/// then must be re-verified before use (`subsystem-media-files.md`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileRef {
    pub id: FileId,
    /// Known size, or 0 while unknown (then `expected_size` is the estimate).
    pub size: i64,
    pub expected_size: i64,
    pub local_path: String,
    pub is_downloading_completed: bool,
    pub downloaded_size: i64,
}

impl FileRef {
    pub fn parse(v: &Value) -> FileRef {
        FileRef {
            id: v["id"].as_i64().unwrap_or(0) as FileId,
            size: i64_field(v, "size"),
            expected_size: i64_field(v, "expected_size"),
            local_path: v["local"]["path"].as_str().unwrap_or("").to_owned(),
            is_downloading_completed: v["local"]["is_downloading_completed"]
                .as_bool()
                .unwrap_or(false),
            downloaded_size: i64_field(&v["local"], "downloaded_size"),
        }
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
    pub fn open_label(self) -> &'static str {
        match self {
            MediaKind::Photo => "Open photo",
            MediaKind::Video => "Play video",
            MediaKind::Animation => "Play GIF",
            MediaKind::Audio => "Play music",
            MediaKind::Voice => "Play voice message",
            MediaKind::VideoNote => "Play round message",
            MediaKind::Document => "Open document",
        }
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

impl MessageContent {
    pub fn parse(v: &Value) -> MessageContent {
        let type_name = v["@type"].as_str().unwrap_or("");
        let caption = || v["caption"]["text"].as_str().unwrap_or("").to_owned();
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
                file_name: v["video"]["file_name"].as_str().unwrap_or("").to_owned(),
            },
            "messageAnimation" => MessageContent::Animation {
                caption: caption(),
                file: FileRef::parse(&v["animation"]["animation"]),
                duration: v["animation"]["duration"].as_i64().unwrap_or(0),
            },
            "messageAudio" => {
                let audio = &v["audio"];
                let title = audio["title"].as_str().unwrap_or("");
                let file_name = audio["file_name"].as_str().unwrap_or("");
                MessageContent::Audio {
                    caption: caption(),
                    file: FileRef::parse(&audio["audio"]),
                    duration: audio["duration"].as_i64().unwrap_or(0),
                    title: if title.is_empty() { file_name } else { title }.to_owned(),
                    performer: audio["performer"].as_str().unwrap_or("").to_owned(),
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
                is_listened: v["is_listened"].as_bool().unwrap_or(false),
            },
            "messageDocument" => MessageContent::Document {
                caption: caption(),
                file: FileRef::parse(&v["document"]["document"]),
                file_name: v["document"]["file_name"].as_str().unwrap_or("").to_owned(),
            },
            "messageSticker" => MessageContent::Sticker {
                emoji: v["sticker"]["emoji"].as_str().unwrap_or("").to_owned(),
            },
            "messageUnsupported" => MessageContent::Unsupported,
            _ if is_service_content(type_name) => MessageContent::Service(service_text(v)),
            other => MessageContent::Other {
                kind: content_kind_label(other).to_owned(),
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

    /// Name to propose when saving the media to disk.
    pub fn suggested_file_name(&self) -> String {
        let named = match self {
            MessageContent::Video { file_name, .. }
            | MessageContent::Document { file_name, .. } => file_name.as_str(),
            MessageContent::Audio { title, .. } => title.as_str(),
            _ => "",
        };
        if !named.is_empty() {
            return named.to_owned();
        }
        // Fall back to whatever TDLib named the cached file.
        if let Some((kind, file)) = self.media() {
            if let Some(name) = std::path::Path::new(&file.local_path)
                .file_name()
                .and_then(|n| n.to_str())
            {
                if !name.is_empty() {
                    return name.to_owned();
                }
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

/// Human text for service events, the counterpart of Unigram's
/// `MessageService.GetText`. Rendered from the constructor plus the few
/// fields that carry meaning; the sender prefix is added by the narration
/// layer, so these read as "Ramazan joined the group".
fn service_text(v: &Value) -> String {
    let title = v["title"].as_str().unwrap_or("");
    match v["@type"].as_str().unwrap_or("") {
        "messageChatAddMembers" => "added a member".to_owned(),
        "messageChatDeleteMember" => "removed a member".to_owned(),
        "messageChatJoinByLink" => "joined the group via invite link".to_owned(),
        "messageChatJoinByRequest" => "joined the group".to_owned(),
        "messageChatChangeTitle" => {
            if title.is_empty() {
                "changed the name".to_owned()
            } else {
                format!("changed the name to {title}")
            }
        }
        "messageChatChangePhoto" => "changed the photo".to_owned(),
        "messageChatDeletePhoto" => "removed the photo".to_owned(),
        "messageChatSetTheme" => "changed the theme".to_owned(),
        "messageChatSetMessageAutoDeleteTime" => "changed the auto-delete timer".to_owned(),
        "messageChatUpgradeTo" | "messageChatUpgradeFrom" => {
            "upgraded the group to a supergroup".to_owned()
        }
        "messageBasicGroupChatCreate" | "messageSupergroupChatCreate" => {
            if title.is_empty() {
                "created the group".to_owned()
            } else {
                format!("created the group {title}")
            }
        }
        "messagePinMessage" => "pinned a message".to_owned(),
        "messageContactRegistered" => "joined Telegram".to_owned(),
        "messageVideoChatStarted" => "started a video chat".to_owned(),
        "messageVideoChatEnded" => "ended the video chat".to_owned(),
        "messageVideoChatScheduled" => "scheduled a video chat".to_owned(),
        "messageForumTopicCreated" => {
            if title.is_empty() {
                "created a topic".to_owned()
            } else {
                format!("created the topic {title}")
            }
        }
        "messageForumTopicEdited" => "edited the topic".to_owned(),
        "messageForumTopicIsClosedToggled" => "changed the topic status".to_owned(),
        "messageForumTopicIsHiddenToggled" => "changed the topic visibility".to_owned(),
        "messageScreenshotTaken" => "took a screenshot".to_owned(),
        "messageExpiredPhoto" => "Photo expired".to_owned(),
        "messageExpiredVideo" => "Video expired".to_owned(),
        // TDLib pre-renders this one for the client.
        "messageCustomServiceAction" => v["text"].as_str().unwrap_or("").to_owned(),
        other => other.to_owned(),
    }
}

/// Human labels for non-text content, mirroring Unigram's
/// `Automation.GetSummary` families (subset; the rest fall back to the
/// constructor name).
fn content_kind_label(type_name: &str) -> &str {
    match type_name {
        "messagePhoto" => "Photo",
        "messageVideo" => "Video",
        "messageVoiceNote" => "Voice message",
        "messageVideoNote" => "Round message",
        "messageAudio" => "Music",
        "messageDocument" => "Document",
        "messageSticker" => "Sticker",
        "messageAnimation" => "GIF",
        "messagePoll" => "Poll",
        "messageContact" => "Contact",
        "messageLocation" => "Location",
        "messageVenue" => "Venue",
        "messageGame" => "Game",
        "messageInvoice" => "Invoice",
        "messageDice" => "Dice",
        "messageAnimatedEmoji" => "Emoji",
        "messageStory" => "Story",
        "messageCall" => "Call",
        "messagePaidMedia" => "Paid media",
        "messageGiveaway" => "Giveaway",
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
                "Service message"
            } else {
                "Attachment"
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
pub struct Message {
    pub id: MessageId,
    pub chat_id: ChatId,
    pub sender_user_id: Option<UserId>,
    pub sender_chat_id: Option<ChatId>,
    pub date: i64,
    pub edit_date: i64,
    pub is_outgoing: bool,
    pub is_channel_post: bool,
    pub is_pinned: bool,
    pub reply_to: Option<ReplyTo>,
    pub sending_state: SendingState,
    pub content: MessageContent,
    pub is_service: bool,
    /// Full service text is derivable only from the raw content; keep the
    /// constructor name for the summary layer.
    pub content_type: String,
    pub forward_origin: Option<String>,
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
            quote_text: v["reply_to"]["quote"]["text"]["text"]
                .as_str()
                .unwrap_or("")
                .to_owned(),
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
        let forward_origin = forward_origin_label(&v["forward_info"]["origin"]);
        Message {
            id: v["id"].as_i64().unwrap_or(0),
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            sender_user_id,
            sender_chat_id,
            date: v["date"].as_i64().unwrap_or(0),
            edit_date: v["edit_date"].as_i64().unwrap_or(0),
            is_outgoing: v["is_outgoing"].as_bool().unwrap_or(false),
            is_channel_post: v["is_channel_post"].as_bool().unwrap_or(false),
            is_pinned: v["is_pinned"].as_bool().unwrap_or(false),
            reply_to,
            sending_state,
            content: MessageContent::parse(&v["content"]),
            is_service: is_service_content(&content_type),
            content_type,
            forward_origin,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.content {
            MessageContent::Text(t) => Some(&t.text),
            _ => None,
        }
    }
}

fn forward_origin_label(origin: &Value) -> Option<String> {
    match origin["@type"].as_str()? {
        "messageOriginUser" => Some(String::new()), // resolved via store (user name)
        "messageOriginChat" | "messageOriginChannel" => {
            let sig = origin["author_signature"].as_str().unwrap_or("");
            if sig.is_empty() {
                Some(String::new())
            } else {
                Some(sig.to_owned())
            }
        }
        "messageOriginHiddenUser" => Some(origin["sender_name"].as_str().unwrap_or("").to_owned()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Drafts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub reply_to_message_id: Option<MessageId>,
    pub text: FormattedText,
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
/// demand — never hardcode business rules (design-lessons.md).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MessageProperties {
    pub can_be_edited: bool,
    pub can_be_deleted_only_for_self: bool,
    pub can_be_deleted_for_all_users: bool,
    pub can_be_replied: bool,
    pub can_be_forwarded: bool,
    pub can_be_pinned: bool,
    pub can_be_saved: bool,
    pub can_get_link: bool,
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
        }
    }

    pub fn can_be_deleted(&self) -> bool {
        self.can_be_deleted_only_for_self || self.can_be_deleted_for_all_users
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                "type": {"@type": "authenticationCodeTypeTelegramMessage", "length": 5}
            }
        });
        assert_eq!(
            AuthState::parse(&v),
            AuthState::WaitCode(CodeInfo {
                length: 5,
                via: "Telegram"
            })
        );
    }

    #[test]
    fn unknown_auth_state_is_tolerated() {
        let v = serde_json::json!({"@type": "authorizationStateFuture"});
        assert!(matches!(AuthState::parse(&v), AuthState::Unknown(_)));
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

    #[test]
    fn message_content_fallbacks() {
        let poll = serde_json::json!({"@type": "messagePoll", "caption": {"text": "hi"}});
        assert_eq!(
            MessageContent::parse(&poll),
            MessageContent::Other {
                kind: "Poll".into(),
                caption: "hi".into()
            }
        );
        let unsupported = serde_json::json!({"@type": "messageUnsupported"});
        assert_eq!(
            MessageContent::parse(&unsupported),
            MessageContent::Unsupported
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

    #[test]
    fn draft_round_trip() {
        let d = Draft {
            reply_to_message_id: Some(42),
            text: FormattedText::plain("hello"),
        };
        let parsed = Draft::parse(&d.to_json());
        assert_eq!(parsed, d);
    }
}
