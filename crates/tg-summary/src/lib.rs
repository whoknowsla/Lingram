//! tg-summary: the single source of user-facing summary/narration text
//! (design lesson: one text function per purpose family prevents
//! visual/spoken divergence).
//!
//! Pure functions over `tg-core` types; no GTK, no I/O.

mod contacts;
mod details;
mod premium;
mod shortcuts;
pub use contacts::*;
pub use details::*;
pub use premium::*;
pub use shortcuts::*;

use tg_core::accounts::AccountRecord;
use tg_core::call::{RemoteMediaChange, RemoteStream, RemoteStreamState};
use tg_core::chat_admin::{NewChatKind, PermissionFlag, UsernameAvailability, UsernameProblem};
use tg_core::commands::BotCommand;
use tg_core::group_call::{ParticipantAction, SelfMuteState, VideoChatEntry};
use tg_core::links::{
    label_reveals_target, link_host, ChatInvite, InviteChatKind, LinkAction, MessageLink,
};
use tg_core::mentions::MentionCandidate;
use tg_core::moderation::{AdminRight, MemberFilter, RestrictionDuration};
use tg_core::permissions::SendRestriction;
use tg_core::poll::PollProblem;
use tg_core::profile::{MediaFilter, ProfileTab};
use tg_core::session::OwnershipTransferReadiness;
use tg_core::topics::{TopicAction, TopicNameProblem, MAX_TOPIC_NAME};
use tg_core::types::{
    ButtonAction, ChatActionKind, ChatEvent, ChatEventAction, ChatMemberEntry, ChatMemberStatus,
    ForumTopic, MenuButton, MessageSender,
};
use tg_core::types::{
    Chat, ChatKind, ChatProfile, Draft, GroupCallParticipant, Message, MessageContent, SecretChat,
    SecretChatState, SendingState, UserKind, UserPresence,
};
use tg_i18n::t;

/// Facts a chat row needs beyond the `Chat` object itself, resolved from the
/// store by the caller (keeps this crate pure).
#[derive(Debug, Clone, Default)]
pub struct ChatRowFacts {
    /// Interlocutor is a bot (private chats).
    pub is_bot: bool,
    /// Interlocutor online (private, non-self).
    pub is_online: bool,
    /// This chat is the user's own Saved Messages chat.
    pub is_saved_messages: bool,
    /// Display name of the last message's sender ("" when not informative).
    pub last_sender_name: String,
    /// Last message was sent by the current user.
    pub last_is_own: bool,
    /// Name to use when `chat.title` is empty — TDLib leaves it blank for
    /// deleted accounts and for some not-yet-resolved private chats. Resolved
    /// by the caller from the interlocutor.
    pub fallback_title: String,
    /// The secret chat behind a `ChatKind::Secret` row, resolved from the
    /// store. `None` for every other kind, and for a secret chat whose
    /// `updateSecretChat` has not arrived yet.
    pub secret_chat: Option<SecretChat>,
}

/// The name to show and speak for a chat. Never empty: a row with no name is
/// unusable with a screen reader.
pub fn chat_display_title(chat: &Chat, facts: &ChatRowFacts) -> String {
    display_title(
        facts.is_saved_messages,
        chat.kind,
        &[&chat.title, &facts.fallback_title],
    )
}

/// The name to show, whatever the caller could find: the first name that is
/// not blank, and otherwise what the kind of chat makes of having none.
fn display_title(is_saved_messages: bool, kind: ChatKind, names: &[&str]) -> String {
    if is_saved_messages {
        return t!("content-saved-messages");
    }
    for candidate in names.iter().map(|name| name.trim()) {
        if !candidate.is_empty() {
            return candidate.to_owned();
        }
    }
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => t!("content-deleted-account"),
        _ => t!("content-unnamed-chat"),
    }
}

/// The same fallbacks for a chat that is only known as a profile. A deleted
/// account carries no name at all — TDLib leaves both the chat title and
/// every name field empty — so a control built from `profile.title` alone
/// would ask "Block ?" and announce " blocked".
pub fn profile_display_title(profile: &ChatProfile) -> String {
    display_title(profile.is_saved_messages, profile.kind, &[&profile.title])
}

/// Content summary: the type label plus the caption. Used for chat-list
/// previews and anywhere a short line is wanted.
pub fn content_summary(content: &MessageContent) -> String {
    compose_summary(content, false)
}

/// Narration form of the summary. Adds duration, unplayed state and (only
/// while the file is not downloaded) the size: the extra segments that are
/// spoken and not shown.
pub fn content_details(content: &MessageContent) -> String {
    compose_summary(content, true)
}

/// Said when editing starts: the text being edited, read once so the user
/// knows which message they are changing. Sanitized like every other message
/// body this crate speaks — bidi overrides and invisible characters from the
/// sender's text never reach the screen reader.
pub fn editing_announcement(text: &str) -> String {
    t!(
        "content-editing",
        text = tg_core::text::sanitize_spoken(text)
    )
}

/// Plain text placed in the read-only message-text viewer. Text messages and
/// media captions keep their exact user-authored text; content without either
/// falls back to its concise human-readable summary so the viewer is never an
/// unexplained empty window.
pub fn selectable_message_text(message: &Message) -> String {
    if let Some(text) = message.text() {
        return tg_core::text::sanitize_spoken(text);
    }
    let caption = message.content.caption();
    if !caption.is_empty() {
        return caption.to_owned();
    }
    content_summary(&message.content)
}

/// Said when a copy or save is refused because the server marked the content
/// as not savable — a protected chat, or a message that deletes itself.
pub fn not_savable_sentence(count: usize) -> String {
    t!("content-not-savable", count = count)
}

/// What a group's people are called, counted. A channel has subscribers,
/// everything else has members, and the two are never mixed in one sentence.
fn member_count_label(count: i64, is_channel: bool) -> String {
    if is_channel {
        t!("content-subscriber-count", count = count)
    } else {
        t!("content-member-count", count = count)
    }
}

/// Accessible label for one entry in the focus-only reaction list. Reactions
/// intentionally do not enter `message_row_label`: arrowing through history
/// stays concise, while Tab exposes these counted entries on demand.
pub fn reaction_label(emoji: &str, total_count: i64, is_chosen: bool) -> String {
    let count = total_count.max(0);
    if is_chosen {
        t!("content-reaction-chosen", emoji = emoji, count = count)
    } else {
        t!("content-reaction", emoji = emoji, count = count)
    }
}

/// Which of the standard groups an [`EmojiCategory`] is; its name comes from
/// the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmojiGroup {
    People,
    Nature,
    Food,
    Activity,
    Travel,
    Objects,
    Symbols,
    Flags,
}

/// One standard emoji category shared by every front end. The grouping and
/// names are fixed here, above the widget layer, so the GTK and future front
/// ends cannot quietly offer different pickers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiCategory {
    group: EmojiGroup,
    pub emoji: &'static [&'static str],
}

impl EmojiCategory {
    /// The category's name, as the picker lists it and the announcement
    /// says it.
    pub fn name(&self) -> String {
        match self.group {
            EmojiGroup::People => t!("content-emoji-people"),
            EmojiGroup::Nature => t!("content-emoji-nature"),
            EmojiGroup::Food => t!("content-emoji-food"),
            EmojiGroup::Activity => t!("content-emoji-activity"),
            EmojiGroup::Travel => t!("content-emoji-travel"),
            EmojiGroup::Objects => t!("content-emoji-objects"),
            EmojiGroup::Symbols => t!("content-emoji-symbols"),
            EmojiGroup::Flags => t!("content-emoji-flags"),
        }
    }
}

/// Standard Unicode emoji categories shown by the message composer picker.
/// Custom Telegram emoji are deliberately separate: inserting one requires a
/// formatted-text entity rather than an ordinary Unicode string.
pub const EMOJI_CATEGORIES: &[EmojiCategory] = &[
    EmojiCategory {
        group: EmojiGroup::People,
        emoji: &[
            "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "🙃", "😉", "😌",
            "😍", "🥰", "😘", "😋", "😜", "🤪", "🤨", "🧐", "🤓", "😎", "🥳", "😏", "😒", "😞",
            "😢", "😭", "😡", "🤯", "😴", "🤗", "🤔", "🤭", "🤫", "🙄", "👍", "👎", "👏", "🙌",
            "👋", "🤝", "🙏", "💪", "❤️", "💔",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Nature,
        emoji: &[
            "🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼", "🐨", "🐯", "🦁", "🐮", "🐷", "🐸",
            "🐵", "🙈", "🙉", "🙊", "🐔", "🐧", "🐦", "🐤", "🦄", "🐝", "🦋", "🐌", "🐞", "🐢",
            "🐍", "🦎", "🐙", "🦀", "🐬", "🐳", "🌵", "🌲", "🌳", "🌴", "🌱", "🌿", "☘️", "🍀",
            "🌸", "🌹", "🌻", "🌞", "⭐", "🌈",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Food,
        emoji: &[
            "🍏", "🍎", "🍐", "🍊", "🍋", "🍌", "🍉", "🍇", "🍓", "🫐", "🍈", "🍒", "🍑", "🥭",
            "🍍", "🥥", "🥝", "🍅", "🥑", "🥦", "🥕", "🌽", "🌶️", "🍄", "🍞", "🥐", "🥨", "🧀",
            "🥚", "🍳", "🥞", "🥓", "🍔", "🍟", "🍕", "🌭", "🌮", "🍿", "🍣", "🍚", "🍜", "🍦",
            "🍩", "🍪", "🎂", "☕", "🍺", "🥤",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Activity,
        emoji: &[
            "⚽", "🏀", "🏈", "⚾", "🥎", "🎾", "🏐", "🏉", "🥏", "🎱", "🏓", "🏸", "🏒", "🏑",
            "🥍", "🏏", "⛳", "🏹", "🎣", "🥊", "🥋", "⛸️", "🎿", "🏂", "🏋️", "🤼", "🤸", "⛹️",
            "🤺", "🤾", "🏌️", "🏇", "🧘", "🏄", "🏊", "🚴", "🏆", "🥇", "🥈", "🥉", "🎨", "🎭",
            "🎬", "🎤", "🎧", "🎮", "🎯", "🎲",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Travel,
        emoji: &[
            "🚗", "🚕", "🚌", "🚎", "🏎️", "🚓", "🚑", "🚒", "🚚", "🚜", "🛵", "🚲", "🚂", "🚆",
            "🚇", "🚊", "✈️", "🚀", "🚁", "⛵", "🚢", "⚓", "⛽", "🚦", "🗺️", "🗿", "🗽", "🗼",
            "🏰", "🏯", "🎡", "🎢", "⛲", "🏖️", "🏝️", "🏜️", "🌋", "⛰️", "🏕️", "🏠", "🏢", "🏥",
            "🏦", "🏨", "⛪", "🌅", "🌃", "🌌",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Objects,
        emoji: &[
            "⌚", "📱", "💻", "⌨️", "🖥️", "🖨️", "🕹️", "💾", "📷", "🎥", "☎️", "📺", "📻", "🎙️",
            "⏰", "⌛", "🔋", "🔌", "💡", "🔦", "💰", "💳", "💎", "🔧", "🔨", "⚙️", "🧲", "🔫",
            "💣", "🔪", "🛡️", "🔮", "💊", "💉", "🧬", "🔑", "🚪", "🛏️", "🧸", "🎁", "🎈", "✉️",
            "📦", "📚", "📎", "✂️", "✏️", "🔍",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Symbols,
        emoji: &[
            "❤️", "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "❣️", "💕", "💯", "💢",
            "💥", "💫", "💦", "💨", "🕊️", "✅", "❌", "⭕", "❗", "❓", "⚠️", "♻️", "🔱", "🔰",
            "☑️", "✔️", "➕", "➖", "➗", "✖️", "♾️", "‼️", "▶️", "⏸️", "⏹️", "⏺️", "⬆️", "⬇️",
            "⬅️", "➡️", "🔄", "🔀", "🎵", "🔔",
        ],
    },
    EmojiCategory {
        group: EmojiGroup::Flags,
        emoji: &[
            "🏳️",
            "🏴",
            "🏁",
            "🚩",
            "🏳️‍🌈",
            "🏳️‍⚧️",
            "🇺🇳",
            "🇹🇷",
            "🇺🇸",
            "🇬🇧",
            "🇩🇪",
            "🇫🇷",
            "🇮🇹",
            "🇪🇸",
            "🇵🇹",
            "🇳🇱",
            "🇧🇪",
            "🇨🇭",
            "🇦🇹",
            "🇵🇱",
            "🇺🇦",
            "🇬🇷",
            "🇸🇪",
            "🇳🇴",
            "🇩🇰",
            "🇫🇮",
            "🇮🇪",
            "🇨🇿",
            "🇷🇴",
            "🇧🇬",
            "🇭🇺",
            "🇭🇷",
            "🇷🇸",
            "🇬🇪",
            "🇦🇿",
            "🇰🇿",
            "🇨🇦",
            "🇲🇽",
            "🇧🇷",
            "🇦🇷",
            "🇯🇵",
            "🇰🇷",
            "🇨🇳",
            "🇮🇳",
            "🇮🇩",
            "🇦🇺",
            "🇳🇿",
            "🇿🇦",
        ],
    },
];

/// Moves between emoji categories with wrapping. `delta` is normally -1 or
/// 1 for Ctrl+Left and Ctrl+Right, but accepting any value keeps the rule
/// independently testable.
pub fn step_emoji_category(current: usize, delta: isize) -> usize {
    let len = EMOJI_CATEGORIES.len() as isize;
    (current as isize + delta).rem_euclid(len) as usize
}

/// Announcement emitted when Ctrl+Left/Right changes the picker category.
/// The category comes first so rapid navigation remains easy to scan by ear.
pub fn emoji_category_announcement(index: usize) -> String {
    let category = &EMOJI_CATEGORIES[index % EMOJI_CATEGORIES.len()];
    t!(
        "content-emoji-category",
        name = category.name(),
        count = category.emoji.len()
    )
}

/// Channel-post discussion entry: "Leave a comment" with no comments yet, the
/// count once there are some.
pub fn comments_label(reply_count: i64) -> String {
    match reply_count.max(0) {
        0 => t!("content-leave-comment"),
        count => t!("content-comment-count", count = count),
    }
}

/// Title of an opened channel discussion. Unlike the post action, an empty
/// thread still names the place rather than instructing the user.
pub fn comments_title(reply_count: i64) -> String {
    match reply_count.max(0) {
        0 => t!("content-comments"),
        count => t!("content-comment-count", count = count),
    }
}

/// Concise, self-contained narration for a hit in the in-chat search dialog.
/// Reactions and delivery bookkeeping stay out of search results; the user
/// needs sender, matching content and time before deciding whether to jump.
pub fn message_search_result_label(msg: &Message, sender_name: &str, now_unix: i64) -> String {
    let mut parts = Vec::with_capacity(3);
    if msg.is_outgoing {
        parts.push(t!("content-you"));
    } else if !sender_name.trim().is_empty() {
        parts.push(sender_name.trim().to_owned());
    }
    parts.push(content_summary(&msg.content));
    parts.push(relative_time(msg.date, now_unix));
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

/// One line of the chat information page.
///
/// `copy` is the text put on the clipboard when the row is activated, and is
/// present only where copying is what activation should mean: a username, a
/// phone number, an invite link — the identifiers a person is asked to pass
/// on. It is deliberately not the *displayed* value everywhere: copying
/// "Last seen recently" is nothing anyone wants, and a row that silently
/// does nothing on Enter is worse than one that is plainly inert.
///
/// `link` is set instead on a row that stands for something in the bio a
/// person can follow: Enter on it does what activating that link in a
/// message does, and the row is a link rather than a fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    pub name: String,
    pub value: String,
    pub copy: Option<String>,
    pub link: Option<MessageLink>,
}

impl ProfileRow {
    fn plain(name: String, value: impl Into<String>) -> ProfileRow {
        ProfileRow {
            name,
            value: value.into(),
            copy: None,
            link: None,
        }
    }

    fn copyable(name: String, value: impl Into<String>, copy: impl Into<String>) -> ProfileRow {
        ProfileRow {
            name,
            value: value.into(),
            copy: Some(copy.into()),
            link: None,
        }
    }

    fn followable(link: &MessageLink) -> ProfileRow {
        ProfileRow {
            name: t!("content-profile-about"),
            value: message_link_label(link),
            copy: None,
            link: Some(link.clone()),
        }
    }

    /// How the row is spoken: the name, the value, and — where activation
    /// copies — the fact that it does, because a keyboard promise that is
    /// not announced is a keyboard promise nobody uses. A link row's role
    /// already promises Enter, so it says where the link is and where it
    /// goes.
    pub fn narration(&self) -> String {
        if self.link.is_some() {
            return t!("content-profile-bio-link", link = self.value.as_str());
        }
        match &self.copy {
            Some(_) => t!(
                "content-profile-row-copyable",
                name = self.name.as_str(),
                value = self.value.as_str()
            ),
            // Two self-contained items, the row's name and its value.
            None => format!("{}, {}", self.name, self.value),
        }
    }
}

/// What was copied, for the announcement that follows an activated row.
pub fn profile_row_copied(row: &ProfileRow) -> String {
    t!("content-profile-row-copied", name = row.name.as_str())
}

/// Label/value rows for the conversation information surface. Empty fields
/// are privacy decisions made by Telegram and are omitted rather than
/// announced as misleading placeholders.
pub fn chat_profile_rows(profile: &ChatProfile, now_unix: i64) -> Vec<ProfileRow> {
    let mut rows = Vec::with_capacity(8);
    let type_name = if profile.is_saved_messages {
        t!("content-saved-messages")
    } else {
        match (profile.kind, profile.user_kind) {
            (_, Some(UserKind::Bot)) => t!("content-type-bot"),
            (_, Some(UserKind::Deleted)) => t!("content-deleted-account"),
            (ChatKind::Secret { .. }, _) => t!("content-type-secret-chat"),
            (ChatKind::Private { .. }, _) => t!("content-type-person"),
            (ChatKind::BasicGroup, _) | (ChatKind::Supergroup { is_channel: false }, _) => {
                t!("content-type-group")
            }
            (ChatKind::Supergroup { is_channel: true }, _) => t!("content-type-channel"),
        }
    };
    rows.push(ProfileRow::plain(t!("content-profile-type"), type_name));
    // Straight after the type: a restriction explains why the rest of the
    // chat may be missing, and nothing else on the page would say so.
    let restriction: Vec<String> = [
        profile.restriction_reason.trim().to_owned(),
        if profile.has_sensitive_content {
            t!("content-profile-sensitive")
        } else {
            String::new()
        },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    if !restriction.is_empty() {
        rows.push(ProfileRow::plain(
            t!("content-profile-restriction"),
            restriction.join(". "),
        ));
    }
    // What a bot can see of a group is a privacy fact about everyone in it.
    if profile.user_kind == Some(UserKind::Bot) {
        rows.push(ProfileRow::plain(
            t!("content-profile-group-messages"),
            if profile.reads_all_group_messages {
                t!("content-profile-bot-reads-all")
            } else {
                t!("content-profile-bot-reads-addressed")
            },
        ));
    }

    if !profile.username.trim().is_empty() {
        let username = format!("@{}", profile.username.trim().trim_start_matches('@'));
        rows.push(ProfileRow::copyable(
            t!("content-profile-username"),
            username.clone(),
            username,
        ));
    }
    if !profile.phone_number.trim().is_empty() {
        let number = phone_number_display(&profile.phone_number);
        rows.push(ProfileRow::copyable(
            t!("content-profile-phone"),
            number.clone(),
            number,
        ));
    }
    if let Some(presence) = profile.presence {
        // The header's "just now" and "N minutes ago" steps are deliberately
        // absent here: a row that is read on demand says the time, and an
        // unknown presence gets no row at all rather than a guess.
        let value = match presence {
            UserPresence::Unknown => None,
            UserPresence::Offline(timestamp) if timestamp > 0 => Some(t!(
                "content-last-seen-at",
                time = relative_time(timestamp, now_unix)
            )),
            other => Some(user_presence_label(other, now_unix)),
        };
        if let Some(value) = value {
            rows.push(ProfileRow::plain(t!("content-profile-status"), value));
        }
    }
    if let Some(count) = profile.member_count.filter(|count| *count >= 0) {
        let channel = profile.kind.is_channel();
        rows.push(ProfileRow::plain(
            if channel {
                t!("content-profile-subscribers")
            } else {
                t!("content-profile-members")
            },
            member_count_label(count, channel),
        ));
    }
    if profile.is_premium {
        // A product name, the same in every language.
        rows.push(ProfileRow::plain(
            t!("content-profile-account"),
            "Telegram Premium",
        ));
    }
    if !profile.about.trim().is_empty() {
        let about = profile.about.trim().to_owned();
        rows.push(ProfileRow::copyable(
            t!("content-profile-about"),
            about.clone(),
            about,
        ));
        // Each thing in the bio that can be followed, straight after the
        // bio it was heard in. The bio row itself still copies.
        rows.extend(profile.about_links.iter().map(ProfileRow::followable));
    }
    if !profile.invite_link.trim().is_empty() {
        rows.push(ProfileRow::copyable(
            t!("content-profile-invite-link"),
            profile.invite_link.clone(),
            profile.invite_link.clone(),
        ));
    }
    if let Some(secret) = &profile.secret_chat {
        rows.push(ProfileRow::plain(
            t!("content-profile-encryption"),
            secret_chat_state_label(secret.state, secret.is_outbound, &profile.title),
        ));
        rows.push(ProfileRow::plain(
            t!("content-profile-self-destruct"),
            self_destruct_timer_label(profile.message_auto_delete_time),
        ));
    } else if profile.message_auto_delete_time > 0 {
        rows.push(ProfileRow::plain(
            t!("content-profile-auto-delete"),
            self_destruct_timer_label(profile.message_auto_delete_time),
        ));
    }
    // Last: the number is for passing on, to a bot or another client, and
    // the least of what a listener arrowing down the page wants first. As
    // digits, never grouped, so what is copied is what TDLib reads.
    if profile.id != 0 {
        let id = profile.id.to_string();
        rows.push(ProfileRow::copyable(
            t!("content-profile-id"),
            id.clone(),
            id,
        ));
    }
    rows
}

/// The name of a chat information tab.
///
/// A tab's label is its accessible name, so these have to stand alone: "Media"
/// read on its own has to say what pressing it gets you.
pub fn profile_tab_label(tab: ProfileTab, is_channel: bool) -> String {
    match tab {
        ProfileTab::Information => t!("content-tab-information"),
        ProfileTab::Members => {
            if is_channel {
                t!("content-profile-subscribers")
            } else {
                t!("content-profile-members")
            }
        }
        ProfileTab::Media => t!("content-tab-media"),
    }
}

/// The name of a shared-media kind, as the media filter chooser lists them.
///
/// The shared-media kinds (media, files, links, music, voice, GIFs), with
/// photos and videos split out because here they are entries in a chooser
/// rather than tabs of their own.
pub fn media_filter_label(filter: MediaFilter) -> String {
    match filter {
        MediaFilter::PhotoAndVideo => t!("content-media-photos-and-videos"),
        MediaFilter::Photo => t!("content-media-photos"),
        MediaFilter::Video => t!("content-media-videos"),
        MediaFilter::Animation => t!("content-media-gifs"),
        MediaFilter::Audio => t!("content-media-music"),
        MediaFilter::VoiceAndVideoNote => t!("content-media-voice-and-video"),
        MediaFilter::Document => t!("content-media-files"),
        MediaFilter::Url => t!("content-media-links"),
    }
}

/// The same kind as it stands inside a sentence, after the number `count`:
/// its own message rather than the label lowercased, which no language but
/// English could rely on, and in the form that number takes.
fn media_kind_in_sentence(filter: MediaFilter, count: i64) -> String {
    match filter {
        MediaFilter::PhotoAndVideo => t!("content-media-kind-photos-and-videos", count = count),
        MediaFilter::Photo => t!("content-media-kind-photos", count = count),
        MediaFilter::Video => t!("content-media-kind-videos", count = count),
        MediaFilter::Animation => t!("content-media-kind-gifs", count = count),
        MediaFilter::Audio => t!("content-media-kind-music", count = count),
        MediaFilter::VoiceAndVideoNote => {
            t!("content-media-kind-voice-and-video", count = count)
        }
        MediaFilter::Document => t!("content-media-kind-files", count = count),
        MediaFilter::Url => t!("content-media-kind-links", count = count),
    }
}

/// What the media list says about itself once a page has loaded.
///
/// The count is a `Status`, so it reaches the screen reader without moving
/// focus; it has to name the kind as well as the number, because the kind is
/// what the user just changed.
pub fn media_result_summary(filter: MediaFilter, shown: usize, total: i64) -> String {
    if shown == 0 {
        let kind = media_kind_in_sentence(filter, 0);
        return t!("content-media-none", kind = kind);
    }
    if total > shown as i64 {
        t!(
            "content-media-partial",
            shown = shown,
            total = total,
            kind = media_kind_in_sentence(filter, total)
        )
    } else {
        t!(
            "content-media-all",
            shown = shown,
            kind = media_kind_in_sentence(filter, shown as i64)
        )
    }
}

/// One row of the Members tab, as a single sentence.
///
/// The row is one accessible node, so the standing has to be inside its name:
/// "creator" and "administrator" are why a member is listed first and what
/// they may do, and a bot is worth saying because it is not a person.
pub fn chat_member_label(member: &ChatMemberEntry) -> String {
    let mut label = member.name.clone();
    if !member.username.is_empty() {
        label.push_str(", @");
        label.push_str(member.username.trim_start_matches('@'));
    }
    // Each addition is a self-contained word joined to the name like the
    // items of a list.
    if member.is_bot {
        label.push_str(", ");
        // A bot that reads every message is the one fact about it that
        // concerns everybody else in the chat.
        label.push_str(&if member.reads_all_group_messages {
            t!("content-member-bot-reads-all")
        } else {
            t!("content-member-bot")
        });
    }
    let standing = match member.status {
        ChatMemberStatus::Creator { .. } => Some(t!("content-member-creator")),
        ChatMemberStatus::Administrator { .. } => Some(t!("content-member-administrator")),
        ChatMemberStatus::Restricted { .. } => Some(t!("content-member-restricted")),
        ChatMemberStatus::Banned { .. } => Some(t!("content-member-banned")),
        ChatMemberStatus::Left => Some(t!("content-member-left")),
        ChatMemberStatus::Member => None,
    };
    if let Some(standing) = standing {
        label.push_str(", ");
        label.push_str(&standing);
    }
    label
}

/// One request to join, as a single sentence: who, when they asked, and the
/// bio the request carries, which is all an administrator has to decide on.
pub fn join_request_label(
    name: &str,
    username: &str,
    request: &tg_core::join_requests::JoinRequest,
    now_unix: i64,
) -> String {
    let mut parts = vec![tg_core::text::sanitize_spoken(name.trim())];
    let username = username.trim().trim_start_matches('@');
    if !username.is_empty() {
        parts.push(format!("@{username}"));
    }
    let when = relative_time(request.date, now_unix);
    if !when.is_empty() {
        parts.push(t!("content-join-request-asked", when = when));
    }
    parts.push(request.bio.clone());
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

/// What the join request list says about itself once a page has loaded.
pub fn join_request_summary(shown: usize, total: i64) -> String {
    if shown == 0 {
        return t!("content-join-requests-none");
    }
    if total > shown as i64 {
        t!(
            "content-join-requests-partial",
            shown = shown,
            total = total
        )
    } else {
        t!("content-join-requests-count", count = shown)
    }
}

/// What the Members list says about itself once a page has loaded.
pub fn chat_member_summary(shown: usize, total: i64, is_channel: bool) -> String {
    if shown == 0 {
        return if is_channel {
            t!("content-subscribers-none")
        } else {
            t!("content-members-none")
        };
    }
    if total > shown as i64 {
        if is_channel {
            t!("content-subscribers-partial", shown = shown, total = total)
        } else {
            t!("content-members-partial", shown = shown, total = total)
        }
    } else {
        member_count_label(shown as i64, is_channel)
    }
}

/// Accessible body for the confirmation shown before joining through an
/// invite link. The dialog heading already says the chat's title, so this
/// describes the facts that determine whether joining is appropriate.
pub fn chat_invite_preview(invite: &ChatInvite) -> String {
    let channel = invite.kind == InviteChatKind::Channel;
    let mut parts = vec![if channel {
        t!("content-type-channel")
    } else {
        t!("content-type-group")
    }];
    if invite.member_count > 0 {
        parts.push(member_count_label(invite.member_count, channel));
    }
    if !invite.description.trim().is_empty() {
        parts.push(tg_core::text::sanitize_spoken(invite.description.trim()));
    }
    if invite.requires_subscription {
        parts.push(t!("content-invite-paid"));
    } else if invite.creates_join_request {
        parts.push(t!("content-invite-approval"));
    }
    parts.join(". ")
}

/// Accessible body for a public group/channel that was resolved by username
/// but this account has not joined yet.
pub fn public_chat_join_preview(profile: &ChatProfile) -> String {
    let channel = profile.kind.is_channel();
    let invite = ChatInvite {
        chat_id: 0,
        kind: if channel {
            InviteChatKind::Channel
        } else {
            InviteChatKind::Group
        },
        title: profile.title.clone(),
        description: profile.about.clone(),
        member_count: profile.member_count.unwrap_or(0),
        creates_join_request: false,
        requires_subscription: false,
    };
    chat_invite_preview(&invite)
}

// ---------------------------------------------------------------------------
// Secret chats
// ---------------------------------------------------------------------------

/// What a secret chat's key exchange has reached: waiting for the other
/// person, joined (by them or by this account), or cancelled. This is both
/// the chat row's preview while there are no messages and the conversation
/// header's status, so the two cannot describe the same state differently.
pub fn secret_chat_state_label(state: SecretChatState, is_outbound: bool, title: &str) -> String {
    let title = title.trim();
    match state {
        SecretChatState::Pending => {
            if title.is_empty() {
                t!("content-secret-waiting")
            } else {
                t!("content-secret-waiting-for", name = title)
            }
        }
        SecretChatState::Ready => {
            if is_outbound {
                if title.is_empty() {
                    t!("content-secret-they-joined")
                } else {
                    t!("content-secret-joined-yours", name = title)
                }
            } else {
                t!("content-secret-you-joined")
            }
        }
        SecretChatState::Closed => t!("content-secret-cancelled"),
    }
}

/// A self-destruct timer as a menu entry and as a sentence fragment: spelled
/// out in full words because it is read aloud. An abbreviation ("5s") is
/// said by a screen reader as "five ess".
///
/// Said in the largest unit that divides it exactly, so it is the length it
/// is: a month's timer (31 days) is "31 days", never a rounded-down "4
/// weeks", and a value another client set is offered as itself.
pub fn self_destruct_timer_label(seconds: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    match seconds {
        s if s <= 0 => t!("common-off"),
        s if s % WEEK == 0 => t!("content-weeks", count = s / WEEK),
        s if s % DAY == 0 => t!("content-days", count = s / DAY),
        s if s % HOUR == 0 => t!("content-hours", count = s / HOUR),
        s if s % MINUTE == 0 => t!("content-minutes", count = s / MINUTE),
        s => t!("content-seconds", count = s),
    }
}

/// How often a Telegram Stars subscription renews, as said in the checkout
/// review: "Subscription renews every month." The server sends seconds —
/// 2592000 for the usual monthly plan — which read out raw is a number
/// nobody can turn into a date. A month here is Telegram's own thirty days.
pub fn star_subscription_renewal(seconds: i32) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    const MONTH: i64 = 30 * DAY;
    let seconds = i64::from(seconds.max(1));
    if seconds % MONTH == 0 {
        t!("content-renews-months", count = seconds / MONTH)
    } else if seconds % WEEK == 0 {
        t!("content-renews-weeks", count = seconds / WEEK)
    } else if seconds % DAY == 0 {
        t!("content-renews-days", count = seconds / DAY)
    } else if seconds % HOUR == 0 {
        t!("content-renews-hours", count = seconds / HOUR)
    } else if seconds % MINUTE == 0 {
        t!("content-renews-minutes", count = seconds / MINUTE)
    } else {
        t!("content-renews-seconds", count = seconds)
    }
}

/// The sentence that says what the encryption key is for. There is no
/// identicon image beside it: an identicon cannot be compared without sight,
/// and the hex fingerprint it is drawn from carries exactly the same
/// information.
pub fn encryption_key_description(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return t!("content-encryption-key-description");
    }
    t!("content-encryption-key-description-with", name = name)
}

/// The key fingerprint as text to compare aloud or on screen: uppercase hex,
/// in groups of four bytes, four bytes per group and two groups per line. The
/// grouping is what makes it checkable by ear; one 64-character run is not.
pub fn encryption_key_text(key_hash: &[u8]) -> String {
    if key_hash.is_empty() {
        return String::new();
    }
    key_hash
        .chunks(8)
        .map(|line| {
            line.chunks(4)
                .map(|group| {
                    group
                        .iter()
                        .map(|byte| format!("{byte:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The privacy-preserving presence phrase used beside a conversation title.
pub fn user_presence_label(presence: UserPresence, now_unix: i64) -> String {
    match presence {
        UserPresence::Online => t!("content-online"),
        UserPresence::Offline(timestamp) if timestamp > 0 => {
            let elapsed = now_unix.saturating_sub(timestamp);
            if elapsed < 60 {
                t!("content-last-seen-just-now")
            } else if elapsed < 60 * 60 {
                t!("content-last-seen-minutes", count = elapsed / 60)
            } else {
                t!(
                    "content-last-seen-at",
                    time = relative_time(timestamp, now_unix)
                )
            }
        }
        UserPresence::Offline(_) => t!("content-offline"),
        UserPresence::Recently => t!("content-last-seen-recently"),
        UserPresence::LastWeek => t!("content-last-seen-week"),
        UserPresence::LastMonth => t!("content-last-seen-month"),
        UserPresence::Unknown => t!("content-last-seen-long-ago"),
    }
}

/// One resolved transient action: the store owns the action while the caller
/// resolves its sender id to the first name/title that is spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderAction {
    pub sender: String,
    pub kind: ChatActionKind,
}

/// Visible subtitle and accessible status for the conversation header.
/// Active actions replace presence/member counts: the ordinary subtitle is
/// hidden while they are present.
#[allow(clippy::too_many_arguments)]
pub fn conversation_header_status(
    kind: ChatKind,
    user_kind: Option<UserKind>,
    presence: Option<UserPresence>,
    member_count: i64,
    online_member_count: i64,
    actions: &[HeaderAction],
    secret_chat: Option<&SecretChat>,
    now_unix: i64,
) -> String {
    // A secret chat that cannot yet carry a message says so, ahead of
    // presence and ahead of any typing action: it is the reason the message
    // box is missing. A ready secret chat reads like any other private chat.
    if let Some(secret) = secret_chat {
        if !matches!(secret.state, SecretChatState::Ready) {
            return secret_chat_state_label(secret.state, secret.is_outbound, "");
        }
    }
    if !actions.is_empty() {
        return chat_actions_label(kind, actions);
    }
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => match user_kind {
            Some(UserKind::Bot) => t!("content-type-bot"),
            Some(UserKind::Deleted) => t!("content-deleted-account"),
            _ => presence
                .map(|presence| user_presence_label(presence, now_unix))
                .unwrap_or_default(),
        },
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => {
            let mut parts = Vec::with_capacity(2);
            if member_count > 0 {
                parts.push(member_count_label(member_count, kind.is_channel()));
            }
            // 0 and 1 are left out: seeing yourself as the sole online
            // member adds no useful information.
            if online_member_count > 1 {
                parts.push(t!("content-online-count", count = online_member_count));
            }
            parts.join(", ")
        }
    }
}

fn chat_actions_label(kind: ChatKind, actions: &[HeaderAction]) -> String {
    let private = matches!(kind, ChatKind::Private { .. } | ChatKind::Secret { .. });
    if private {
        return action_phrase(&actions[0].kind);
    }
    if actions.len() == 1 {
        let action = &actions[0];
        return action_by(action.sender.as_str(), &action.kind);
    }
    let first = actions[0].sender.as_str();
    let second = actions[1].sender.as_str();
    if actions.len() == 2 {
        t!("content-action-two-typing", first = first, second = second)
    } else {
        t!(
            "content-action-many-typing",
            first = first,
            second = second,
            count = actions.len() - 2
        )
    }
}

/// What the other person of a one-to-one chat is doing, with no name.
fn action_phrase(action: &ChatActionKind) -> String {
    match action {
        ChatActionKind::Typing => t!("content-action-typing"),
        ChatActionKind::RecordingVideo => t!("content-action-recording-video"),
        ChatActionKind::UploadingVideo => t!("content-action-sending-video"),
        ChatActionKind::RecordingVoiceNote => t!("content-action-recording-voice"),
        ChatActionKind::UploadingVoiceNote => t!("content-action-sending-voice"),
        ChatActionKind::UploadingPhoto => t!("content-action-sending-photo"),
        ChatActionKind::UploadingDocument => t!("content-action-sending-file"),
        ChatActionKind::ChoosingSticker => t!("content-action-choosing-sticker"),
        ChatActionKind::ChoosingLocation => t!("content-action-choosing-location"),
        ChatActionKind::ChoosingContact => t!("content-action-choosing-contact"),
        ChatActionKind::PlayingGame => t!("content-action-playing-game"),
        ChatActionKind::RecordingVideoNote => t!("content-action-recording-video-message"),
        ChatActionKind::UploadingVideoNote => t!("content-action-sending-video-message"),
        ChatActionKind::WatchingAnimations(emoji) if !emoji.is_empty() => {
            t!("content-action-watching-emoji", emoji = emoji.as_str())
        }
        ChatActionKind::WatchingAnimations(_) => t!("content-action-watching"),
    }
}

/// The same in a group, as a whole sentence naming who is doing it.
fn action_by(name: &str, action: &ChatActionKind) -> String {
    match action {
        ChatActionKind::Typing => t!("content-action-typing-by", name = name),
        ChatActionKind::RecordingVideo => t!("content-action-recording-video-by", name = name),
        ChatActionKind::UploadingVideo => t!("content-action-sending-video-by", name = name),
        ChatActionKind::RecordingVoiceNote => {
            t!("content-action-recording-voice-by", name = name)
        }
        ChatActionKind::UploadingVoiceNote => t!("content-action-sending-voice-by", name = name),
        ChatActionKind::UploadingPhoto => t!("content-action-sending-photo-by", name = name),
        ChatActionKind::UploadingDocument => t!("content-action-sending-file-by", name = name),
        ChatActionKind::ChoosingSticker => t!("content-action-choosing-sticker-by", name = name),
        ChatActionKind::ChoosingLocation => {
            t!("content-action-choosing-location-by", name = name)
        }
        ChatActionKind::ChoosingContact => t!("content-action-choosing-contact-by", name = name),
        ChatActionKind::PlayingGame => t!("content-action-playing-game-by", name = name),
        ChatActionKind::RecordingVideoNote => {
            t!("content-action-recording-video-message-by", name = name)
        }
        ChatActionKind::UploadingVideoNote => {
            t!("content-action-sending-video-message-by", name = name)
        }
        ChatActionKind::WatchingAnimations(emoji) if !emoji.is_empty() => t!(
            "content-action-watching-emoji-by",
            name = name,
            emoji = emoji.as_str()
        ),
        ChatActionKind::WatchingAnimations(_) => t!("content-action-watching-by", name = name),
    }
}

fn compose_summary(content: &MessageContent, details: bool) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    match content {
        // The one remote string the store deliberately keeps verbatim, because
        // its entities are UTF-16 offsets into it. This is where it stops
        // being a document and becomes a label, so it is filtered here
        // instead (`tg_core::text`).
        MessageContent::Text(t) => return tg_core::text::sanitize_spoken(&t.text),
        // Built from remote titles and names; cleaned here like the text
        // arm, whatever the parser already did.
        MessageContent::Service(text) => return tg_core::text::sanitize_spoken(text),
        MessageContent::Unsupported => {
            return t!("content-unsupported");
        }
        MessageContent::Photo { caption, file } => {
            parts.push(t!("content-photo"));
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Video {
            caption,
            file,
            duration,
            file_name,
        } => {
            parts.push(t!("content-video"));
            push_caption(&mut parts, caption);
            if details {
                if !file_name.is_empty() && caption.is_empty() {
                    parts.push(file_name.clone());
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Animation {
            caption,
            file,
            duration,
        } => {
            parts.push(t!("content-gif"));
            push_caption(&mut parts, caption);
            if details {
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Audio {
            caption,
            file,
            duration,
            title,
            performer,
        } => {
            parts.push(t!("content-music"));
            if !title.is_empty() {
                parts.push(title.clone());
            }
            if details && !performer.is_empty() {
                parts.push(performer.clone());
            }
            push_caption(&mut parts, caption);
            if details {
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::VoiceNote {
            caption,
            file,
            duration,
            is_listened,
        } => {
            parts.push(t!("content-voice-message"));
            push_caption(&mut parts, caption);
            if details {
                if !is_listened {
                    parts.push(t!("content-not-played"));
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::VideoNote {
            file,
            duration,
            is_listened,
        } => {
            parts.push(t!("content-round-message"));
            if details {
                if !is_listened {
                    parts.push(t!("content-not-played"));
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Document {
            caption,
            file,
            file_name,
        } => {
            parts.push(if file_name.is_empty() {
                t!("content-document")
            } else {
                file_name.clone()
            });
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Sticker { emoji } => {
            parts.push(if emoji.is_empty() {
                t!("content-sticker")
            } else {
                t!("content-sticker-emoji", emoji = emoji.as_str())
            });
        }
        MessageContent::Poll(poll) => {
            let kind = match &poll.kind {
                tg_core::types::PollKind::Quiz { .. } => t!("content-quiz"),
                tg_core::types::PollKind::Regular if poll.is_anonymous => {
                    t!("content-anonymous-poll")
                }
                tg_core::types::PollKind::Regular => t!("content-poll"),
            };
            parts.push(kind);
            if !poll.question.is_empty() {
                parts.push(poll.question.clone());
            }
            if poll.is_closed {
                parts.push(t!("content-poll-final"));
            }
            if details && poll.total_voter_count > 0 {
                parts.push(t!("content-poll-votes", count = poll.total_voter_count));
            }
        }
        MessageContent::Contact(contact) => {
            parts.push(t!("content-contact"));
            let name = contact.full_name();
            if !name.trim().is_empty() {
                parts.push(name);
            }
            if details && !contact.phone_number.trim().is_empty() {
                parts.push(phone_number_display(&contact.phone_number));
            }
        }
        MessageContent::Place(place) => push_place(&mut parts, place, details),
        MessageContent::Other { kind, caption } => {
            parts.push(kind.clone());
            push_caption(&mut parts, caption);
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// A place as a preview names it — its kind, and a venue's name — and as a
/// message reads it: the venue's address, the coordinates and how exact they
/// are. A live location that has stopped says so; while it runs no time is
/// promised, because TDLib does not update the count it sent.
fn push_place(parts: &mut Vec<String>, place: &tg_core::types::Place, details: bool) {
    use tg_core::types::PlaceKind;
    match &place.kind {
        PlaceKind::Location => parts.push(t!("content-location")),
        PlaceKind::LiveLocation { .. } => parts.push(t!("content-live-location")),
        PlaceKind::Venue { title, address } => {
            parts.push(t!("content-venue"));
            parts.push(title.trim().to_owned());
            if details {
                parts.push(address.trim().to_owned());
            }
        }
    }
    if !details {
        return;
    }
    if place.is_valid() {
        let (latitude, longitude) = place.coordinates();
        parts.push(t!(
            "content-place-coordinates",
            latitude = latitude,
            longitude = longitude
        ));
        let metres = place.horizontal_accuracy.round() as i64;
        if metres > 0 {
            parts.push(t!("content-place-accuracy", metres = metres));
        }
    }
    if place.kind == (PlaceKind::LiveLocation { expires_in: 0 }) {
        parts.push(t!("content-live-location-ended"));
    }
}

/// A phone number as TDLib keeps it (digits only) written the way it is
/// dialled from anywhere: with its leading plus.
pub fn phone_number_display(number: &str) -> String {
    let number = number.trim();
    if number.is_empty() || number.starts_with('+') {
        number.to_owned()
    } else {
        format!("+{number}")
    }
}

fn push_caption(parts: &mut Vec<String>, caption: &str) {
    if !caption.is_empty() {
        parts.push(caption.to_owned());
    }
}

fn push_duration(parts: &mut Vec<String>, duration: i64) {
    if duration > 0 {
        parts.push(format_duration(duration));
    }
}

/// Size is spoken only while the file is still remote — once it is on disk
/// the number is noise. While it is on
/// its way the size is how far it has come.
fn push_size(parts: &mut Vec<String>, details: bool, file: &tg_core::types::FileRef) {
    if !details {
        return;
    }
    if let Some(progress) = file.download_progress() {
        parts.push(download_progress_text(progress));
        return;
    }
    if !file.is_downloading_completed {
        let size = file.best_size();
        if size > 0 {
            parts.push(format_size(size));
        }
    }
}

/// A download under way: "Downloading, 45 percent, 2.3 MB of 5.1 MB", or,
/// while the size is unknown, how much has arrived.
pub fn download_progress_text(progress: tg_core::types::DownloadProgress) -> String {
    match progress.percent() {
        Some(percent) => t!(
            "content-downloading",
            percent = percent,
            done = format_size(progress.downloaded),
            total = format_size(progress.total)
        ),
        None => t!(
            "content-downloading-unsized",
            done = format_size(progress.downloaded)
        ),
    }
}

/// "0:07", "1:20", "1:02:03".
pub fn format_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (h, m, s) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// ---------------------------------------------------------------------------
// Voice messages
// ---------------------------------------------------------------------------

/// The rate as it appears in a menu or on a control: "1×", "1.25×".
pub fn playback_speed_label(rate: f64) -> String {
    t!("content-speed", rate = speed_number(rate))
}

/// A rate as a number in the active language: "1.25", "1,25". Four digits
/// is more than any offered speed has, so none is rounded.
fn speed_number(rate: f64) -> String {
    tg_i18n::decimal(rate, 4)
}

/// The rate as it is *said*. "×" is read out by screen readers as anything
/// from "multiplication sign" to nothing at all, so the spoken form spells
/// the word and names normal speed rather than reciting "1".
pub fn playback_speed_announcement(rate: f64) -> String {
    if (rate - 1.0).abs() < f64::EPSILON {
        t!("content-speed-normal")
    } else {
        t!("content-speed-times", rate = speed_number(rate))
    }
}

/// The volume as it is said, on every press of Up or Down. A percentage
/// rather than a bare number because the value has no unit of its own, and
/// the two ends are named: "0 percent" leaves the user guessing whether the
/// key did anything.
pub fn volume_announcement(volume: f64) -> String {
    let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as i64;
    match percent {
        0 => t!("content-volume-muted"),
        100 => t!("content-volume-full"),
        percent => t!("content-volume-percent", percent = percent),
    }
}

/// The media window's non-standard key map, read from the position slider's
/// description. `Description` rather than help text because gtk4-rs 0.11
/// does not bind `HELP_TEXT` and Orca reads this one.
pub fn player_keys(has_speed_control: bool) -> String {
    if has_speed_control {
        t!("content-player-keys-speed")
    } else {
        t!("content-player-keys")
    }
}

/// The play button's description: the short form of [`player_keys`], read
/// on landing in the player. Speed is Control *and* Shift with the arrows —
/// Shift alone seeks a minute (`tg_core::playback::playback_command`) — so
/// this must not say otherwise, or the key the user is told changes the speed
/// jumps them a minute through the recording instead.
pub fn player_button_description(has_speed_control: bool) -> String {
    if has_speed_control {
        t!("content-player-button-speed")
    } else {
        t!("content-player-button")
    }
}

/// Why a chat has no message box. One sentence, because it is the whole text
/// of the read-only field in the box's place, and what is spoken when the box
/// goes from a chat that is open.
pub fn send_restriction_reason(restriction: SendRestriction) -> String {
    match restriction {
        SendRestriction::ChannelReadOnly => t!("content-restricted-channel"),
        SendRestriction::GroupMuted => t!("content-restricted-group-muted"),
        SendRestriction::Restricted => t!("content-restricted"),
        SendRestriction::NotMember => t!("content-restricted-not-member"),
        SendRestriction::SecretChatPending => t!("content-restricted-secret-pending"),
        SendRestriction::SecretChatClosed => t!("content-restricted-secret-closed"),
        SendRestriction::TopicClosed => t!("content-restricted-topic-closed"),
        SendRestriction::Blocked { bot: false } => t!("content-restricted-blocked-person"),
        SendRestriction::Blocked { bot: true } => t!("content-restricted-blocked-bot"),
        SendRestriction::DeletedAccount => t!("content-restricted-deleted-account"),
    }
}

/// The heading of the question asked before blocking or unblocking someone.
/// Both directions are confirmed, because either one silently changes what a
/// person can do to you.
pub fn block_confirmation_heading(title: &str, blocking: bool) -> String {
    if blocking {
        t!("content-block-heading", name = title)
    } else {
        t!("content-unblock-heading", name = title)
    }
}

/// The body of that question. It names what a block actually stops — "from
/// messaging and calling you on Telegram" — because that is the part being
/// decided.
pub fn block_confirmation_body(title: &str, blocking: bool, bot: bool) -> String {
    match (blocking, bot) {
        (true, false) => t!("content-block-body-person", name = title),
        (true, true) => t!("content-block-body-bot", name = title),
        (false, false) => t!("content-unblock-body-person", name = title),
        (false, true) => t!("content-unblock-body-bot", name = title),
    }
}

/// Said once the server has answered, naming who it was about: the row or
/// conversation the user acted on may no longer be where the focus is.
pub fn block_announcement(title: &str, blocking: bool) -> String {
    if blocking {
        t!("content-blocked", name = title)
    } else {
        t!("content-unblocked", name = title)
    }
}

/// The window title and heading of a report, naming what is being reported.
/// A report of the whole chat and a report of three messages are different
/// enough that the difference has to be spoken, not inferred from a count
/// nobody reads out.
pub fn report_window_title(message_count: usize) -> String {
    match message_count {
        0 => t!("content-report-chat-title"),
        count => t!("content-report-messages-title", count = count),
    }
}

/// What the report is about, said once at the top of the dialog so the user
/// knows what leaves the app if they finish the walk.
pub fn report_subject(title: &str, message_count: usize) -> String {
    match message_count {
        0 => t!("content-report-chat-subject", name = title),
        count => t!(
            "content-report-messages-subject",
            name = title,
            count = count
        ),
    }
}

/// The comment box's own name, which says whether the comment is optional.
/// That is the whole difference between a field that must be filled and one
/// that may be skipped — so it belongs in the name a screen reader reads, not
/// only in a disabled button.
pub fn report_comment_label(is_optional: bool) -> String {
    if is_optional {
        t!("content-report-comment-optional")
    } else {
        t!("content-report-comment")
    }
}

/// The sentence under the comment box, which varies by chat kind (a person,
/// a group or a channel).
pub fn report_comment_info(kind: &ChatKind) -> String {
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => {
            t!("content-report-comment-info-person")
        }
        ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false } => {
            t!("content-report-comment-info-group")
        }
        ChatKind::Supergroup { is_channel: true } => t!("content-report-comment-info-channel"),
    }
}

/// Said when the report has reached the moderators. It says two things: it
/// was received, and a person will look at it.
pub fn report_sent() -> String {
    t!("content-report-sent")
}

/// Said when the server answers `reportChatResultMessagesRequired`: the
/// dialog closes and the conversation enters selection mode, which is a
/// change of surface the user cannot see happen.
pub fn report_choose_messages() -> String {
    t!("content-report-choose-messages")
}

/// Human byte size with one decimal above the kilobyte: "1.5 MB", "512
/// bytes" — "1,5 MB", "512 bayt" in Turkish.
pub fn format_size(bytes: i64) -> String {
    const GB: f64 = 1_073_741_824.0;
    const MB: f64 = 1_048_576.0;
    const KB: f64 = 1024.0;
    let value = bytes.max(0) as f64;
    if value >= GB {
        t!("content-size-gb", size = tg_i18n::fixed(value / GB, 1))
    } else if value >= MB {
        t!("content-size-mb", size = tg_i18n::fixed(value / MB, 1))
    } else if value >= KB {
        t!("content-size-kb", size = tg_i18n::fixed(value / KB, 1))
    } else {
        t!("content-size-bytes", count = bytes.max(0))
    }
}

#[cfg(test)]
mod download_text_tests {
    use super::*;
    use tg_core::types::DownloadProgress;

    #[test]
    fn a_download_says_how_far_it_has_come_in_both_languages() {
        let half = DownloadProgress {
            downloaded: 3 * 1_048_576,
            total: 6 * 1_048_576,
        };
        assert_eq!(
            download_progress_text(half),
            "Downloading, 50 percent, 3.0 MB of 6.0 MB"
        );
        let no_size = DownloadProgress {
            downloaded: 2048,
            total: 0,
        };
        assert_eq!(
            download_progress_text(no_size),
            "Downloading, 2.0 KB so far"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                download_progress_text(half),
                "İndiriliyor, yüzde 50, 6,0 MB'ın 3,0 MB'ı"
            );
        });
    }
}

/// The sentences above read in Turkish: counted nouns without a plural,
/// whole sentences where English joins a name to a phrase, and numbers with
/// the Turkish decimal comma.
#[cfg(test)]
mod content_tests {
    use super::*;
    use tg_i18n::with_language;

    fn action(sender: &str, kind: ChatActionKind) -> HeaderAction {
        HeaderAction {
            sender: sender.to_owned(),
            kind,
        }
    }

    #[test]
    fn sizes_use_the_languages_decimal_mark_and_unit() {
        assert_eq!(format_size(1_048_576), "1.0 MB");
        with_language("tr", || {
            assert_eq!(format_size(1_048_576), "1,0 MB");
            assert_eq!(format_size(1_610_612_736), "1,5 GB");
            assert_eq!(format_size(512), "512 bayt");
        });
    }

    #[test]
    fn a_voice_message_is_narrated_in_turkish_in_the_same_order() {
        let content = MessageContent::VoiceNote {
            caption: String::new(),
            file: tg_core::types::FileRef {
                expected_size: 12_800,
                ..Default::default()
            },
            duration: 7,
            is_listened: false,
        };
        with_language("tr", || {
            assert_eq!(content_summary(&content), "Sesli mesaj");
            assert_eq!(
                content_details(&content),
                "Sesli mesaj, Oynatılmadı, 0:07, 12,5 KB"
            );
        });
    }

    #[test]
    fn group_actions_are_whole_turkish_sentences() {
        let one = [action("Ayşe", ChatActionKind::RecordingVoiceNote)];
        let three = [
            action("Ayşe", ChatActionKind::Typing),
            action("Can", ChatActionKind::Typing),
            action("Ece", ChatActionKind::Typing),
        ];
        let group = |actions: &[HeaderAction]| {
            conversation_header_status(ChatKind::BasicGroup, None, None, 12, 3, actions, None, 0)
        };
        with_language("tr", || {
            assert_eq!(group(&one), "Ayşe sesli mesaj kaydediyor");
            assert_eq!(group(&three[..2]), "Ayşe ve Can yazıyor");
            assert_eq!(group(&three), "Ayşe, Can ve 1 kişi daha yazıyor");
            assert_eq!(group(&[]), "12 üye, 3 çevrimiçi");
            // A one-to-one chat names nobody: the title already does.
            assert_eq!(
                conversation_header_status(
                    ChatKind::Private { user_id: 7 },
                    None,
                    None,
                    0,
                    0,
                    &one,
                    None,
                    0
                ),
                "sesli mesaj kaydediyor"
            );
        });
        assert_eq!(group(&three[..2]), "Ayşe and Can are typing");
    }

    #[test]
    fn counted_turkish_nouns_take_no_plural() {
        with_language("tr", || {
            assert_eq!(
                media_result_summary(MediaFilter::Photo, 20, 135),
                "135 fotoğraf içinden 20 tanesi"
            );
            assert_eq!(
                media_result_summary(MediaFilter::Url, 0, 0),
                "Bu sohbette bağlantı yok"
            );
            assert_eq!(
                chat_member_summary(5, 20, true),
                "20 abone içinden 5 tanesi"
            );
            assert_eq!(reaction_label("👍", 3, true), "👍: 3 tepki, sizinki dahil");
            assert_eq!(self_destruct_timer_label(2 * 60 * 60), "2 saat");
            assert_eq!(self_destruct_timer_label(0), "Kapalı");
            assert_eq!(
                not_savable_sentence(2),
                "Bu mesajlar korumalı, kopyalanamaz veya kaydedilemez"
            );
        });
        // The acronym keeps its capitals inside a sentence, as the filter's
        // own name "GIFs" does.
        assert_eq!(
            media_result_summary(MediaFilter::Animation, 0, 0),
            "No GIFs in this chat"
        );
        assert_eq!(media_result_summary(MediaFilter::Animation, 1, 1), "1 GIF");
    }

    #[test]
    fn subscription_periods_choose_their_turkish_form() {
        with_language("tr", || {
            assert_eq!(
                star_subscription_renewal(2_592_000),
                "Abonelik her ay yenilenir."
            );
            assert_eq!(
                star_subscription_renewal(3 * 2_592_000),
                "Abonelik 3 ayda bir yenilenir."
            );
            assert_eq!(
                star_subscription_renewal(45),
                "Abonelik 45 saniyede bir yenilenir."
            );
        });
    }

    #[test]
    fn reports_name_their_subject_in_turkish() {
        with_language("tr", || {
            assert_eq!(report_window_title(0), "Sohbeti şikâyet et");
            assert_eq!(report_window_title(1), "Mesajı şikâyet et");
            assert_eq!(report_window_title(3), "3 mesajı şikâyet et");
            assert_eq!(
                report_subject("Kitap Kulübü", 1),
                "Kitap Kulübü sohbetindeki bir mesaj Telegram moderatörlerine şikâyet ediliyor."
            );
        });
        assert_eq!(report_window_title(3), "Report 3 messages");
    }

    #[test]
    fn speeds_and_categories_read_in_turkish() {
        assert_eq!(playback_speed_label(0.25), "0.25×");
        with_language("tr", || {
            assert_eq!(playback_speed_label(1.25), "1,25×");
            assert_eq!(playback_speed_label(2.0), "2×");
            assert_eq!(playback_speed_announcement(1.5), "Hız: 1,5 kat");
            assert_eq!(volume_announcement(0.5), "Ses: yüzde 50");
            assert_eq!(
                emoji_category_announcement(0),
                "İfadeler ve insanlar, 48 emoji"
            );
        });
    }
}

/// Chat-list row narration. Drafts are spoken ("Draft: …") when they
/// exist, matching the visual cell.
pub fn chat_row_label(chat: &Chat, facts: &ChatRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(10);

    // Identity block.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        parts.push(t!("chats-row-secret"));
    }
    let title = chat_display_title(chat, facts);
    if facts.is_saved_messages {
        parts.push(title);
    } else {
        match &chat.kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => {
                if facts.is_bot {
                    parts.push(t!("chats-row-bot", title = title));
                } else {
                    parts.push(title);
                }
            }
            ChatKind::BasicGroup => parts.push(t!("chats-row-group", title = title)),
            ChatKind::Supergroup { is_channel: true } => {
                parts.push(t!("chats-row-channel", title = title));
            }
            ChatKind::Supergroup { is_channel: false } => {
                parts.push(t!("chats-row-group", title = title));
            }
        }
    }
    if facts.is_online {
        parts.push(t!("chats-row-online"));
    }

    // Badges.
    if chat.unread_count > 0 {
        parts.push(t!("chats-row-unread", count = chat.unread_count));
    } else if chat.is_marked_as_unread {
        parts.push(t!("chats-row-marked-unread"));
    }
    if chat.unread_mention_count > 0 {
        parts.push(t!("chats-row-mentions", count = chat.unread_mention_count));
    }
    if chat.unread_reaction_count > 0 {
        parts.push(t!("chats-row-new-reactions"));
    }
    if chat.is_muted {
        parts.push(t!("chats-row-muted"));
    }

    // Preview: draft wins over last message, on screen as in speech, so the
    // two never disagree; secret chats never speak content.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        // No content for a secret chat — the row says where the key exchange
        // has got to instead.
        if let Some(secret) = &facts.secret_chat {
            parts.push(secret_chat_state_label(
                secret.state,
                secret.is_outbound,
                &chat_display_title(chat, facts),
            ));
        }
    } else if let Some(draft) = &chat.draft {
        parts.push(t!(
            "chats-row-draft",
            text = trim_preview(&draft_text(draft), 80)
        ));
    } else if let Some(last) = &chat.last_message {
        let summary = trim_preview(&content_summary(&last.content), 80);
        if facts.last_is_own {
            parts.push(t!("chats-row-from-you", text = summary));
        } else if facts.last_sender_name.is_empty() {
            parts.push(summary);
        } else {
            parts.push(t!(
                "chats-row-from",
                name = facts.last_sender_name.as_str(),
                text = summary
            ));
        }
    }

    // Date.
    if let Some(last) = &chat.last_message {
        parts.push(relative_time(last.date, now_unix));
    }

    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// A chat row's visible second line, by the narration's own rule: a draft
/// wins over the last message, and a secret chat never shows content — on
/// screen as in speech. A secret chat's text sitting in the chat list would
/// be read over a shoulder from across the room; the row shows where the key
/// exchange has got to instead.
pub fn chat_row_preview(chat: &Chat, facts: &ChatRowFacts) -> String {
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        return facts
            .secret_chat
            .as_ref()
            .map(|secret| {
                secret_chat_state_label(
                    secret.state,
                    secret.is_outbound,
                    &chat_display_title(chat, facts),
                )
            })
            .unwrap_or_default();
    }
    if let Some(draft) = &chat.draft {
        return t!("chats-row-draft", text = draft_text(draft));
    }
    chat.last_message
        .as_ref()
        .map(|last| content_summary(&last.content))
        .unwrap_or_default()
}

/// Facts a message row needs beyond the `Message`, resolved by the caller.
#[derive(Debug, Clone, Default)]
pub struct MessageRowFacts {
    /// Sender display name; empty when not informative (outgoing, 1:1).
    pub sender_name: String,
    /// "Replying to {name}" target name (empty = no reply or unresolved).
    pub reply_sender: String,
    /// Trimmed reply-target preview (a11y improvement §8.3).
    pub reply_preview: String,
    /// Own message already read by the recipient
    /// (`id <= chat.last_read_outbox_message_id`).
    pub is_read_by_recipient: bool,
    /// The person or chat a forwarded message first came from, as the store
    /// names them (`Store::forward_source_name`); empty when unknown.
    pub forward_source: String,
}

/// Where a forwarded message came from: "Forwarded from" the person or chat
/// it was first sent from, then who signed it in a chat that signs its
/// messages. The signer is never named as the source. `source` is the name
/// the store gives the origin's person or chat (`Store::forward_source_name`).
pub fn forward_label(origin: &tg_core::types::ForwardOrigin, source: &str) -> String {
    let source = tg_core::text::sanitize_spoken(source);
    let author = forward_author(origin);
    match (source.trim().is_empty(), author.is_empty()) {
        (true, _) => t!("chats-message-forwarded"),
        (false, true) => t!("chats-message-forwarded-from", name = source),
        (false, false) => t!(
            "chats-message-forwarded-from-by",
            name = source,
            author = author
        ),
    }
}

/// The signature of whoever wrote a forwarded post, cleaned for speech;
/// empty where there is none.
pub fn forward_author(origin: &tg_core::types::ForwardOrigin) -> String {
    match origin {
        tg_core::types::ForwardOrigin::Chat {
            author_signature, ..
        } => tg_core::text::sanitize_spoken(author_signature)
            .trim()
            .to_owned(),
        _ => String::new(),
    }
}

/// Message row narration, composed in a fixed order: sender → reply →
/// forward → content → comments (a channel post) → pinned → edited →
/// sending state or time → delivery (an outgoing message outside a channel).
pub fn message_row_label(msg: &Message, facts: &MessageRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(8);

    if !facts.sender_name.is_empty() {
        parts.push(facts.sender_name.clone());
    }
    if msg.reply_to.is_some() {
        let preview = if facts.reply_preview.is_empty() {
            String::new()
        } else {
            trim_preview(&tg_core::text::sanitize_spoken(&facts.reply_preview), 60)
        };
        let sender = facts.reply_sender.as_str();
        parts.push(match (sender.is_empty(), preview.is_empty()) {
            (true, true) => t!("chats-message-reply"),
            (true, false) => t!("chats-message-reply-preview", preview = preview),
            (false, true) => t!("chats-message-reply-to", name = sender),
            (false, false) => t!(
                "chats-message-reply-to-preview",
                name = sender,
                preview = preview
            ),
        });
    }
    if let Some(origin) = &msg.forward_origin {
        parts.push(forward_label(origin, &facts.forward_source));
    }

    parts.push(content_details(&msg.content));

    if msg.is_channel_post {
        if let Some(reply_info) = &msg.reply_info {
            parts.push(comments_label(reply_info.reply_count));
        }
    }

    if msg.is_pinned {
        parts.push(t!("chats-message-pinned"));
    }
    if msg.edit_date > 0 {
        parts.push(t!("chats-message-edited"));
    }

    match &msg.sending_state {
        SendingState::Pending => parts.push(t!("chats-message-sending")),
        SendingState::Failed { error, can_retry } => {
            parts.push(match (error.is_empty(), can_retry) {
                (true, true) => t!("chats-message-failed"),
                (false, true) => t!("chats-message-failed-error", error = error.as_str()),
                (true, false) => t!("chats-message-failed-no-retry"),
                (false, false) => t!(
                    "chats-message-failed-error-no-retry",
                    error = error.as_str()
                ),
            })
        }
        SendingState::Sent => {
            let when = When::of(msg.date, now_unix);
            // Without a time there is no time phrase: a bare "sent" is true
            // of every message that is not sending or failed.
            if !matches!(when, When::Unknown) {
                parts.push(if msg.is_outgoing {
                    t!(
                        "chats-message-sent",
                        when = when.key(),
                        time = when.time(),
                        date = when.date()
                    )
                } else {
                    t!(
                        "chats-message-received",
                        when = when.key(),
                        time = when.time(),
                        date = when.date()
                    )
                });
            }
            // Delivery state comes last, after the text and the time.
            // Announcing "Unread" up front, before the message itself, would
            // put bookkeeping ahead of content on every unacknowledged
            // message.
            if msg.is_outgoing && !msg.is_channel_post {
                parts.push(if facts.is_read_by_recipient {
                    t!("chats-message-seen")
                } else {
                    t!("chats-message-not-seen")
                });
            }
        }
    }

    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// Draft-restored announcement.
pub fn draft_restored_announcement(draft: &Draft) -> String {
    t!(
        "chats-row-draft",
        text = trim_preview(&draft_text(draft), 40)
    )
}

/// A draft's text as the chat list and announcements speak it. The store
/// keeps it verbatim (its entities index into it) and it may have been
/// typed or pasted on another device, so it is filtered here as a message
/// body is.
fn draft_text(draft: &Draft) -> String {
    tg_core::text::sanitize_spoken(&draft.text.text)
}

/// Human date separator text ("Today", "Yesterday", "12 March 2026").
pub fn date_separator_label(day: i64, now_unix: i64) -> String {
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => t!("chats-day-today"),
        1 => t!("chats-day-yesterday"),
        _ => format_day(day),
    }
}

/// Human short time for a same-day timestamp, or a date otherwise.
pub fn relative_time(unix: i64, now_unix: i64) -> String {
    match When::of(unix, now_unix) {
        When::Unknown => String::new(),
        When::Today(time) => t!("chats-time-today", time = time),
        When::Yesterday(time) => t!("chats-time-yesterday", time = time),
        When::Date { date, .. } => date,
    }
}

/// Which of `relative_time`'s cases a moment falls in, with what that case
/// says: the clock today and yesterday, the full date before or after that.
///
/// A sentence that carries the time inside it (a message row's "sent at …", a
/// scheduled video chat) takes the case as a Fluent selector, so each language
/// words every case as a whole phrase. The date case keeps the clock too: a
/// message row says only the date, but a scheduled video chat needs the hour
/// it starts at.
enum When {
    /// `unix <= 0`: TDLib gave no time. A message row leaves its time out
    /// rather than say "sent" and nothing.
    Unknown,
    Today(String),
    Yesterday(String),
    Date {
        date: String,
        time: String,
    },
}

impl When {
    fn of(unix: i64, now_unix: i64) -> When {
        if unix <= 0 {
            return When::Unknown;
        }
        let day = tg_core::history::local_day(unix);
        let today = tg_core::history::local_day(now_unix);
        match today - day {
            0 => When::Today(format_clock(unix)),
            1 => When::Yesterday(format_clock(unix)),
            _ => When::Date {
                date: format_day(day),
                time: format_clock(unix),
            },
        }
    }

    /// The selector value: `unknown`, `today`, `yesterday` or `date`.
    fn key(&self) -> &'static str {
        match self {
            When::Unknown => "unknown",
            When::Today(_) => "today",
            When::Yesterday(_) => "yesterday",
            When::Date { .. } => "date",
        }
    }

    /// The clock, for every known moment.
    fn time(&self) -> String {
        match self {
            When::Today(time) | When::Yesterday(time) | When::Date { time, .. } => time.clone(),
            When::Unknown => String::new(),
        }
    }

    /// The full date, before yesterday or after today; empty otherwise.
    fn date(&self) -> String {
        match self {
            When::Date { date, .. } => date.clone(),
            When::Unknown | When::Today(_) | When::Yesterday(_) => String::new(),
        }
    }
}

/// The time printed beside a chat in the chat list, the way a messaging app
/// prints it: the clock today, "Yesterday", the weekday within the week, then
/// the date — without the year while it is this year's.
///
/// Visual only. The row's narration keeps `relative_time`, which is the same
/// fact said in full; this is the short form that fits beside a title.
pub fn chat_row_time(unix: i64, now_unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let day = tg_core::history::local_day(unix);
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => format_clock(unix),
        1 => t!("chats-day-yesterday"),
        // Day 0 of the ordinal is 1 January 1970, a Thursday.
        2..=6 => short_weekday_name((day + 3).rem_euclid(7)),
        _ => {
            let Some(local) = tg_core::localtime::local_time(unix) else {
                return String::new();
            };
            let this_year = tg_core::localtime::local_time(now_unix).map(|now| now.year);
            let month = short_month_name(local.month);
            if this_year == Some(local.year) {
                t!("chats-row-time-day-month", day = local.day, month = month)
            } else {
                t!(
                    "chats-row-time-full-date",
                    day = local.day,
                    month = month,
                    year = local.year
                )
            }
        }
    }
}

/// The time inside a message bubble: only the clock, because the date
/// separator above the message already says which day it is. An edited
/// message says so in front of it.
///
/// Visual only; the narration says the time and the edit in full.
pub fn bubble_time(date: i64, edited: bool) -> String {
    if date <= 0 {
        return String::new();
    }
    if edited {
        t!("chats-bubble-time-edited", time = format_clock(date))
    } else {
        format_clock(date)
    }
}

/// The delivery mark after an outgoing message's time: one tick once the
/// server has it, two once the other side has read it. Visual only — the
/// narration says "seen" or "not seen".
pub fn delivery_mark(seen: bool) -> &'static str {
    if seen {
        "✓✓"
    } else {
        "✓"
    }
}

/// What precedes a chat row's preview, painted apart from the text so the
/// eye finds whose message it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewPrefix {
    /// An unsent draft, which takes the preview's place.
    Draft,
    /// The last message is this account's own.
    You,
    /// The last message is someone else's, in a group.
    Sender(String),
}

impl PreviewPrefix {
    pub fn label(&self) -> String {
        match self {
            PreviewPrefix::Draft => t!("chats-preview-prefix-draft"),
            PreviewPrefix::You => t!("chats-preview-prefix-you"),
            PreviewPrefix::Sender(name) => t!("chats-preview-prefix-sender", name = name.as_str()),
        }
    }
}

/// The visual preview of a chat row, split into who and what.
///
/// Follows the narration's rule — a draft wins over the last message, and a
/// secret chat never shows content — and the same facts decide the prefix
/// that the narration words as "From you:" or "From {name}:".
pub fn chat_row_preview_parts(
    chat: &Chat,
    facts: &ChatRowFacts,
) -> (Option<PreviewPrefix>, String) {
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        return (None, chat_row_preview(chat, facts));
    }
    if let Some(draft) = &chat.draft {
        return (Some(PreviewPrefix::Draft), draft_text(draft));
    }
    let Some(last) = &chat.last_message else {
        return (None, String::new());
    };
    let prefix = if last.is_service {
        None
    } else if facts.last_is_own && !facts.is_saved_messages {
        Some(PreviewPrefix::You)
    } else if !facts.last_sender_name.is_empty() {
        Some(PreviewPrefix::Sender(tg_core::text::sanitize_spoken(
            &facts.last_sender_name,
        )))
    } else {
        None
    };
    (prefix, content_summary(&last.content))
}

/// The chat list's short weekday, 0 being Monday.
fn short_weekday_name(weekday: i64) -> String {
    match weekday {
        0 => t!("chats-weekday-short-monday"),
        1 => t!("chats-weekday-short-tuesday"),
        2 => t!("chats-weekday-short-wednesday"),
        3 => t!("chats-weekday-short-thursday"),
        4 => t!("chats-weekday-short-friday"),
        5 => t!("chats-weekday-short-saturday"),
        _ => t!("chats-weekday-short-sunday"),
    }
}

fn format_clock(unix: i64) -> String {
    let (h, m) = local_hm(unix);
    format!("{h:02}:{m:02}")
}

fn local_hm(unix: i64) -> (i64, i64) {
    tg_core::localtime::local_time(unix).map_or((0, 0), |local| (local.hour, local.minute))
}

/// A month's full name, 1 being January; empty outside 1–12.
fn month_name(month: u32) -> String {
    match month {
        1 => t!("chats-month-january"),
        2 => t!("chats-month-february"),
        3 => t!("chats-month-march"),
        4 => t!("chats-month-april"),
        5 => t!("chats-month-may"),
        6 => t!("chats-month-june"),
        7 => t!("chats-month-july"),
        8 => t!("chats-month-august"),
        9 => t!("chats-month-september"),
        10 => t!("chats-month-october"),
        11 => t!("chats-month-november"),
        12 => t!("chats-month-december"),
        _ => String::new(),
    }
}

/// A month's short name for the chat list, 1 being January; empty outside
/// 1–12. Its own message per month rather than a slice of the full name.
fn short_month_name(month: u32) -> String {
    match month {
        1 => t!("chats-month-short-january"),
        2 => t!("chats-month-short-february"),
        3 => t!("chats-month-short-march"),
        4 => t!("chats-month-short-april"),
        5 => t!("chats-month-short-may"),
        6 => t!("chats-month-short-june"),
        7 => t!("chats-month-short-july"),
        8 => t!("chats-month-short-august"),
        9 => t!("chats-month-short-september"),
        10 => t!("chats-month-short-october"),
        11 => t!("chats-month-short-november"),
        12 => t!("chats-month-short-december"),
        _ => String::new(),
    }
}

fn format_day(day: i64) -> String {
    // Name the calendar date from the local day ordinal. Noon rather than
    // midnight, which a daylight-saving jump can move onto the day before.
    let Some(local) = tg_core::localtime::local_time(tg_core::localtime::midday_of(day)) else {
        return String::new();
    };
    t!(
        "chats-date",
        day = local.day,
        month = month_name(local.month),
        year = local.year
    )
}

fn trim_preview(text: &str, max_chars: usize) -> String {
    // A channel post can be thousands of characters and this runs for every
    // visible chat row, so it copies once and stops one character past the
    // limit rather than flattening, counting and re-collecting the whole
    // string three times over.
    let mut preview = String::with_capacity(text.len().min(max_chars * 4 + 4));
    let mut chars = text.chars();
    for c in chars.by_ref().take(max_chars) {
        preview.push(if c == '\n' { ' ' } else { c });
    }
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}

// -- Bots -----------------------------------------------------------------

/// Accessible name for one entry of a message's link list.
///
/// A bot's "Click here" says nothing about where it goes, so the host is
/// appended — but only when the label does not already contain it, because
/// "example.com, example.com" is worse than either half. The role on the row
/// says "link"; this must not repeat that.
pub fn message_link_label(link: &MessageLink) -> String {
    // Cut from the body's exact code units (entity offsets are UTF-16 into
    // it), so it is cleaned here, where it becomes a label.
    let label = tg_core::text::sanitize_spoken(&link.label);
    match &link.action {
        // A `tg://user?id=` link opens a person's chat like a mention does;
        // its "host" would be the word "user".
        LinkAction::Open(url) if tg_core::links::link_user_id(url).is_some() => {
            t!("chats-link-open-chat", name = label)
        }
        LinkAction::Open(url) => {
            if label_reveals_target(&label, url) {
                label
            } else {
                format!("{label}, {}", link_host(url))
            }
        }
        LinkAction::Mention(username) => t!("chats-link-open-chat", name = username.as_str()),
        LinkAction::MentionUser(_) => t!("chats-link-open-chat", name = label),
        LinkAction::Email(address) => t!("chats-link-email", address = address.as_str()),
        LinkAction::Phone(number) => t!("chats-link-phone", number = number.as_str()),
        LinkAction::Command(command) => t!("chats-link-command", command = command.as_str()),
    }
}

/// Accessible name for one button of a bot menu. The row already carries the
/// button role, so the name is the button's own text plus — only where the
/// button does something other than talk to the bot — what it will do.
pub fn menu_button_label(button: &MenuButton) -> String {
    let text = tg_core::text::sanitize_spoken(&button.text);
    match &button.action {
        ButtonAction::Url(url) => {
            if label_reveals_target(&text, url) {
                text
            } else {
                t!(
                    "chats-button-opens-host",
                    text = text,
                    host = link_host(url)
                )
            }
        }
        ButtonAction::Copy(_) => t!("chats-button-copies", text = text),
        ButtonAction::User(_) => t!("chats-button-opens-chat", text = text),
        ButtonAction::Buy => t!("chats-button-checkout", text = text),
        ButtonAction::WebApp(_) | ButtonAction::KeyboardWebApp { .. } => {
            t!("chats-button-mini-app", text = text)
        }
        ButtonAction::Unsupported(_) => t!("chats-button-unsupported", text = text),
        // A callback or a text button simply does what it says.
        ButtonAction::Callback(_) | ButtonAction::SendText(_) => text,
    }
}

/// Names the region that holds a message's buttons and links, and says how
/// it is worked — it is one Tab stop, and its rows are reached with the
/// arrows rather than by tabbing on.
pub fn bot_items_region_label() -> String {
    t!("chats-bot-items-region")
}

pub fn bot_items_region_description() -> String {
    t!("chats-bot-items-region-description")
}

/// One row of the `/` command popup: the command as it would be typed, then
/// what the bot says it does. Bots often leave the description empty, and an
/// empty half must not become a trailing comma.
pub fn bot_command_label(command: &BotCommand) -> String {
    let description = command.description.trim();
    if description.is_empty() {
        command.typed()
    } else {
        format!("{}, {description}", command.typed())
    }
}

/// One row of the `@` popup: full name and the primary username when one is
/// available. The row role supplies the list semantics, so the label does
/// not repeat "user" or "mention".
pub fn mention_candidate_label(candidate: &MentionCandidate) -> String {
    let name = candidate.full_name();
    match candidate.usernames.first() {
        Some(username) if !username.is_empty() => format!("{name}, @{username}"),
        _ => name,
    }
}

pub fn mention_popup_announcement(matches: usize) -> String {
    t!("chats-mention-popup", count = matches)
}

pub fn mention_selection_announcement(
    candidate: &MentionCandidate,
    total: Option<usize>,
) -> String {
    let label = mention_candidate_label(candidate);
    match total {
        Some(count) => format!("{}. {label}", mention_popup_announcement(count)),
        None => label,
    }
}

/// Spoken when the `/` popup opens or narrows, because the list appears below
/// the message box where a screen reader has no reason to look.
pub fn command_popup_announcement(matches: usize) -> String {
    t!("chats-command-popup", count = matches)
}

/// Spoken when a bot replaces its menu under the user — the case a
/// button-driven bot creates on every press.
///
/// Focus is already inside the menu, so the screen reader has no event of its
/// own to report: the rows changed, not the focus. One utterance carries that
/// the menu changed, how big it is now, and what is under the cursor.
pub fn menu_updated_announcement(count: usize, focused: &str) -> String {
    t!("chats-menu-updated", count = count, focused = focused)
}

/// Spoken every time the `/` list's selection moves.
///
/// Focus stays in the message box, so the screen reader has no row to read by
/// itself — this is the only thing the user hears. `total` is set just once,
/// when the list opens or narrows, so the size is stated without repeating it
/// on every arrow press.
pub fn command_selection_announcement(command: &BotCommand, total: Option<usize>) -> String {
    let label = bot_command_label(command);
    match total {
        Some(count) => format!("{}. {label}", command_popup_announcement(count)),
        None => label,
    }
}

/// What a bot answered to a pressed button. An empty answer is not silence:
/// the press succeeded and the bot chose to reply by other means, and the
/// user needs to know the button did something.
pub fn callback_answer_announcement(text: &str) -> String {
    // The bot wrote it: filtered like every other string a bot chooses.
    let text = tg_core::text::sanitize_spoken(text);
    let text = text.trim();
    if text.is_empty() {
        t!("chats-callback-sent")
    } else {
        text.to_owned()
    }
}

// -- Attaching ------------------------------------------------------------

/// Why the poll cannot be created yet. Spoken by the dialog's status line and
/// shown beside the Create button, so the same sentence covers both.
pub fn poll_problem_message(problem: PollProblem) -> String {
    match problem {
        PollProblem::NoQuestion => t!("chats-poll-no-question"),
        PollProblem::QuestionTooLong => t!("chats-poll-question-too-long"),
        PollProblem::TooFewOptions => t!("chats-poll-too-few-options"),
        PollProblem::TooManyOptions => t!("chats-poll-too-many-options"),
        PollProblem::OptionTooLong => t!("chats-poll-option-too-long"),
        PollProblem::DuplicateOption => t!("chats-poll-duplicate-option"),
    }
}

/// Spoken once an attachment has been handed to TDLib. It says *sending*,
/// not *sent*: the upload has only started, and the message row's own
/// delivery state reports the rest. `as_photo` is whether it goes as a
/// compressed photo rather than a file.
pub fn attachment_sending(as_photo: bool, file_name: &str) -> String {
    match (as_photo, file_name.is_empty()) {
        (true, true) => t!("chats-sending-photo"),
        (true, false) => t!("chats-sending-photo-named", name = file_name),
        (false, true) => t!("chats-sending-file"),
        (false, false) => t!("chats-sending-file-named", name = file_name),
    }
}

// -- Accounts -------------------------------------------------------------
//
// The account menu is a set of radio menu items, so the label must not say
// which one is current: the role already carries that, and baking it in makes
// a screen reader say "checked" twice. `position` is the 1-based place in the
// menu, used only when there is no name to say instead.

/// What one account is called in the account menu.
pub fn account_menu_label(record: &AccountRecord, position: usize) -> String {
    let ordinal = position + 1;
    if !record.is_authorized() {
        return t!("chats-account-not-signed-in", number = ordinal);
    }
    let name = record.name.trim();
    if name.is_empty() {
        // Authorized but `getMe` has not answered yet, or the account has no
        // name at all: the phone number is the only thing that identifies it.
        if record.phone.is_empty() {
            t!("chats-account-numbered", number = ordinal)
        } else {
            t!(
                "chats-account-numbered-phone",
                number = ordinal,
                phone = record.phone.as_str()
            )
        }
    } else {
        name.to_owned()
    }
}

/// Spoken when the shell finishes switching accounts. Says the destination
/// rather than "switched", because the destination is the thing the user
/// cannot otherwise perceive.
pub fn account_switch_announcement(record: &AccountRecord, position: usize) -> String {
    t!(
        "chats-account-switched",
        account = account_menu_label(record, position)
    )
}

/// The name or, failing that, the phone number an announcement about an
/// account calls it by; `None` when it has neither.
fn account_called(record: &AccountRecord) -> Option<&str> {
    [record.name.trim(), record.phone.trim()]
        .into_iter()
        .find(|text| !text.is_empty())
}

/// Spoken when an account is signed out — including from another device,
/// which is the case that has no other signal at all.
///
/// Names the account, because with more than one configured the question the
/// user has is *which*, and says the database is gone because that is not
/// recoverable and nothing else will mention it.
pub fn account_signed_out_announcement(record: &AccountRecord) -> String {
    match account_called(record) {
        Some(account) => t!("chats-account-signed-out", account = account),
        None => t!("chats-account-signed-out-unnamed"),
    }
}

/// Said after [`account_signed_out_announcement`] when that deletion could
/// not be carried out, so the sentence the user heard is not left standing.
pub fn account_files_kept_announcement(record: &AccountRecord) -> String {
    match account_called(record) {
        Some(account) => t!("chats-account-files-kept", account = account),
        None => t!("chats-account-files-kept-unnamed"),
    }
}

/// The Settings row describing whether this account's message database is
/// encrypted on disk, and the sentence spoken once when it is not.
///
/// Says what it protects rather than naming a mechanism: what is at stake is
/// that anything able to read the file gets the account without a password
/// or a login code, and two-factor verification does not cover a session that
/// is already established.
pub fn storage_protection_status(protection: &tg_core::types::StorageProtection) -> String {
    match protection {
        tg_core::types::StorageProtection::Unknown => t!("chats-storage-checking"),
        tg_core::types::StorageProtection::Encrypted => t!("chats-storage-encrypted"),
        tg_core::types::StorageProtection::Unencrypted(reason) => {
            t!("chats-storage-unencrypted", reason = reason.as_str())
        }
    }
}

/// Spoken once when the message database could not be encrypted. Urgent,
/// because it changes what losing the device costs and nothing else says so.
pub fn storage_unprotected_announcement(reason: &str) -> String {
    t!("chats-storage-unprotected", reason = reason)
}

/// The sign-in steps' Change phone number button: which number this sign-in
/// is for, so a typo is heard before a code is waited for in vain.
pub fn change_phone_number_description(number: &str) -> String {
    let number = number.trim();
    if number.is_empty() {
        t!("chats-change-phone-description")
    } else {
        t!("chats-change-phone-description-number", number = number)
    }
}

/// Why this account's message database cannot be opened — the sign-in
/// screen's message in place of "Connecting to Telegram…", spoken once and
/// carried by its Try again button. Each refusal names its own cause.
pub fn database_refusal(refusal: &tg_core::types::DatabaseRefusal) -> String {
    use tg_core::keystore::StoreProblem;
    use tg_core::types::DatabaseRefusal;
    match refusal {
        DatabaseRefusal::KeyMissing => t!("chats-database-key-missing"),
        DatabaseRefusal::KeyWrong => t!("chats-database-key-wrong"),
        DatabaseRefusal::KeyUnreadable(StoreProblem::Missing) => t!("chats-database-no-store"),
        DatabaseRefusal::KeyUnreadable(StoreProblem::Locked) => t!("chats-database-store-locked"),
        DatabaseRefusal::KeyUnreadable(StoreProblem::Unreadable) => {
            t!("chats-database-key-unreadable")
        }
        DatabaseRefusal::Failed(error) => t!("chats-database-failed", error = error.as_str()),
    }
}

/// What setting the database aside does, said before it is done.
pub fn database_set_aside_description() -> String {
    t!("chats-database-set-aside-description")
}

/// Said once the database has been set aside.
pub fn database_set_aside_done(kept: &str) -> String {
    t!("chats-database-set-aside-done", path = kept)
}

/// Said when it could not be, and nothing moved.
pub fn database_set_aside_failed(reason: &str) -> String {
    t!("chats-database-set-aside-failed", reason = reason)
}

// -- Handing a file or a link to the desktop --------------------------------

/// The question asked before a file the desktop would *run* is opened.
///
/// Names the extension, because that is the whole of what is being decided
/// and it is the part a sender chose. A message that reads like a document
/// can carry a `.desktop` entry, and the autostart directory is one confirmed
/// save away from code at the next login.
pub fn open_risky_file_question(file_name: &str, risk: tg_core::launch::FileRisk) -> String {
    match risk {
        tg_core::launch::FileRisk::Executable => {
            t!("chats-risky-file-question", name = file_name)
        }
        tg_core::launch::FileRisk::LocalWebPage => {
            t!("chats-risky-page-question", name = file_name)
        }
    }
}

/// The body of that question: what will happen, in one sentence.
pub fn open_risky_file_detail(risk: tg_core::launch::FileRisk) -> String {
    match risk {
        tg_core::launch::FileRisk::Executable => t!("chats-risky-file-detail"),
        tg_core::launch::FileRisk::LocalWebPage => t!("chats-risky-page-detail"),
    }
}

/// Said when a risky file is opened somewhere no question can be asked. It
/// refuses rather than warns, and says the way to get at the file anyway.
pub fn open_risky_file_refusal(file_name: &str) -> String {
    t!("chats-risky-file-refusal", name = file_name)
}

/// The question asked before a URI with a scheme this client does not vouch
/// for reaches the desktop. The whole URI is spoken, because the label the
/// user activated may say nothing about where it goes.
pub fn open_uri_question(uri: &str) -> String {
    t!("chats-uri-question", uri = uri)
}

/// The body of that question.
pub fn open_uri_detail(uri: &str) -> String {
    let scheme = uri.split_once(':').map(|(s, _)| s).unwrap_or(uri);
    t!("chats-uri-detail", scheme = scheme)
}

/// Shown and spoken when the account cap stops another sign-in.
pub fn accounts_full_message(max_accounts: usize) -> String {
    t!("chats-accounts-full", count = max_accounts)
}

/// The Cancel control on the sign-in screen of an account being added: it
/// names the account it would return to, so the way out is unambiguous.
pub fn cancel_new_account_label(returning_to: &AccountRecord, position: usize) -> String {
    t!(
        "chats-cancel-new-account",
        account = account_menu_label(returning_to, position)
    )
}

// ---------------------------------------------------------------------------
// Group calls (video chats)
// ---------------------------------------------------------------------------

/// Why a group call window closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupCallEnd {
    Left,
    EndedForEveryone,
    Disconnected,
}

/// The label of the chat's video-chat control, which is also its accessible
/// name: the control's whole meaning changes with the call's state, so the
/// name has to carry the state rather than a static "Video chat".
pub fn video_chat_entry_label(entry: &VideoChatEntry, now_unix: i64) -> Option<String> {
    Some(match entry {
        VideoChatEntry::None => return None,
        VideoChatEntry::Start { is_channel: true } => t!("chats-video-chat-start-stream"),
        VideoChatEntry::Start { is_channel: false } => t!("chats-video-chat-start"),
        VideoChatEntry::Join {
            participant_count, ..
        } => match participant_count {
            0 => t!("chats-video-chat-join"),
            count => t!("chats-video-chat-join-count", count = *count),
        },
        VideoChatEntry::Scheduled {
            start_date,
            can_start,
            notification_enabled,
            ..
        } => {
            let when = When::of(*start_date, now_unix);
            let (key, time, date) = (when.key(), when.time(), when.date());
            if *can_start {
                t!(
                    "chats-video-chat-scheduled-start",
                    when = key,
                    time = time,
                    date = date
                )
            } else if *notification_enabled {
                t!(
                    "chats-video-chat-scheduled-notified",
                    when = key,
                    time = time,
                    date = date
                )
            } else {
                t!(
                    "chats-video-chat-scheduled-notify",
                    when = key,
                    time = time,
                    date = date
                )
            }
        }
        VideoChatEntry::Return { .. } => t!("chats-video-chat-return"),
    })
}

/// "3 participants", with the singular TDLib's count needs.
pub fn participant_phrase(count: i64) -> String {
    t!("chats-participants", count = count)
}

/// The call window's status line: what the connection is doing, then who is
/// in the call. Connection comes first because it is the thing that decides
/// whether anything else in the window means anything yet.
pub fn group_call_status(
    connecting: bool,
    title: &str,
    participant_count: i64,
    speaking: &[String],
) -> String {
    let mut parts = Vec::new();
    if connecting {
        parts.push(t!("chats-call-connecting"));
    }
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    parts.push(participant_phrase(participant_count));
    match speaking {
        [] => {}
        [one] => parts.push(t!("chats-call-speaking-one", name = one.as_str())),
        many => parts.push(t!("chats-call-speaking-many", names = many.join(", "))),
    }
    parts.join(", ")
}

/// One participant row, read as a single node.
///
/// Order is fixed and mirrors the message-row rule: who, then what they are
/// doing, then what was done to them. "Muted by admin" outranks "muted",
/// because it is the one the user cannot undo.
pub fn group_call_participant_label(name: &str, participant: &GroupCallParticipant) -> String {
    let mut parts = vec![if participant.is_current_user {
        t!("chats-participant-you", name = name)
    } else {
        name.to_owned()
    }];
    if participant.is_speaking {
        parts.push(t!("chats-participant-speaking"));
    } else if participant.is_muted_for_all_users && !participant.can_unmute_self {
        parts.push(t!("chats-participant-muted-by-admin"));
    } else if participant.is_muted_for_all_users {
        parts.push(t!("chats-participant-muted"));
    } else {
        parts.push(t!("chats-participant-listening"));
    }
    if participant.is_hand_raised {
        parts.push(t!("chats-participant-hand-raised"));
    }
    if !participant.bio.is_empty() {
        parts.push(participant.bio.clone());
    }
    parts.join(", ")
}

/// The mute button's label. It names what pressing it does, except where it
/// cannot do anything — a user an administrator has silenced is told so, and
/// the button raises a hand instead.
pub fn self_mute_label(state: SelfMuteState) -> String {
    match state {
        SelfMuteState::Unmuted => t!("chats-self-mute"),
        SelfMuteState::Muted => t!("chats-self-unmute"),
        SelfMuteState::MutedByAdmin { hand_raised: false } => t!("chats-self-muted-ask"),
        SelfMuteState::MutedByAdmin { hand_raised: true } => t!("chats-self-muted-hand-raised"),
    }
}

/// Spoken when the microphone state changes. This is `Class::Info`: the user
/// has no other way to tell whether they are live.
pub fn self_mute_announcement(state: SelfMuteState) -> String {
    match state {
        SelfMuteState::Unmuted => t!("chats-microphone-on"),
        SelfMuteState::Muted => t!("chats-microphone-off"),
        SelfMuteState::MutedByAdmin { hand_raised: false } => t!("chats-muted-by-administrator"),
        SelfMuteState::MutedByAdmin { hand_raised: true } => t!("chats-hand-raised"),
    }
}

/// Spoken when the media engine would not carry out a control this client
/// sent during a call. The call itself is still up, which is the first thing
/// the sentence has to settle.
///
/// A refused mute is the one that matters: without this the microphone stays
/// live while the button and the announcement both claim it is off. It is
/// `Class::Urgent` for that reason — everything else on this path is state the
/// user can hear for themselves.
pub fn call_control_failed(control: CallControl) -> String {
    match control {
        CallControl::Mute => t!("chats-call-control-mute-failed"),
        CallControl::Devices => t!("chats-call-control-devices-failed"),
        CallControl::Signaling => t!("chats-call-control-signaling-failed"),
        CallControl::StartScreenShare => t!("chats-call-control-share-failed"),
        // The one control failure here that is not merely something that did
        // not happen: the screen may still be going out, and the user cannot
        // see that it is. Leaving the call is the certain way out, so say so.
        CallControl::StopScreenShare => t!("chats-call-control-stop-share-failed"),
    }
}

/// The screen-sharing button's label, which is also its accessible name: the
/// one control here says two different things, so the label has to carry which.
pub fn screen_share_label(sharing: bool) -> String {
    if sharing {
        t!("chats-screen-share-stop")
    } else {
        t!("chats-screen-share-start")
    }
}

/// Spoken when a screen share starts or stops.
///
/// `Class::Urgent` in both directions, and deliberately: a screen going out to
/// other people is the one state in this window with a consequence outside it,
/// and the user cannot see that it is happening. The stop is just as urgent as
/// the start, because "it stopped" is what confirms the screen is private
/// again.
pub fn screen_share_announcement(sharing: bool) -> String {
    if sharing {
        t!("chats-screen-share-started")
    } else {
        t!("chats-screen-share-stopped")
    }
}

/// Spoken, `Class::Urgent` as every screen-share announcement is, once the
/// engine confirms a share has ended, naming why when the user did not ask.
///
/// A share that stops by itself is the case that most needs saying: nothing
/// the user did prompted it, and without this the button would just change
/// back. Every cause ends the same way the plain stop does, because "your
/// screen is no longer shared" is the question the user has open.
pub fn screen_share_ended(cause: ScreenShareEnd) -> String {
    match cause {
        ScreenShareEnd::Stopped => t!("chats-screen-share-stopped"),
        ScreenShareEnd::CaptureEnded => t!("chats-screen-share-capture-ended"),
        ScreenShareEnd::ConnectionLost => t!("chats-screen-share-connection-lost"),
    }
}

/// Why a screen share ended. Mirrors `tg_gtk::call_native::ShareEnd`, kept
/// here so the sentence and the reason cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenShareEnd {
    /// The user stopped it, or the call it belonged to ended.
    Stopped,
    /// The program capturing the screen exited.
    CaptureEnded,
    /// The share's own connection to the call failed.
    ConnectionLost,
}

/// Which control a call refused. Mirrors `tg_gtk::call_native::Control`, kept
/// here so the sentence and the reason cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallControl {
    Mute,
    Devices,
    Signaling,
    StartScreenShare,
    StopScreenShare,
}

/// The menu entry for a participant action.
pub fn participant_action_label(action: ParticipantAction, name: &str) -> String {
    match action {
        ParticipantAction::MuteForAll => t!("chats-participant-action-mute", name = name),
        ParticipantAction::AllowToUnmute => t!("chats-participant-action-allow", name = name),
        ParticipantAction::LowerHand => t!("chats-participant-action-lower-hand", name = name),
        ParticipantAction::RaiseHand => t!("chats-participant-action-raise-hand"),
    }
}

/// Why Ctrl+M did nothing to the participant under the cursor.
pub fn participant_mute_refused(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return t!("chats-participant-mute-refused-unnamed");
    }
    t!("chats-participant-mute-refused", name = name)
}

/// What Ctrl+M or the participant menu just did, named after the person so a
/// mistaken row is heard immediately.
pub fn participant_mute_result(name: &str, muted: bool) -> String {
    let name = name.trim();
    match (name.is_empty(), muted) {
        (true, true) => t!("chats-participant-muted-for-all-unnamed"),
        (true, false) => t!("chats-participant-allowed-unnamed"),
        (false, true) => t!("chats-participant-muted-for-all", name = name),
        (false, false) => t!("chats-participant-allowed", name = name),
    }
}

/// One participant's microphone changed while a video chat is running.
pub fn participant_mute_change(name: &str, muted: bool) -> String {
    let name = name.trim();
    match (name.is_empty(), muted) {
        (true, true) => t!("chats-participant-now-muted-unnamed"),
        (true, false) => t!("chats-participant-now-unmuted-unnamed"),
        (false, true) => t!("chats-participant-now-muted", name = name),
        (false, false) => t!("chats-participant-now-unmuted", name = name),
    }
}

/// Spoken when the call ends, so the reason is never left to be inferred from
/// a window closing.
pub fn group_call_ended_announcement(reason: GroupCallEnd) -> String {
    match reason {
        GroupCallEnd::Left => t!("chats-video-chat-left"),
        GroupCallEnd::EndedForEveryone => t!("chats-video-chat-ended"),
        GroupCallEnd::Disconnected => t!("chats-video-chat-disconnected"),
    }
}

// -- Calls: the encryption emoji ----------------------------------------

/// The four emoji TDLib derives from a call's key (`callStateReady.emojis`),
/// spaced so a screen reader announces them one at a time.
///
/// Telegram's own check: if the same four appear on the other person's
/// screen, nobody is between you. Run together as one glyph string they are
/// read as a single unpronounceable token, so they are separated here. The
/// same string is what the copy button puts on the clipboard.
pub fn call_encryption_emoji_text(emojis: &[String]) -> String {
    emojis
        .iter()
        .map(|emoji| emoji.trim())
        .filter(|emoji| !emoji.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the emoji are for.
pub fn call_encryption_description(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return t!("chats-call-encryption-description-unnamed");
    }
    t!("chats-call-encryption-description", name = name)
}

/// Spoken once the key is known, so the check is offered rather than hidden
/// behind a control the user has to go looking for.
pub fn call_encryption_announcement(emojis: &[String]) -> String {
    let text = call_encryption_emoji_text(emojis);
    if text.is_empty() {
        return String::new();
    }
    t!("chats-call-encryption-key", emoji = text)
}

/// What the other person just did to one of their streams.
///
/// Only the microphone and camera are phrased: a screen share is not a thing
/// this client sends or renders, so announcing one would name a capability
/// that is not there.
pub fn remote_media_announcement(name: &str, change: RemoteMediaChange) -> Option<String> {
    let name = name.trim();
    let named = !name.is_empty();
    match (change.stream, change.state) {
        (RemoteStream::Microphone, RemoteStreamState::Active) => Some(if named {
            t!("chats-remote-microphone-on", name = name)
        } else {
            t!("chats-remote-microphone-on-unnamed")
        }),
        (RemoteStream::Microphone, _) => Some(if named {
            t!("chats-remote-microphone-off", name = name)
        } else {
            t!("chats-remote-microphone-off-unnamed")
        }),
        (RemoteStream::Camera, RemoteStreamState::Active) => Some(if named {
            t!("chats-remote-camera-on", name = name)
        } else {
            t!("chats-remote-camera-on-unnamed")
        }),
        (RemoteStream::Camera, RemoteStreamState::Paused) => Some(if named {
            t!("chats-remote-camera-paused", name = name)
        } else {
            t!("chats-remote-camera-paused-unnamed")
        }),
        (RemoteStream::Camera, RemoteStreamState::Inactive) => Some(if named {
            t!("chats-remote-camera-off", name = name)
        } else {
            t!("chats-remote-camera-off-unnamed")
        }),
        (RemoteStream::Screen, _) => None,
    }
}

/// The line in the call window that says what the other side is sending.
/// Empty while nothing has been reported, so the window shows no claim it
/// cannot back up.
pub fn remote_media_status(microphone_muted: bool, camera_on: Option<bool>) -> String {
    let mut parts = vec![if microphone_muted {
        t!("chats-remote-status-microphone-off")
    } else {
        t!("chats-remote-status-microphone-on")
    }];
    match camera_on {
        Some(true) => parts.push(t!("chats-remote-status-camera-on")),
        Some(false) => parts.push(t!("chats-remote-status-camera-off")),
        None => {}
    }
    parts.join(", ")
}

// -- Creating and editing groups and channels ---------------------------

/// The window title of the create flow.
pub fn new_chat_title(kind: NewChatKind) -> String {
    match kind {
        NewChatKind::Group | NewChatKind::Forum => t!("chats-new-group"),
        NewChatKind::Channel => t!("chats-new-channel"),
    }
}

/// What the name field is called. Telegram names it after the thing being
/// created, and so does the accessible name.
pub fn chat_name_label(is_channel: bool) -> String {
    if is_channel {
        t!("chats-channel-name")
    } else {
        t!("chats-group-name")
    }
}

pub fn chat_created_announcement(kind: NewChatKind, title: &str) -> String {
    match kind {
        NewChatKind::Group => t!("chats-group-created", title = title),
        NewChatKind::Forum => t!("chats-forum-created", title = title),
        NewChatKind::Channel => t!("chats-channel-created", title = title),
    }
}

/// The members their privacy settings kept out of a chat, named for the
/// people it happened to. A silent omission would leave the user believing
/// they invited someone.
pub fn failed_to_add_members_message(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    t!("chats-add-refused-privacy", names = names.join(", "))
}

/// What adding people to an existing chat came to: how many were added,
/// and, for everyone who was not, the reason — grouped, so one cause is said
/// once with every name it applies to.
pub fn add_members_result(
    added: usize,
    refused: &[(String, tg_core::moderation::AddMemberRefusal)],
    is_channel: bool,
) -> String {
    use tg_core::moderation::AddMemberRefusal as Refusal;
    let mut sentences = vec![if is_channel {
        t!("chats-subscribers-added", count = added)
    } else {
        t!("chats-members-added", count = added)
    }];
    let mut causes: Vec<(&Refusal, Vec<&str>)> = Vec::new();
    for (name, refusal) in refused {
        match causes.iter_mut().find(|(known, _)| *known == refusal) {
            Some((_, names)) => names.push(name),
            None => causes.push((refusal, vec![name])),
        }
    }
    for (refusal, names) in causes {
        let names = names.join(", ");
        sentences.push(match (refusal, is_channel) {
            (Refusal::Privacy, _) => t!("chats-add-refused-privacy", names = names),
            (Refusal::NotMutualContact, false) => {
                t!("chats-add-refused-left-group", names = names)
            }
            (Refusal::NotMutualContact, true) => {
                t!("chats-add-refused-left-channel", names = names)
            }
            (Refusal::YouBlockedThem, _) => t!("chats-add-refused-blocked", names = names),
            (Refusal::Removed, false) => t!("chats-add-refused-removed-group", names = names),
            (Refusal::Removed, true) => t!("chats-add-refused-removed-channel", names = names),
            (Refusal::ChatFull, false) => t!("chats-add-refused-full-group", names = names),
            (Refusal::ChatFull, true) => t!("chats-add-refused-full-channel", names = names),
            (Refusal::Limited, _) => t!("chats-add-refused-limited", names = names),
            (Refusal::NotAllowed, false) => {
                t!("chats-add-refused-not-allowed-group", names = names)
            }
            (Refusal::NotAllowed, true) => {
                t!("chats-add-refused-not-allowed-channel", names = names)
            }
            (Refusal::Other(detail), _) => {
                t!(
                    "chats-add-refused-other",
                    names = names,
                    detail = detail.as_str()
                )
            }
        });
    }
    sentences.join(". ")
}

/// The edit window's title.
pub fn chat_edit_title(is_channel: bool) -> String {
    if is_channel {
        t!("chats-edit-channel")
    } else {
        t!("chats-edit-group")
    }
}

/// The row that opens the public/private page, with the chat's current type
/// in it — which is the whole answer, so it belongs in the name.
pub fn chat_type_row_label(is_channel: bool, is_public: bool) -> String {
    match (is_channel, is_public) {
        (true, true) => t!("chats-type-row-channel-public"),
        (true, false) => t!("chats-type-row-channel-private"),
        (false, true) => t!("chats-type-row-group-public"),
        (false, false) => t!("chats-type-row-group-private"),
    }
}

/// What choosing public or private means, for a channel and for a group.
pub fn chat_type_description(is_channel: bool, is_public: bool) -> String {
    match (is_channel, is_public) {
        (true, true) => t!("chats-type-channel-public-description"),
        (true, false) => t!("chats-type-channel-private-description"),
        (false, true) => t!("chats-type-group-public-description"),
        (false, false) => t!("chats-type-group-private-description"),
    }
}

pub fn history_visibility_label(visible: bool) -> String {
    if visible {
        t!("chats-history-visible")
    } else {
        t!("chats-history-hidden")
    }
}

/// What the chat history visibility choice means: whether new members see
/// the messages sent before they joined.
pub fn history_visibility_description(visible: bool) -> String {
    if visible {
        t!("chats-history-visible-description")
    } else {
        t!("chats-history-hidden-description")
    }
}

/// The row that opens the permissions page, carrying the "3/14" count of
/// granted permissions as words.
pub fn permissions_row_label(granted: usize, total: usize) -> String {
    t!("chats-permissions-row", granted = granted, total = total)
}

/// One permission switch. These are Telegram's own names
/// (`UserRestrictionsSend` and its neighbours), kept verbatim so a user who
/// knows another Telegram client recognises them.
pub fn permission_label(flag: PermissionFlag) -> String {
    match flag {
        PermissionFlag::SendBasicMessages => t!("chats-permission-send-messages"),
        PermissionFlag::SendPhotos => t!("chats-permission-send-photos"),
        PermissionFlag::SendVideos => t!("chats-permission-send-videos"),
        PermissionFlag::SendOtherMessages => t!("chats-permission-send-stickers"),
        PermissionFlag::SendAudios => t!("chats-permission-send-music"),
        PermissionFlag::SendDocuments => t!("chats-permission-send-files"),
        PermissionFlag::SendVoiceNotes => t!("chats-permission-send-voice"),
        PermissionFlag::SendVideoNotes => t!("chats-permission-send-video-messages"),
        PermissionFlag::SendPolls => t!("chats-permission-send-polls"),
        PermissionFlag::AddLinkPreviews => t!("chats-permission-embed-links"),
        PermissionFlag::ReactToMessages => t!("chats-permission-send-reactions"),
        PermissionFlag::EditTag => t!("chats-permission-edit-tag"),
        PermissionFlag::InviteUsers => t!("chats-permission-add-users"),
        PermissionFlag::PinMessages => t!("chats-permission-pin-messages"),
        PermissionFlag::ChangeInfo => t!("chats-permission-change-info"),
        PermissionFlag::CreateTopics => t!("chats-permission-create-topics"),
    }
}

/// Why the link the user typed cannot be used, checked before TDLib is asked.
pub fn username_problem_message(problem: UsernameProblem) -> String {
    match problem {
        UsernameProblem::Empty => t!("chats-username-empty"),
        UsernameProblem::TooShort => t!("chats-username-too-short"),
        UsernameProblem::TooLong => t!("chats-username-too-long"),
        UsernameProblem::InvalidCharacter => t!("chats-username-invalid-character"),
        UsernameProblem::NotStartingWithLetter => t!("chats-username-starts-with-letter"),
        UsernameProblem::EndsWithUnderscore => t!("chats-username-ends-with-underscore"),
        UsernameProblem::DoubleUnderscore => t!("chats-username-double-underscore"),
    }
}

/// What TDLib said about the link. The available case names the link back, so
/// the user hears which one was accepted.
pub fn username_availability_message(result: UsernameAvailability, username: &str) -> String {
    match result {
        UsernameAvailability::Available => t!("chats-username-available", username = username),
        UsernameAvailability::Occupied => t!("chats-username-occupied"),
        UsernameAvailability::Invalid => t!("chats-username-invalid"),
        UsernameAvailability::PublicChatsTooMany => t!("chats-username-too-many-public"),
        UsernameAvailability::Purchasable => t!("chats-username-purchasable"),
        UsernameAvailability::PublicGroupsUnavailable => {
            t!("chats-username-public-groups-unavailable")
        }
        UsernameAvailability::Unrecognised => t!("chats-username-unrecognised"),
    }
}

/// Said when clearing the editable link will not actually make the chat
/// private, because another live link remains that this surface cannot touch
/// (a collectible username, typically).
pub fn other_active_usernames_warning(names: &[&str]) -> String {
    if names.is_empty() {
        return String::new();
    }
    t!("chats-other-usernames-warning", names = names.join(", "))
}

pub fn delete_chat_label(is_channel: bool) -> String {
    if is_channel {
        t!("chats-delete-channel")
    } else {
        t!("chats-delete-group")
    }
}

/// The question asked before a chat is deleted for everyone. It names both
/// what goes and who it goes for, because neither can be undone.
pub fn delete_chat_confirmation(is_channel: bool, title: &str) -> String {
    if is_channel {
        t!("chats-delete-channel-confirmation", title = title)
    } else {
        t!("chats-delete-group-confirmation", title = title)
    }
}

/// Said after the edit surface finishes, naming how much of it landed. An
/// edit is several requests, and "saved" alone would hide a partial write.
pub fn chat_edit_saved_announcement(applied: usize) -> String {
    t!("chats-edit-saved", count = applied)
}

#[cfg(test)]
mod chats_turkish_tests {
    use super::*;

    fn tr<R>(f: impl FnOnce() -> R) -> R {
        tg_i18n::with_language("tr", f)
    }

    #[test]
    fn counted_phrases_take_no_plural_after_the_number() {
        tr(|| {
            assert_eq!(participant_phrase(1), "1 katılımcı");
            assert_eq!(participant_phrase(9), "9 katılımcı");
            assert_eq!(chat_edit_saved_announcement(0), "Hiçbir şey değiştirilmedi");
            assert_eq!(chat_edit_saved_announcement(3), "3 değişiklik kaydedildi");
            assert_eq!(mention_popup_announcement(0), "Eşleşen kişi yok");
            assert_eq!(
                command_popup_announcement(4),
                "4 komut, Yukarı ok ve Aşağı ok ile seçin, Tab ile tamamlayın"
            );
            assert_eq!(
                menu_updated_announcement(2, "Evet"),
                "Menü güncellendi, 2 düğme. Evet"
            );
        });
    }

    #[test]
    fn add_members_result_groups_causes_in_turkish() {
        use tg_core::moderation::AddMemberRefusal;
        let text = tr(|| {
            add_members_result(
                2,
                &[
                    ("Ayşe".to_owned(), AddMemberRefusal::Privacy),
                    ("Can".to_owned(), AddMemberRefusal::Privacy),
                    ("Deniz".to_owned(), AddMemberRefusal::ChatFull),
                ],
                false,
            )
        });
        assert_eq!(
            text,
            "2 üye eklendi. Ayşe, Can gizlilik ayarları nedeniyle eklenemedi. \
             Deniz bu grup dolu olduğu için eklenemedi"
        );
        let nobody = tr(|| add_members_result(0, &[], true));
        assert_eq!(nobody, "Kimse eklenmedi");
    }

    #[test]
    fn turkish_dates_name_the_month_in_full_and_short() {
        tr(|| {
            assert_eq!(month_name(10), "Ekim");
            assert_eq!(short_month_name(2), "Şub");
            assert_eq!(short_month_name(8), "Ağu");
            assert_eq!(short_weekday_name(0), "Pzt");
        });
        assert_eq!(short_month_name(9), "Sep");
        assert_eq!(month_name(9), "September");
        assert_eq!(short_weekday_name(6), "Sun");
    }

    #[test]
    fn turkish_message_row_keeps_the_narration_order() {
        let now = 1_776_000_000;
        let msg = Message {
            edit_date: now,
            is_pinned: true,
            reply_to: Some(tg_core::types::ReplyTo {
                chat_id: 1,
                message_id: 6,
                quote_text: String::new(),
            }),
            content: MessageContent::Text(tg_core::types::FormattedText::plain("Merhaba")),
            ..tg_core::types::test_message(7, now, 5, true)
        };
        let facts = MessageRowFacts {
            sender_name: String::new(),
            reply_sender: "Ali".to_owned(),
            reply_preview: "Yarın?".to_owned(),
            is_read_by_recipient: false,
            forward_source: String::new(),
        };
        let label = tr(|| message_row_label(&msg, &facts, now));
        let clock = format_clock(now);
        assert!(label.starts_with("Yanıtlanan Ali: Yarın?, "), "{label}");
        assert!(
            label.ends_with(&format!(
                "Sabitlendi, Düzenlendi, gönderildi, saat {clock}, Görülmedi"
            )),
            "{label}"
        );
    }

    #[test]
    fn turkish_account_sentences_never_suffix_the_name() {
        let record = AccountRecord {
            id: 0,
            user_id: 7,
            name: "Ayşe".to_owned(),
            phone: String::new(),
        };
        tr(|| {
            assert_eq!(
                account_signed_out_announcement(&record),
                "Hesaptan çıkış yapıldı: Ayşe. Bu hesabın bu cihazdaki mesajları silindi."
            );
            assert_eq!(
                participant_mute_refused("Can"),
                "Can adlı katılımcının mikrofonunu değiştiremezsiniz"
            );
            assert_eq!(
                delete_chat_confirmation(true, "Haberler"),
                "Haberler kanalı silinsin mi? Tüm aboneler çıkarılır ve tüm mesajlar silinir. \
                 Bu işlem geri alınamaz."
            );
        });
    }
}
#[cfg(test)]
mod database_refusal_tests {
    use super::*;
    use tg_core::keystore::StoreProblem;
    use tg_core::types::DatabaseRefusal;

    #[test]
    fn each_refusal_names_its_own_cause() {
        let missing = database_refusal(&DatabaseRefusal::KeyMissing);
        assert!(
            missing.contains("no longer in your password store"),
            "{missing}"
        );
        let wrong = database_refusal(&DatabaseRefusal::KeyWrong);
        assert!(wrong.contains("does not unlock it"), "{wrong}");
        // A store that is locked or not running is a cause the user can fix,
        // so it says how — and never reads out the D-Bus error behind it.
        let locked = database_refusal(&DatabaseRefusal::KeyUnreadable(StoreProblem::Locked));
        assert!(
            locked.ends_with("which is locked. Unlock it, then try again"),
            "{locked}"
        );
        let no_store = database_refusal(&DatabaseRefusal::KeyUnreadable(StoreProblem::Missing));
        assert!(no_store.contains("none is running"), "{no_store}");
        assert!(!no_store.contains("Unlock"), "{no_store}");
        let failed = database_refusal(&DatabaseRefusal::Failed("TDLib error 400: disk".to_owned()));
        assert!(failed.ends_with("TDLib error 400: disk"), "{failed}");
        for sentence in [missing, wrong, failed] {
            assert!(sentence.starts_with("This account's message database cannot be opened: "));
        }
    }

    #[test]
    fn changing_the_number_names_the_one_in_use() {
        assert_eq!(
            change_phone_number_description(" +15550001234 "),
            "Signing in with +15550001234. Goes back to the phone number to change it"
        );
        assert_eq!(
            change_phone_number_description(""),
            "Goes back to the phone number, to sign in with a different one"
        );
    }

    #[test]
    fn setting_aside_says_where_it_went() {
        assert_eq!(
            database_set_aside_done("/home/u/.local/share/lingram/3.set-aside"),
            "The old database is kept in /home/u/.local/share/lingram/3.set-aside. Sign in to \
             start this account again"
        );
        assert!(database_set_aside_description().contains("secret chats"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_labels_lose_bidi_invisible_and_control_characters() {
        use tg_core::links::{LinkAction, MessageLink};
        use tg_core::types::{ButtonAction, MenuButton, MessageContent};
        let hostile = "a\u{202E}b\u{2066}c\u{200B}d\u{1B}e";
        let labels = [
            super::menu_button_label(&MenuButton {
                text: hostile.into(),
                action: ButtonAction::SendText(hostile.into()),
            }),
            super::message_link_label(&MessageLink {
                label: hostile.into(),
                action: LinkAction::Open("https://example.com".into()),
            }),
            super::content_summary(&MessageContent::Service(hostile.into())),
        ];
        for label in labels {
            assert!(label.starts_with("abcde"), "{label:?}");
            assert!(
                !label.contains(['\u{202E}', '\u{2066}', '\u{200B}', '\u{1B}']),
                "{label:?}"
            );
        }
    }

    /// The same remote string, wherever else a sender, a source, a signature,
    /// a reply or a description reaches speech: cleaned in each, inside the
    /// sentence around it.
    #[test]
    fn remote_names_inside_sentences_are_cleaned_too() {
        use super::*;
        use tg_core::types::{ForwardOrigin, ReplyTo};
        let hostile = "a\u{202E}b\u{2066}c\u{200B}d\u{1B}e";
        let signed = ForwardOrigin::Chat {
            chat_id: -100,
            author_signature: hostile.into(),
        };
        let mut message = Message {
            reply_to: Some(ReplyTo {
                chat_id: 1,
                message_id: 5,
                quote_text: String::new(),
            }),
            forward_origin: Some(signed.clone()),
            ..tg_core::types::test_message(10, 1_700_000_000, 5, false)
        };
        message.content = MessageContent::Text(FormattedText::plain("body"));
        let row = message_row_label(
            &message,
            &MessageRowFacts {
                reply_sender: "Ann".into(),
                reply_preview: hostile.into(),
                forward_source: hostile.into(),
                ..MessageRowFacts::default()
            },
            1_700_000_000,
        );
        let last = Chat {
            last_message: Some(Message {
                content: MessageContent::Text(FormattedText::plain("hi")),
                ..tg_core::types::test_message(9, 1_700_000_000, 6, false)
            }),
            ..tg_core::types::test_chat(1, "Team")
        };
        let facts = ChatRowFacts {
            last_sender_name: hostile.into(),
            ..ChatRowFacts::default()
        };
        let Some(PreviewPrefix::Sender(sender)) = chat_row_preview_parts(&last, &facts).0 else {
            panic!("the last message's sender is the prefix");
        };
        let details = details::message_details(&message, Some(hostile), Some(hostile));
        let detail = |key: &str| {
            let name = tg_i18n::message(key, None);
            details
                .iter()
                .find(|(label, _)| *label == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("a {key} line"))
        };
        let invite = chat_invite_preview(&tg_core::links::ChatInvite {
            chat_id: 0,
            kind: tg_core::links::InviteChatKind::Group,
            title: "Team".into(),
            description: hostile.into(),
            member_count: 3,
            creates_join_request: false,
            requires_subscription: false,
        });
        let request = join_request_label(
            hostile,
            "",
            &tg_core::join_requests::JoinRequest {
                user_id: 7,
                date: 1_700_000_000 - 60,
                bio: String::new(),
            },
            1_700_000_000,
        );
        let cleaned = [
            ("forward", forward_label(&signed, hostile)),
            ("row", row),
            ("preview sender", sender),
            ("details sender", detail("details-sender")),
            ("details source", detail("details-forwarded-from")),
            ("details author", detail("details-forward-author")),
            ("invite", invite),
            ("join request", request),
        ];
        for (place, label) in cleaned {
            assert!(label.contains("abcde"), "{place}: {label:?}");
            assert!(
                !label.contains(['\u{202E}', '\u{2066}', '\u{200B}', '\u{1B}']),
                "{place}: {label:?}"
            );
        }
    }

    #[test]
    fn stopping_a_screen_share_says_the_screen_is_private_again() {
        // "Stopped" alone leaves the question the user actually has open.
        let stopped = screen_share_announcement(false);
        assert!(stopped.contains("no longer shared"), "{stopped}");
        assert_ne!(stopped, screen_share_announcement(true));
        assert_ne!(screen_share_label(true), screen_share_label(false));
    }

    #[test]
    fn a_share_that_ends_by_itself_says_why_and_that_the_screen_is_private() {
        let causes = [
            ScreenShareEnd::Stopped,
            ScreenShareEnd::CaptureEnded,
            ScreenShareEnd::ConnectionLost,
        ];
        let sentences: Vec<String> = causes.into_iter().map(screen_share_ended).collect();
        for sentence in &sentences {
            assert!(sentence.contains("no longer shared"), "{sentence}");
        }
        assert_eq!(sentences[0], screen_share_announcement(false));
        assert!(sentences[1].contains("capture ended"), "{}", sentences[1]);
        assert!(
            sentences[2].contains("connection was lost"),
            "{}",
            sentences[2]
        );
        for (index, sentence) in sentences.iter().enumerate() {
            assert!(!sentences[index + 1..].contains(sentence), "{sentence}");
        }
    }

    #[test]
    fn a_share_that_would_not_stop_says_the_screen_may_still_be_out() {
        // The one control failure that is not merely something that did not
        // happen. "Could not be stopped" alone leaves the user with no idea
        // whether their screen is still going out, or what to do about it.
        let stop = call_control_failed(CallControl::StopScreenShare);
        assert!(stop.contains("still be shared"), "{stop}");
        assert!(stop.contains("leave the call"), "{stop}");
        assert_ne!(stop, call_control_failed(CallControl::StartScreenShare));
    }

    #[test]
    fn a_refused_call_control_says_the_call_survived_it() {
        // The point of the sentence: the user has to know the microphone did
        // not change *and* that they are still in the call. Saying only the
        // first would read as the call having dropped.
        let mute = call_control_failed(CallControl::Mute);
        assert!(mute.contains("microphone"), "{mute}");
        assert!(mute.contains("still connected"), "{mute}");
    }

    #[test]
    fn every_call_control_has_its_own_sentence() {
        let all = [
            call_control_failed(CallControl::Mute),
            call_control_failed(CallControl::Devices),
            call_control_failed(CallControl::Signaling),
            call_control_failed(CallControl::StartScreenShare),
            call_control_failed(CallControl::StopScreenShare),
        ];
        for sentence in &all {
            assert!(!sentence.is_empty());
        }
        for (index, sentence) in all.iter().enumerate() {
            assert!(
                !all[index + 1..].contains(sentence),
                "two controls share the sentence {sentence:?}"
            );
        }
    }

    use super::*;
    use tg_core::types::{FormattedText, ReplyTo};

    #[test]
    fn emoji_categories_are_the_eight_named_groups() {
        assert_eq!(EMOJI_CATEGORIES.len(), 8);
        assert_eq!(EMOJI_CATEGORIES[0].name(), "Smileys and people");
        assert_eq!(EMOJI_CATEGORIES[7].name(), "Flags");
        assert!(EMOJI_CATEGORIES
            .iter()
            .all(|category| !category.emoji.is_empty()));
    }

    #[test]
    fn emoji_category_keyboard_navigation_wraps() {
        assert_eq!(step_emoji_category(0, -1), 7);
        assert_eq!(step_emoji_category(7, 1), 0);
        assert_eq!(step_emoji_category(2, 1), 3);
    }

    #[test]
    fn emoji_category_switch_announcement_names_the_new_category() {
        assert_eq!(
            emoji_category_announcement(1),
            "Animals and nature, 48 emoji"
        );
    }

    fn account(user_id: i64, name: &str, phone: &str) -> AccountRecord {
        AccountRecord {
            id: 0,
            user_id,
            name: name.into(),
            phone: phone.into(),
        }
    }

    /// The menu item is a radio item, so nothing here may claim to be the
    /// current account — the role says that, and saying it twice is noise.
    #[test]
    fn an_account_is_named_by_its_user_never_by_its_state() {
        let label = account_menu_label(&account(7, "Ada Lovelace", "+15550100"), 0);
        assert_eq!(label, "Ada Lovelace");
        assert!(!label.to_lowercase().contains("current"));
        assert!(!label.to_lowercase().contains("active"));
    }

    #[test]
    fn a_nameless_account_falls_back_to_its_place_then_its_number() {
        assert_eq!(
            account_menu_label(&account(7, "", "+15550100"), 1),
            "Account 2, +15550100"
        );
        assert_eq!(account_menu_label(&account(7, "  ", ""), 2), "Account 3");
    }

    /// A slot whose sign-in never finished still has to be reachable and
    /// distinguishable in the menu, otherwise it cannot be cancelled.
    #[test]
    fn an_unsigned_slot_says_so() {
        assert_eq!(
            account_menu_label(&account(0, "", ""), 1),
            "Account 2, not signed in"
        );
    }

    #[test]
    fn switching_announces_the_destination_and_where_focus_lands() {
        let text = account_switch_announcement(&account(7, "Ada", ""), 0);
        assert_eq!(text, "Ada, chat list");
    }

    #[test]
    fn the_cap_message_names_the_way_out() {
        let text = accounts_full_message(4);
        assert!(text.contains('4'));
        assert!(text.contains("Log out"));
    }

    fn text_message(id: i64, text: &str, outgoing: bool) -> Message {
        Message {
            content: MessageContent::Text(FormattedText::plain(text)),
            ..tg_core::types::test_message(id, 1_700_000_000, 5, outgoing)
        }
    }

    fn chat(title: &str) -> Chat {
        Chat {
            kind: ChatKind::Private { user_id: 5 },
            last_message: Some(text_message(9, "hello there", false)),
            ..tg_core::types::test_chat(1, title)
        }
    }

    const NOW: i64 = 1_700_000_000;

    /// A count of nothing is never said, and any count of something is,
    /// on a chat row and a topic row alike.
    #[test]
    fn a_count_of_zero_is_never_said_and_one_always_is() {
        let mut row = chat("Group");
        row.is_marked_as_unread = true;
        let label = chat_row_label(&row, &ChatRowFacts::default(), NOW);
        assert!(label.contains(&t!("chats-row-marked-unread")), "{label}");
        assert!(
            !label.contains(&t!("chats-row-unread", count = 0)),
            "{label}"
        );
        assert!(
            !label.contains(&t!("chats-row-mentions", count = 0)),
            "{label}"
        );
        assert!(!label.contains(&t!("chats-row-new-reactions")), "{label}");
        row.unread_reaction_count = 1;
        let label = chat_row_label(&row, &ChatRowFacts::default(), NOW);
        assert!(label.contains(&t!("chats-row-new-reactions")), "{label}");

        let quiet = crate::topic_summary_tests::topic("Help");
        assert_eq!(topic_row_label(&quiet), "Help");
        let mut busy = crate::topic_summary_tests::topic("Help");
        busy.unread_mention_count = 1;
        busy.unread_reaction_count = 2;
        busy.unread_poll_vote_count = 3;
        let label = topic_row_label(&busy);
        for part in [
            t!("admin-topic-mentions", count = 1),
            t!("admin-topic-unread-reactions", count = 2),
            t!("admin-topic-unread-poll-votes", count = 3),
        ] {
            assert!(label.contains(&part), "{label} lacks {part}");
        }

        let invite = ChatInvite {
            chat_id: 0,
            kind: InviteChatKind::Group,
            title: "Club".into(),
            description: String::new(),
            member_count: 0,
            creates_join_request: false,
            requires_subscription: false,
        };
        assert_eq!(chat_invite_preview(&invite), t!("content-type-group"));
    }

    /// A time TDLib did not give is no row; a time it gave is.
    #[test]
    fn details_say_only_the_times_a_message_has() {
        let mut m = text_message(1, "hi", false);
        let has = |m: &Message, label: String| {
            message_details(m, None, None)
                .iter()
                .any(|(name, _)| *name == label)
        };
        m.date = 0;
        m.edit_date = 0;
        assert!(!has(&m, t!("details-sent")) && !has(&m, t!("details-edited")));
        m.date = NOW;
        m.edit_date = NOW + 60;
        assert!(has(&m, t!("details-sent")) && has(&m, t!("details-edited")));
    }

    /// A last-seen time is said as one; a presence with no time is said as
    /// the presence. An auto-delete timer is a row only when one is set.
    #[test]
    fn profile_rows_say_a_last_seen_time_and_a_set_timer() {
        let status = |presence: UserPresence, auto_delete: i64| {
            let profile = ChatProfile {
                presence: Some(presence),
                message_auto_delete_time: auto_delete,
                ..ChatProfile::bare(0, ChatKind::Private { user_id: 5 }, "Alice".into())
            };
            let rows = chat_profile_rows(&profile, NOW);
            let value = |name: String| {
                rows.iter()
                    .find(|row| row.name == name)
                    .map(|row| row.value.clone())
            };
            (
                value(t!("content-profile-status")),
                value(t!("content-profile-auto-delete")),
            )
        };
        assert_eq!(
            status(UserPresence::Offline(NOW - 600), 0),
            (
                Some(t!(
                    "content-last-seen-at",
                    time = relative_time(NOW - 600, NOW)
                )),
                None
            )
        );
        assert_eq!(
            status(UserPresence::Offline(0), 86_400),
            (
                Some(user_presence_label(UserPresence::Offline(0), NOW)),
                Some(self_destruct_timer_label(86_400))
            )
        );
    }

    #[test]
    fn a_poll_says_whether_it_is_anonymous_and_counts_only_cast_votes() {
        use tg_core::types::{Poll, PollKind};
        let poll = |is_anonymous, total_voter_count| {
            MessageContent::Poll(Poll {
                id: 1,
                question: "Lunch?".into(),
                options: Vec::new(),
                total_voter_count,
                can_see_results: true,
                is_anonymous,
                allows_multiple_answers: false,
                allows_revoting: true,
                is_closed: false,
                vote_restriction: String::new(),
                kind: PollKind::Regular,
                option_order: Vec::new(),
            })
        };
        assert!(content_summary(&poll(true, 0)).starts_with(&t!("content-anonymous-poll")));
        assert!(content_summary(&poll(false, 0)).starts_with(&t!("content-poll")));
        assert!(!content_details(&poll(false, 0)).contains(&t!("content-poll-votes", count = 0)));
    }

    /// A public chat not yet joined is described as an invite to it is.
    #[test]
    fn a_public_chat_not_joined_is_described_by_kind_size_and_about() {
        let profile = ChatProfile {
            about: "Daily news".into(),
            member_count: Some(1_200),
            ..ChatProfile::bare(
                -100,
                ChatKind::Supergroup { is_channel: true },
                "News".into(),
            )
        };
        let preview = public_chat_join_preview(&profile);
        assert!(
            preview.starts_with(&t!("content-type-channel")),
            "{preview}"
        );
        assert!(
            preview.contains(&member_count_label(1_200, true)),
            "{preview}"
        );
        assert!(preview.contains("Daily news"), "{preview}");
    }

    #[test]
    fn the_type_and_permissions_rows_carry_their_answer() {
        let mut labels: Vec<String> = [(true, true), (true, false), (false, true), (false, false)]
            .into_iter()
            .map(|(channel, public)| chat_type_row_label(channel, public))
            .collect();
        assert!(labels.iter().all(|label| !label.is_empty()));
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), 4, "each type is said differently");
        let permissions = permissions_row_label(3, 14);
        assert!(
            permissions.contains('3') && permissions.contains("14"),
            "{permissions}"
        );
    }

    /// A topic's row ends with what its last message says, when it says
    /// anything.
    #[test]
    fn a_topic_row_ends_with_its_last_message() {
        let mut row = crate::topic_summary_tests::topic("Help");
        row.last_message = Some(text_message(1, "see the pinned post", false));
        assert_eq!(topic_row_label(&row), "Help, see the pinned post");
        row.last_message = Some(text_message(1, "   ", false));
        assert_eq!(topic_row_label(&row), "Help");
    }

    /// The chat list's short time walks the same steps a phone does, and is
    /// never longer than the date the narration would say.
    #[test]
    fn chat_row_time_shortens_with_distance() {
        let today = tg_core::history::local_day(NOW);
        let at = |days_ago: i64| tg_core::localtime::midday_of(today - days_ago);
        assert_eq!(chat_row_time(0, NOW), "");
        let clock = chat_row_time(at(0), NOW);
        assert_eq!(clock.len(), 5, "{clock}");
        assert_eq!(&clock[2..3], ":");
        assert_eq!(chat_row_time(at(1), NOW), "Yesterday");
        let weekday = chat_row_time(at(3), NOW);
        assert!(
            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].contains(&weekday.as_str()),
            "{weekday}"
        );
        // Day 19675 is 14 November 2023, a Tuesday.
        let tuesday = tg_core::localtime::midday_of(19_675);
        let two_days_on = tg_core::localtime::midday_of(19_677);
        assert_eq!(chat_row_time(tuesday, two_days_on), "Tue");
        // And each day of that week, seen from two days on.
        for (offset, name) in ["Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "Mon"]
            .into_iter()
            .enumerate()
        {
            let day = 19_675 + offset as i64;
            let seen = tg_core::localtime::midday_of(day + 2);
            assert_eq!(
                chat_row_time(tg_core::localtime::midday_of(day), seen),
                name
            );
        }
        let older = chat_row_time(at(40), NOW);
        assert!(!older.contains("2023"), "same year omits it: {older}");
        let last_year = chat_row_time(at(400), NOW);
        assert!(last_year.ends_with("2022"), "{last_year}");
    }

    #[test]
    fn bubble_time_is_the_clock_and_says_edited() {
        assert_eq!(bubble_time(0, false), "");
        let plain = bubble_time(NOW, false);
        assert_eq!(plain.len(), 5);
        assert_eq!(bubble_time(NOW, true), format!("edited {plain}"));
        assert_eq!(delivery_mark(false), "✓");
        assert_eq!(delivery_mark(true), "✓✓");
    }

    /// The visual prefix is decided by the same facts as the narration's
    /// "From you:" / "From {name}:", and a draft still wins.
    #[test]
    fn preview_parts_follow_the_narrations_rule() {
        let mut row = chat("Team");
        let mut facts = ChatRowFacts::default();
        assert_eq!(
            chat_row_preview_parts(&row, &facts),
            (None, "hello there".to_owned())
        );
        facts.last_is_own = true;
        assert_eq!(
            chat_row_preview_parts(&row, &facts).0,
            Some(PreviewPrefix::You)
        );
        facts.last_is_own = false;
        facts.last_sender_name = "Ada".into();
        let (prefix, _) = chat_row_preview_parts(&row, &facts);
        assert_eq!(
            prefix.as_ref().map(PreviewPrefix::label),
            Some("Ada:".to_owned())
        );
        row.draft = Some(Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("unsent"),
        });
        assert_eq!(
            chat_row_preview_parts(&row, &facts),
            (Some(PreviewPrefix::Draft), "unsent".to_owned())
        );
        // Saved Messages is all the user's own; "You:" would say nothing.
        row.draft = None;
        facts.last_sender_name.clear();
        facts.last_is_own = true;
        facts.is_saved_messages = true;
        assert_eq!(chat_row_preview_parts(&row, &facts).0, None);
    }

    /// Every counted phrase now comes from one helper, so the singular of
    /// each is pinned here: "3 mentions" read as "3 mention" is the kind of
    /// thing only a listener notices.
    #[test]
    fn counted_phrases_keep_their_singular_and_plural() {
        let mut row = chat("Group");
        row.unread_count = 1;
        assert!(chat_row_label(&row, &ChatRowFacts::default(), NOW).contains("1 new message"));
        row.unread_count = 4;
        assert!(chat_row_label(&row, &ChatRowFacts::default(), NOW).contains("4 new messages"));
        row.unread_count = 0;
        row.unread_mention_count = 1;
        assert!(chat_row_label(&row, &ChatRowFacts::default(), NOW).contains("1 mention"));
        row.unread_mention_count = 3;
        assert!(chat_row_label(&row, &ChatRowFacts::default(), NOW).contains("3 mentions"));

        assert_eq!(reaction_label("👍", 1, false), "👍: 1 reaction");
        assert_eq!(reaction_label("👍", 2, false), "👍: 2 reactions");
        assert_eq!(participant_phrase(1), "1 participant");
        assert_eq!(participant_phrase(9), "9 participants");
        assert_eq!(
            menu_updated_announcement(1, "Play"),
            "Menu updated, 1 button. Play"
        );
        assert_eq!(chat_edit_saved_announcement(1), "1 change saved");
        assert_eq!(chat_edit_saved_announcement(2), "2 changes saved");
        assert_eq!(chat_edit_saved_announcement(0), "Nothing was changed");
        assert_eq!(
            mention_popup_announcement(1),
            "1 person, Tab completes the mention"
        );
        assert_eq!(command_popup_announcement(0), "No matching commands");
        assert!(command_popup_announcement(4).contains("4 commands"));
    }

    /// A channel has subscribers and a group has members, in every sentence
    /// that counts them.
    #[test]
    fn counted_people_are_named_after_the_kind_of_chat() {
        assert_eq!(chat_member_summary(0, 0, false), "No members listed");
        assert_eq!(chat_member_summary(0, 0, true), "No subscribers listed");
        assert_eq!(chat_member_summary(1, 1, false), "1 member");
        assert_eq!(chat_member_summary(5, 20, false), "5 of 20 members");
        assert_eq!(chat_member_summary(5, 20, true), "5 of 20 subscribers");
        assert_eq!(
            conversation_header_status(
                ChatKind::Supergroup { is_channel: true },
                None,
                None,
                1,
                0,
                &[],
                None,
                NOW,
            ),
            "1 subscriber"
        );
        assert_eq!(
            conversation_header_status(ChatKind::BasicGroup, None, None, 4, 0, &[], None, NOW),
            "4 members"
        );
    }

    /// The last-seen steps a header takes and the file sizes a message names:
    /// both are read out, and both changed shape when their duplicated
    /// arithmetic was collapsed.
    #[test]
    fn presence_steps_and_file_sizes_read_the_same_as_before() {
        assert_eq!(user_presence_label(UserPresence::Online, NOW), "Online");
        assert_eq!(
            user_presence_label(UserPresence::Offline(NOW - 30), NOW),
            "Last seen just now"
        );
        assert_eq!(
            user_presence_label(UserPresence::Offline(NOW - 60), NOW),
            "Last seen 1 minute ago"
        );
        assert_eq!(
            user_presence_label(UserPresence::Offline(NOW - 300), NOW),
            "Last seen 5 minutes ago"
        );
        assert_eq!(
            user_presence_label(UserPresence::Offline(0), NOW),
            "Offline"
        );

        assert_eq!(format_size(0), "0 bytes");
        assert_eq!(format_size(-5), "0 bytes");
        assert_eq!(format_size(1), "1 byte");
        assert_eq!(format_size(1023), "1023 bytes");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1_572_864), "1.5 MB");
        assert_eq!(playback_speed_label(1.0), "1×");
        assert_eq!(playback_speed_label(1.25), "1.25×");
    }

    #[test]
    fn search_result_keeps_reactions_and_delivery_state_silent() {
        let mut message = text_message(9, "needle", false);
        message.reactions.push(tg_core::types::MessageReaction {
            reaction_type: tg_core::types::ReactionType::Emoji("👍".into()),
            total_count: 4,
            is_chosen: true,
        });
        let label = message_search_result_label(&message, "Alice", NOW);
        assert!(label.starts_with("Alice, needle"));
        assert!(!label.contains("reaction"));
        assert!(!label.contains("Not seen"));
    }

    #[test]
    fn volume_is_said_as_a_percentage_with_both_ends_named() {
        assert_eq!(volume_announcement(0.0), "Volume: muted");
        assert_eq!(volume_announcement(1.0), "Volume: full");
        assert_eq!(volume_announcement(0.85), "Volume: 85 percent");
        // Out-of-range values from a backend never produce a nonsense number.
        assert_eq!(volume_announcement(2.0), "Volume: full");
        assert_eq!(volume_announcement(-1.0), "Volume: muted");
    }

    /// The speed rung exists only in the window that has a speed control,
    /// so the sentence must not promise it in the video window.
    #[test]
    fn the_player_key_map_names_speed_only_where_it_exists() {
        assert!(player_keys(true).contains("change the speed"));
        assert!(!player_keys(false).contains("speed"));
        for keys in [player_keys(true), player_keys(false)] {
            assert!(keys.contains("Up and Down change the volume"));
            assert!(keys.contains("one minute"));
            assert!(keys.contains("five minutes"));
        }
    }

    /// The button once told the user Shift changed the speed; Shift seeks a
    /// minute. Checked against the key table itself, not against a copy.
    #[test]
    fn the_player_button_names_the_speed_keys_the_window_really_binds() {
        use tg_core::playback::{
            playback_command, PlaybackCommand, PlaybackKey, PlaybackModifiers,
        };
        let with_speed = player_button_description(true);
        assert!(with_speed.contains("Control and Shift with Left and Right change the speed"));
        assert!(!with_speed.contains("  "));
        assert_eq!(
            playback_command(PlaybackKey::Right, PlaybackModifiers::new(true, true), true),
            Some(PlaybackCommand::Speed(true))
        );
        assert!(matches!(
            playback_command(
                PlaybackKey::Right,
                PlaybackModifiers::new(false, true),
                true
            ),
            Some(PlaybackCommand::Seek(_))
        ));
        assert!(!player_button_description(false).contains("speed"));
        for description in [with_speed, player_button_description(false)] {
            assert!(description.contains("Space") && description.contains("Escape"));
        }
    }

    /// A full group or a spam limit is not the person's privacy setting;
    /// only a privacy refusal says so, and each cause is said once.
    #[test]
    fn add_member_failures_name_their_own_cause() {
        use tg_core::moderation::AddMemberRefusal;
        let text = add_members_result(
            1,
            &[
                ("Ann".to_owned(), AddMemberRefusal::Privacy),
                ("Bo".to_owned(), AddMemberRefusal::Privacy),
                ("Cy".to_owned(), AddMemberRefusal::ChatFull),
            ],
            false,
        );
        assert_eq!(
            text,
            "1 member added. Ann, Bo could not be added because of their privacy settings. \
             Cy could not be added because this group is full"
        );
        assert_eq!(add_members_result(0, &[], true), "Nobody was added");
    }

    #[test]
    fn a_star_subscription_period_is_said_in_calendar_words() {
        assert_eq!(
            star_subscription_renewal(2_592_000),
            "Subscription renews every month."
        );
        assert_eq!(
            star_subscription_renewal(2 * 2_592_000),
            "Subscription renews every 2 months."
        );
        assert_eq!(
            star_subscription_renewal(2 * 604_800),
            "Subscription renews every 2 weeks."
        );
        assert_eq!(
            star_subscription_renewal(300),
            "Subscription renews every 5 minutes."
        );
        assert_eq!(
            star_subscription_renewal(90),
            "Subscription renews every 90 seconds."
        );
    }

    /// These sentences once carried runs of ten and more spaces — a line
    /// continuation that lost its backslash — which a screen reader speaks as
    /// pauses and a braille display shows as blank cells.
    #[test]
    fn spoken_security_sentences_have_no_runs_of_spaces() {
        use tg_core::launch::FileRisk;
        let sentences = [
            storage_unprotected_announcement("the password store is locked"),
            open_risky_file_detail(FileRisk::Executable),
            open_risky_file_detail(FileRisk::LocalWebPage),
            open_risky_file_refusal("setup.desktop"),
            open_uri_detail("ssh://example.com"),
        ];
        for sentence in sentences {
            assert!(!sentence.contains("  "), "{sentence:?}");
        }
    }

    #[test]
    fn channel_comment_labels_distinguish_empty_and_counted_threads() {
        assert_eq!(comments_label(0), "Leave a comment");
        assert_eq!(comments_label(1), "1 comment");
        assert_eq!(comments_label(4), "4 comments");
        assert_eq!(comments_title(0), "Comments");
    }

    #[test]
    fn a_members_tab_is_named_for_what_the_chat_calls_its_people() {
        assert_eq!(profile_tab_label(ProfileTab::Members, true), "Subscribers");
        assert_eq!(profile_tab_label(ProfileTab::Members, false), "Members");
        assert_eq!(profile_tab_label(ProfileTab::Media, true), "Media");
    }

    /// A request is one sentence: who, when, and the bio it carries.
    #[test]
    fn a_join_request_says_who_when_and_their_bio() {
        let request = tg_core::join_requests::JoinRequest {
            user_id: 5,
            date: NOW - 60,
            bio: "Photographer".into(),
        };
        let label = join_request_label("Ada", "@ada", &request, NOW);
        assert!(label.starts_with("Ada, @ada, asked "), "{label}");
        assert!(label.ends_with(", Photographer"), "{label}");
        let quiet = tg_core::join_requests::JoinRequest {
            user_id: 5,
            date: 0,
            bio: String::new(),
        };
        assert_eq!(join_request_label("Ada", "", &quiet, NOW), "Ada");
        assert_eq!(join_request_summary(0, 0), "Nobody is waiting to join");
        assert_eq!(join_request_summary(2, 2), "2 requests to join");
        assert_eq!(join_request_summary(50, 80), "50 of 80 requests to join");
    }

    #[test]
    fn a_member_row_carries_the_standing_that_explains_it() {
        let member = |name: &str, status, is_bot| ChatMemberEntry {
            user_id: 5,
            member_id: tg_core::types::MessageSender::User(5),
            inviter_user_id: 0,
            tag: String::new(),
            name: name.to_owned(),
            username: String::new(),
            status,
            is_bot,
            reads_all_group_messages: false,
        };
        assert_eq!(
            chat_member_label(&member(
                "Ada",
                ChatMemberStatus::Creator {
                    is_anonymous: false,
                    is_member: true,
                },
                false,
            )),
            "Ada, creator"
        );
        // An ordinary member says nothing extra: it is the default, and
        // repeating it on every row is noise.
        assert_eq!(
            chat_member_label(&member("Bob", ChatMemberStatus::Member, false)),
            "Bob"
        );
        assert_eq!(
            chat_member_label(&member("Helper", ChatMemberStatus::Member, true)),
            "Helper, bot"
        );
        let mut reader = member("Logger", ChatMemberStatus::Member, true);
        reader.reads_all_group_messages = true;
        assert_eq!(
            chat_member_label(&reader),
            "Logger, bot that reads every message"
        );
        let mut named = member("Cleo", ChatMemberStatus::Member, false);
        named.username = "cleo".into();
        assert_eq!(chat_member_label(&named), "Cleo, @cleo");
    }

    #[test]
    fn list_summaries_distinguish_a_partial_page_from_the_whole_list() {
        assert_eq!(chat_member_summary(20, 300, false), "20 of 300 members");
        assert_eq!(chat_member_summary(3, 3, true), "3 subscribers");
        assert_eq!(
            media_result_summary(MediaFilter::Photo, 10, 44),
            "10 of 44 photos"
        );
        assert_eq!(
            media_result_summary(MediaFilter::Audio, 0, 0),
            "No music files in this chat"
        );
        // A list of one says so, not "1 of the photos".
        assert_eq!(media_result_summary(MediaFilter::Photo, 1, 1), "1 photo");
        assert_eq!(
            media_result_summary(MediaFilter::VoiceAndVideoNote, 1, 0),
            "1 voice or video message"
        );
        assert_eq!(
            media_result_summary(MediaFilter::Video, 1, 7),
            "1 of 7 videos"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(media_result_summary(MediaFilter::Photo, 1, 1), "1 fotoğraf");
        });
    }

    #[test]
    fn profile_rows_omit_private_empty_fields() {
        let profile = ChatProfile {
            user_kind: Some(UserKind::Regular),
            username: "alice".into(),
            about: "Hello".into(),
            presence: Some(UserPresence::Online),
            is_premium: true,
            can_set_auto_delete: true,
            can_block: true,
            ..ChatProfile::bare(0, ChatKind::Private { user_id: 5 }, "Alice".into())
        };
        let rows = chat_profile_rows(&profile, NOW);
        let row = |name: String| rows.iter().find(|row| row.name == name);
        assert_eq!(
            row(t!("content-profile-username")).map(|row| row.value.as_str()),
            Some("@alice")
        );
        assert_eq!(
            row(t!("content-profile-status")).map(|row| row.value.as_str()),
            Some("Online")
        );
        assert_eq!(
            row(t!("content-profile-account")).map(|row| row.value.as_str()),
            Some("Telegram Premium")
        );
        assert!(row(t!("content-profile-phone")).is_none());
    }

    #[test]
    fn the_identifiers_worth_passing_on_are_the_copyable_rows() {
        let profile = ChatProfile {
            username: "@news".into(),
            about: "Daily".into(),
            member_count: Some(3),
            invite_link: "https://t.me/+abc".into(),
            can_get_members: true,
            ..ChatProfile::bare(0, ChatKind::Supergroup { is_channel: true }, "News".into())
        };
        let rows = chat_profile_rows(&profile, NOW);
        let row = |name: String| {
            let found = rows.iter().find(|row| row.name == name);
            found.unwrap_or_else(|| panic!("no {name} row"))
        };
        // A single leading sigil, whichever way TDLib gave it to us.
        assert_eq!(
            row(t!("content-profile-username")).copy.as_deref(),
            Some("@news")
        );
        assert_eq!(
            row(t!("content-profile-invite-link")).copy.as_deref(),
            Some("https://t.me/+abc")
        );
        assert_eq!(
            row(t!("content-profile-about")).copy.as_deref(),
            Some("Daily")
        );
        // Counts and types are facts, not identifiers: nothing to copy.
        assert!(row(t!("content-profile-subscribers")).copy.is_none());
        assert!(row(t!("content-profile-type")).copy.is_none());
        assert_eq!(
            row(t!("content-profile-username")).narration(),
            "Username, @news, press Enter to copy"
        );
        assert_eq!(row(t!("content-profile-type")).narration(), "Type, Channel");
        assert_eq!(
            profile_row_copied(row(t!("content-profile-username"))),
            "Username copied"
        );
    }

    /// The bio still copies, and each thing in it that can be followed is
    /// a row of its own straight after it.
    #[test]
    fn a_bio_lists_what_can_be_followed_after_it() {
        let profile = ChatProfile {
            about: "Writing at example.com, news in @daily".into(),
            about_links: vec![
                MessageLink {
                    label: "example.com".into(),
                    action: LinkAction::Open("example.com".into()),
                },
                MessageLink {
                    label: "@daily".into(),
                    action: LinkAction::Mention("@daily".into()),
                },
            ],
            ..ChatProfile::bare(5, ChatKind::Private { user_id: 5 }, "Ada".into())
        };
        let rows = chat_profile_rows(&profile, NOW);
        let about = rows
            .iter()
            .position(|row| row.name == "About" && row.link.is_none())
            .expect("the bio row");
        assert!(rows[about].copy.is_some());
        let links = &rows[about + 1..about + 3];
        assert_eq!(links[0].narration(), "In the bio, example.com");
        assert_eq!(links[1].narration(), "In the bio, @daily, open chat");
        assert!(links
            .iter()
            .all(|row| row.copy.is_none() && row.link.is_some()));
        // A tg://user link names the person it opens, not the word "user".
        assert_eq!(
            message_link_label(&MessageLink {
                label: "Ada".into(),
                action: LinkAction::Open("tg://user?id=5".into()),
            }),
            "Ada, open chat"
        );
    }

    /// The id is the last row and copies as plain digits; a restriction is
    /// said right after the type; a bot says what it can read.
    #[test]
    fn the_id_restriction_and_bot_access_rows() {
        let channel = ChatProfile {
            restriction_reason: "Unavailable in your country".into(),
            has_sensitive_content: true,
            ..ChatProfile::bare(
                -1_001_234_567_890,
                ChatKind::Supergroup { is_channel: true },
                "News".into(),
            )
        };
        let rows = chat_profile_rows(&channel, NOW);
        assert_eq!(rows[1].name, t!("content-profile-restriction"));
        assert_eq!(
            rows[1].value,
            "Unavailable in your country. Content marked as sensitive"
        );
        let id = rows.last().expect("an id row");
        assert_eq!(id.copy.as_deref(), Some("-1001234567890"));
        assert_eq!(id.narration(), "ID, -1001234567890, press Enter to copy");

        let bot = |reads| ChatProfile {
            user_kind: Some(UserKind::Bot),
            reads_all_group_messages: reads,
            ..ChatProfile::bare(9, ChatKind::Private { user_id: 9 }, "Helper".into())
        };
        let access = |profile: &ChatProfile| {
            chat_profile_rows(profile, NOW)
                .into_iter()
                .find(|row| row.name == t!("content-profile-group-messages"))
                .map(|row| row.value)
        };
        assert_eq!(
            access(&bot(true)).as_deref(),
            Some("Reads every message in its groups")
        );
        assert_eq!(
            access(&bot(false)).as_deref(),
            Some("Reads only commands and messages addressed to it")
        );
        let person = ChatProfile {
            user_kind: Some(UserKind::Regular),
            ..bot(true)
        };
        assert_eq!(access(&person), None);
        // Nothing restricted, nothing said.
        assert!(chat_profile_rows(&person, NOW)
            .iter()
            .all(|row| row.name != t!("content-profile-restriction")));
    }

    #[test]
    fn chat_row_basic_order() {
        let mut c = chat("Alice");
        c.unread_count = 5;
        c.is_muted = true;
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        let name_pos = label.find("Alice").unwrap();
        let unread_pos = label.find(&t!("chats-row-unread", count = 5)).unwrap();
        let muted_pos = label.find(&t!("chats-row-muted")).unwrap();
        let content_pos = label.find("hello there").unwrap();
        assert!(name_pos < unread_pos && unread_pos < muted_pos && muted_pos < content_pos);
    }

    #[test]
    fn chat_row_draft_wins_over_last_message() {
        let mut c = chat("Alice");
        c.draft = Some(Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("unfinished thought"),
        });
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        assert!(label.contains("Draft: unfinished thought"));
        assert!(!label.contains("hello there"));
    }

    /// A draft can come from another device, so its text is filtered like a
    /// message's before the row, its preview or the restored-draft
    /// announcement speak it.
    #[test]
    fn a_drafts_text_is_cleaned_wherever_it_is_spoken() {
        let mut c = chat("Alice");
        let draft = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("hi\u{202E}x\u{2028}y"),
        };
        c.draft = Some(draft.clone());
        let facts = ChatRowFacts::default();
        for spoken in [
            chat_row_label(&c, &facts, NOW),
            chat_row_preview(&c, &facts),
            chat_row_preview_parts(&c, &facts).1,
            draft_restored_announcement(&draft),
        ] {
            assert!(!spoken.contains('\u{202E}'), "{spoken:?}");
            assert!(!spoken.contains('\u{2028}'), "{spoken:?}");
            assert!(spoken.contains("hix"), "{spoken:?}");
        }
    }

    #[test]
    fn empty_title_falls_back_to_user_then_placeholder() {
        let mut c = chat("");
        let facts = ChatRowFacts {
            fallback_title: "Ada Lovelace".into(),
            ..Default::default()
        };
        assert_eq!(chat_display_title(&c, &facts), "Ada Lovelace");
        assert!(chat_row_label(&c, &facts, NOW).starts_with("Ada Lovelace"));

        // Nothing known at all: never speak an unnamed row.
        let bare = ChatRowFacts::default();
        assert_eq!(chat_display_title(&c, &bare), "Deleted account");
        c.kind = ChatKind::Supergroup { is_channel: true };
        assert_eq!(chat_display_title(&c, &bare), "Unnamed chat");
        assert!(chat_row_label(&c, &bare, NOW).starts_with("Channel, Unnamed chat"));
    }

    #[test]
    fn present_title_wins_over_fallback() {
        let c = chat("Alice");
        let facts = ChatRowFacts {
            fallback_title: "stale".into(),
            ..Default::default()
        };
        assert_eq!(chat_display_title(&c, &facts), "Alice");
    }

    #[test]
    fn service_content_is_spoken_as_human_text() {
        let content = MessageContent::Service("joined Telegram".into());
        assert_eq!(content_summary(&content), "joined Telegram");
    }

    #[test]
    fn selectable_message_text_preserves_authored_text_and_captions() {
        let message = text_message(10, "first line\nsecond line", false);
        assert_eq!(selectable_message_text(&message), "first line\nsecond line");

        let mut captioned = message;
        captioned.content = MessageContent::Photo {
            caption: "only the caption".into(),
            file: Default::default(),
        };
        assert_eq!(selectable_message_text(&captioned), "only the caption");
    }

    #[test]
    fn selectable_message_text_falls_back_for_content_without_text() {
        let mut message = text_message(10, "discarded", false);
        message.content = MessageContent::Service("Alice joined".into());
        assert_eq!(selectable_message_text(&message), "Alice joined");
    }

    #[test]
    fn secret_chat_speaks_no_content() {
        let mut c = chat("Bob");
        c.kind = ChatKind::Secret {
            user_id: 5,
            secret_chat_id: 1,
        };
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        assert!(label.starts_with("Secret chat"));
        assert!(!label.contains("hello there"));
    }

    #[test]
    fn the_edit_announcement_drops_bidi_overrides() {
        assert_eq!(
            editing_announcement("pay \u{202E}gnp.exe"),
            format!(
                "Editing message: {}",
                tg_core::text::sanitize_spoken("pay \u{202E}gnp.exe")
            )
        );
        assert!(!editing_announcement("pay \u{202E}gnp.exe").contains('\u{202E}'));
    }

    /// The visible line once showed a secret chat's last message while the
    /// narration correctly withheld it.
    #[test]
    fn secret_chat_shows_no_content_either() {
        let mut c = chat("Bob");
        c.kind = ChatKind::Secret {
            user_id: 5,
            secret_chat_id: 1,
        };
        assert!(chat_row_label(&chat("Bob"), &ChatRowFacts::default(), NOW).contains("hello there"));
        assert!(!chat_row_preview(&c, &ChatRowFacts::default()).contains("hello there"));
        assert!(chat_row_preview(&chat("Bob"), &ChatRowFacts::default()).contains("hello there"));
    }

    /// A secret chat's row, spoken, shown and split for the list's prefix,
    /// carries its state and nothing of a draft or a last message; with no
    /// state known yet it carries nothing at all.
    #[test]
    fn a_secret_chat_row_shows_its_state_and_never_its_content() {
        use tg_core::types::{SecretChat, SecretChatState};
        let mut c = chat("Bob");
        c.kind = ChatKind::Secret {
            user_id: 5,
            secret_chat_id: 1,
        };
        c.draft = Some(Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("unsent words"),
        });
        let facts = ChatRowFacts {
            last_sender_name: "Bob".into(),
            secret_chat: Some(SecretChat {
                id: 1,
                user_id: 5,
                state: SecretChatState::Pending,
                is_outbound: true,
                key_hash: Vec::new(),
                layer: 0,
            }),
            ..ChatRowFacts::default()
        };
        let state = secret_chat_state_label(
            SecretChatState::Pending,
            true,
            &chat_display_title(&c, &facts),
        );
        let label = chat_row_label(&c, &facts, NOW);
        let preview = chat_row_preview(&c, &facts);
        let parts = chat_row_preview_parts(&c, &facts);
        assert!(label.contains(&state), "{label}");
        assert_eq!(preview, state);
        assert_eq!(parts, (None, state.clone()));
        for leaked in ["unsent words", "hello there"] {
            assert!(!label.contains(leaked), "{label}");
            assert!(!preview.contains(leaked), "{preview}");
        }

        let unknown = ChatRowFacts::default();
        assert_eq!(chat_row_preview(&c, &unknown), "");
        assert_eq!(chat_row_preview_parts(&c, &unknown), (None, String::new()));
        let label = chat_row_label(&c, &unknown, NOW);
        assert!(!label.contains("unsent words") && !label.contains("hello there"));
    }

    /// Every part a message row can say, present at once, in the order the
    /// narration fixes. Comments are said only for a channel post and
    /// delivery never is, so the two messages between them say everything.
    #[test]
    fn every_part_of_a_message_is_said_in_its_fixed_order() {
        use tg_core::types::{ForwardOrigin, MessageReplyInfo};
        let origin = ForwardOrigin::HiddenUser { name: "Cy".into() };
        let facts = MessageRowFacts {
            sender_name: "Ann".into(),
            reply_sender: "Bob".into(),
            reply_preview: "the question".into(),
            is_read_by_recipient: false,
            forward_source: "Cy".into(),
        };
        let base = Message {
            reply_to: Some(ReplyTo {
                chat_id: 1,
                message_id: 5,
                quote_text: String::new(),
            }),
            forward_origin: Some(origin.clone()),
            is_pinned: true,
            edit_date: NOW - 10,
            ..text_message(10, "the answer", false)
        };
        let reply = t!(
            "chats-message-reply-to-preview",
            name = "Bob",
            preview = "the question"
        );
        let forward = forward_label(&origin, "Cy");
        let content = content_details(&base.content);
        let pinned = t!("chats-message-pinned");
        let edited = t!("chats-message-edited");
        let when = When::of(base.date, NOW);
        let (key, time, date) = (when.key(), when.time(), when.date());
        let received = t!(
            "chats-message-received",
            when = key,
            time = time.as_str(),
            date = date.as_str()
        );
        let sent = t!(
            "chats-message-sent",
            when = key,
            time = time.as_str(),
            date = date.as_str()
        );

        let post = Message {
            is_channel_post: true,
            reply_info: Some(MessageReplyInfo {
                reply_count: 3,
                last_read_inbox_message_id: 0,
                last_read_outbox_message_id: 0,
                last_message_id: 0,
            }),
            ..base.clone()
        };
        let comments = comments_label(3);
        assert_eq!(
            message_row_label(&post, &facts, NOW),
            ["Ann", &reply, &forward, &content, &comments, &pinned, &edited, &received].join(", ")
        );

        let mine = Message {
            is_outgoing: true,
            ..base
        };
        let not_seen = t!("chats-message-not-seen");
        assert_eq!(
            message_row_label(&mine, &facts, NOW),
            ["Ann", &reply, &forward, &content, &pinned, &edited, &sent, &not_seen].join(", ")
        );
    }

    /// What a media message says in the chat list (the kind and its words)
    /// against what its row says (also the file's name without a caption,
    /// the performer, "Not played", the length, and the size while the file
    /// is only on the server), for every kind the other tests leave out.
    #[test]
    fn details_add_length_state_and_remote_size_to_every_media_kind() {
        use tg_core::types::{FileRef, Poll, PollKind, SharedContact};
        let remote = FileRef {
            expected_size: 2048,
            ..Default::default()
        };
        let downloaded = FileRef {
            size: 2048,
            is_downloading_completed: true,
            local_path: "/cache/f".into(),
            ..Default::default()
        };
        let size = format_size(2048);
        let join = |parts: &[&str]| parts.join(", ");
        let video = t!("content-video");
        let gif = t!("content-gif");
        let music = t!("content-music");
        let round = t!("content-round-message");
        let not_played = t!("content-not-played");
        let poll = t!("content-poll");
        let votes = t!("content-poll-votes", count = 4);
        let contact = t!("content-contact");
        let rows: Vec<(MessageContent, String, String)> = vec![
            (
                MessageContent::Video {
                    caption: String::new(),
                    file: remote.clone(),
                    duration: 65,
                    file_name: "clip.mp4".into(),
                },
                join(&[&video]),
                join(&[&video, "clip.mp4", "1:05", &size]),
            ),
            (
                MessageContent::Video {
                    caption: "at the beach".into(),
                    file: downloaded.clone(),
                    duration: 65,
                    file_name: "clip.mp4".into(),
                },
                join(&[&video, "at the beach"]),
                join(&[&video, "at the beach", "1:05"]),
            ),
            (
                MessageContent::Animation {
                    caption: String::new(),
                    file: remote.clone(),
                    duration: 3,
                },
                join(&[&gif]),
                join(&[&gif, "0:03", &size]),
            ),
            (
                MessageContent::Audio {
                    caption: String::new(),
                    file: remote.clone(),
                    duration: 200,
                    title: "Song".into(),
                    performer: "Band".into(),
                },
                join(&[&music, "Song"]),
                join(&[&music, "Song", "Band", "3:20", &size]),
            ),
            (
                MessageContent::VideoNote {
                    file: remote.clone(),
                    duration: 12,
                    is_listened: false,
                },
                join(&[&round]),
                join(&[&round, &not_played, "0:12", &size]),
            ),
            (
                MessageContent::VideoNote {
                    file: downloaded,
                    duration: 12,
                    is_listened: true,
                },
                join(&[&round]),
                join(&[&round, "0:12"]),
            ),
            (
                MessageContent::Poll(Poll {
                    id: 1,
                    question: "Lunch?".into(),
                    options: Vec::new(),
                    total_voter_count: 4,
                    can_see_results: true,
                    is_anonymous: false,
                    allows_multiple_answers: false,
                    allows_revoting: true,
                    is_closed: false,
                    vote_restriction: String::new(),
                    kind: PollKind::Regular,
                    option_order: Vec::new(),
                }),
                join(&[&poll, "Lunch?"]),
                join(&[&poll, "Lunch?", &votes]),
            ),
            (
                MessageContent::Contact(SharedContact {
                    first_name: "Ann".into(),
                    last_name: "Lee".into(),
                    phone_number: "+15550100".into(),
                    user_id: 0,
                }),
                join(&[&contact, "Ann Lee"]),
                join(&[&contact, "Ann Lee", "+15550100"]),
            ),
        ];
        for (content, summary, details) in rows {
            assert_eq!(content_summary(&content), summary, "{content:?}");
            assert_eq!(content_details(&content), details, "{content:?}");
        }
    }

    #[test]
    fn message_row_reply_and_read_order() {
        let mut m = text_message(10, "the answer", true);
        m.reply_to = Some(ReplyTo {
            chat_id: 1,
            message_id: 5,
            quote_text: String::new(),
        });
        let facts = MessageRowFacts {
            sender_name: String::new(),
            reply_sender: "Alice".into(),
            reply_preview: "the question".into(),
            is_read_by_recipient: true,
            forward_source: String::new(),
        };
        let label = message_row_label(&m, &facts, NOW);
        let reply_pos = label
            .find(&t!(
                "chats-message-reply-to-preview",
                name = "Alice",
                preview = "the question"
            ))
            .unwrap();
        let content_pos = label.find("the answer").unwrap();
        assert!(reply_pos < content_pos);
        assert!(label.ends_with("Seen"));
    }

    /// A channel post is forwarded from the channel; whoever signed it is
    /// named as its author, never as its source.
    #[test]
    fn a_forward_names_its_source_and_then_its_signer() {
        use tg_core::types::ForwardOrigin;
        let channel = ForwardOrigin::Chat {
            chat_id: -1001,
            author_signature: "Alice".into(),
        };
        assert_eq!(
            forward_label(&channel, "Tech News"),
            "Forwarded from Tech News, by Alice"
        );
        let unsigned = ForwardOrigin::Chat {
            chat_id: -1001,
            author_signature: String::new(),
        };
        assert_eq!(
            forward_label(&unsigned, "Tech News"),
            "Forwarded from Tech News"
        );
        assert_eq!(
            forward_label(&ForwardOrigin::User(5), "Bob"),
            "Forwarded from Bob"
        );
        // Unknown to the store: the signer does not stand in for the source.
        assert_eq!(forward_label(&channel, ""), "Forwarded");
        assert_eq!(
            tg_i18n::with_language("tr", || forward_label(&channel, "Tech News")),
            "Şuradan iletildi: Tech News, yazan: Alice"
        );

        let mut m = text_message(10, "news", false);
        m.forward_origin = Some(channel);
        let facts = MessageRowFacts {
            forward_source: "Tech News".into(),
            ..Default::default()
        };
        let label = message_row_label(&m, &facts, NOW);
        let forward = label
            .find(&t!(
                "chats-message-forwarded-from-by",
                name = "Tech News",
                author = "Alice"
            ))
            .unwrap();
        assert!(forward < label.find("news,").unwrap(), "{label}");
        let details = message_details(&m, None, Some("Tech News"));
        assert!(details.contains(&("Forwarded from".into(), "Tech News".into())));
        assert!(details.contains(&("Signed by".into(), "Alice".into())));
    }

    /// Delivery state must never precede the message text.
    #[test]
    fn delivery_state_comes_after_content_and_time() {
        let m = text_message(10, "sent this", true);
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        let content = label.find("sent this").unwrap();
        let time = label.find("sent at").unwrap();
        let not_seen = t!("chats-message-not-seen");
        let state = label.find(&not_seen).unwrap();
        assert!(content < time && time < state, "{label}");
        assert!(label.ends_with(&not_seen));

        let facts = MessageRowFacts {
            is_read_by_recipient: true,
            ..Default::default()
        };
        let label = message_row_label(&m, &facts, NOW);
        assert!(label.ends_with("Seen"));
        assert!(!label.contains("Not seen"));
    }

    /// A message TDLib gave no time for once read "…, sent , Not seen": the
    /// date case of the time phrase, with an empty date in it.
    #[test]
    fn a_message_without_a_time_has_no_time_phrase() {
        let mut m = text_message(10, "undated", true);
        m.date = 0;
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        assert_eq!(label, "undated, Not seen");

        let mut incoming = text_message(11, "undated", false);
        incoming.date = 0;
        let label = message_row_label(&incoming, &MessageRowFacts::default(), NOW);
        assert_eq!(label, "undated");
    }

    /// Incoming messages and channel posts have no delivery state to report.
    #[test]
    fn incoming_and_channel_posts_have_no_delivery_state() {
        let incoming = text_message(10, "hi", false);
        let label = message_row_label(&incoming, &MessageRowFacts::default(), NOW);
        assert!(!label.contains("Seen"));

        let mut post = text_message(11, "announcement", true);
        post.is_channel_post = true;
        let label = message_row_label(&post, &MessageRowFacts::default(), NOW);
        assert!(!label.contains("Seen"));
    }

    /// A message that has not gone says so in place of its delivery state,
    /// and offers a retry only when TDLib says one can work: the message
    /// menu offers none otherwise (`actions::can_retry_send`).
    #[test]
    fn pending_and_failed_states_replace_the_delivery_state() {
        let failed = |error: &str, can_retry| SendingState::Failed {
            error: error.into(),
            can_retry,
        };
        let reason = "Network unavailable";
        for (state, said) in [
            (SendingState::Pending, t!("chats-message-sending")),
            (
                failed(reason, true),
                t!("chats-message-failed-error", error = reason),
            ),
            (failed("", true), t!("chats-message-failed")),
            (
                failed(reason, false),
                t!("chats-message-failed-error-no-retry", error = reason),
            ),
            (failed("", false), t!("chats-message-failed-no-retry")),
        ] {
            let mut m = text_message(10, "sent this", true);
            m.sending_state = state;
            let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
            assert!(label.ends_with(&said), "{label}");
            assert!(!label.contains(&t!("chats-message-not-seen")), "{label}");
            assert!(!label.contains(&t!("chats-message-seen")), "{label}");
        }
        let final_failure = |error| {
            let mut m = text_message(10, "sent this", true);
            m.sending_state = failed(error, false);
            message_row_label(&m, &MessageRowFacts::default(), NOW)
        };
        assert!(!final_failure(reason).contains("retry"));
        assert!(!final_failure("").contains("retry"));
    }

    #[test]
    fn voice_note_speaks_unplayed_state_and_duration() {
        let content = MessageContent::VoiceNote {
            caption: String::new(),
            file: tg_core::types::FileRef {
                expected_size: 12_800,
                ..Default::default()
            },
            duration: 7,
            is_listened: false,
        };
        // Preview stays short; narration carries the details.
        assert_eq!(content_summary(&content), "Voice message");
        assert_eq!(
            content_details(&content),
            "Voice message, Not played, 0:07, 12.5 KB"
        );

        let played = MessageContent::VoiceNote {
            caption: String::new(),
            file: tg_core::types::FileRef {
                size: 12_800,
                is_downloading_completed: true,
                local_path: "/cache/a.oga".into(),
                ..Default::default()
            },
            duration: 65,
            is_listened: true,
        };
        // Downloaded: no size. Played: no "Not played".
        assert_eq!(content_details(&played), "Voice message, 1:05");
    }

    #[test]
    fn media_captions_are_spoken_in_previews_and_narration() {
        let content = MessageContent::Photo {
            caption: "at the beach".into(),
            file: tg_core::types::FileRef {
                is_downloading_completed: true,
                ..Default::default()
            },
        };
        assert_eq!(content_summary(&content), "Photo, at the beach");
        assert_eq!(content_details(&content), "Photo, at the beach");
    }

    #[test]
    fn documents_lead_with_their_file_name() {
        let content = MessageContent::Document {
            caption: String::new(),
            file: tg_core::types::FileRef {
                size: 2_202_009,
                ..Default::default()
            },
            file_name: "report.pdf".into(),
        };
        assert_eq!(content_summary(&content), "report.pdf");
        assert_eq!(content_details(&content), "report.pdf, 2.1 MB");
    }

    #[test]
    fn duration_and_size_formatting() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(9), "0:09");
        assert_eq!(format_duration(3723), "1:02:03");
        assert_eq!(format_size(512), "512 bytes");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5_242_880), "5.0 MB");
    }

    #[test]
    fn pinned_state_is_narrated_after_the_content() {
        let mut m = text_message(10, "important", false);
        m.is_pinned = true;
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        let content = label.find("important").unwrap();
        let pinned = label.find(&t!("chats-message-pinned")).unwrap();
        assert!(content < pinned, "{label}");
    }

    #[test]
    fn date_labels() {
        let today = tg_core::history::local_day(NOW);
        assert_eq!(date_separator_label(today, NOW), "Today");
        assert_eq!(date_separator_label(today - 1, NOW), "Yesterday");
        assert!(date_separator_label(today - 40, NOW).contains("20"));
    }

    #[test]
    fn reaction_labels_count_and_identify_my_choice() {
        assert_eq!(reaction_label("😀", 1, false), "😀: 1 reaction");
        assert_eq!(
            reaction_label("👍", 3, true),
            "👍: 3 reactions, you reacted"
        );
    }

    // -- Bots ------------------------------------------------------------

    /// The whole point of the link region: "Click here" alone tells the user
    /// nothing, so the destination is appended.
    #[test]
    fn an_opaque_link_label_gains_its_destination() {
        let link = MessageLink {
            label: "Click here".into(),
            action: LinkAction::Open("https://t.me/example".into()),
        };
        assert_eq!(message_link_label(&link), "Click here, t.me");
    }

    /// …and a label that already is the address does not say it twice.
    #[test]
    fn a_self_describing_link_is_left_alone() {
        let link = MessageLink {
            label: "https://t.me/example".into(),
            action: LinkAction::Open("https://t.me/example".into()),
        };
        assert_eq!(message_link_label(&link), "https://t.me/example");
    }

    #[test]
    fn invite_preview_names_the_chat_size_and_join_request() {
        let invite = ChatInvite {
            chat_id: 0,
            kind: InviteChatKind::Channel,
            title: "News".into(),
            description: "Daily updates".into(),
            member_count: 42,
            creates_join_request: true,
            requires_subscription: false,
        };
        assert_eq!(
            chat_invite_preview(&invite),
            "Channel. 42 subscribers. Daily updates. An administrator must approve your request"
        );
    }

    /// The row carries the button role, so the name must not say "button".
    #[test]
    fn a_menu_button_is_named_by_its_own_text() {
        let button = MenuButton {
            text: "Subscribe".into(),
            action: ButtonAction::Callback("ZGF0YQ==".into()),
        };
        let label = menu_button_label(&button);
        assert_eq!(label, "Subscribe");
        assert!(!label.contains("button"));
    }

    #[test]
    fn a_button_that_leaves_telegram_says_where_it_goes() {
        let button = MenuButton {
            text: "Open".into(),
            action: ButtonAction::Url("https://example.com/a".into()),
        };
        assert_eq!(menu_button_label(&button), "Open, opens example.com");
    }

    /// A button this client cannot honour says so rather than doing nothing.
    #[test]
    fn an_unsupported_button_admits_it() {
        let button = MenuButton {
            text: "Play".into(),
            action: ButtonAction::Unsupported("inlineKeyboardButtonTypeCallbackGame".into()),
        };
        assert!(menu_button_label(&button).contains("not supported"));
    }

    #[test]
    fn a_buy_button_names_the_checkout_before_it_opens() {
        let button = MenuButton {
            text: "Pay".into(),
            action: ButtonAction::Buy,
        };
        assert_eq!(menu_button_label(&button), "Pay, opens secure checkout");
    }

    #[test]
    fn a_command_without_a_description_has_no_trailing_comma() {
        let bare = BotCommand {
            command: "start".into(),
            description: String::new(),
            bot_username: String::new(),
        };
        assert_eq!(bot_command_label(&bare), "/start");
        let described = BotCommand {
            command: "kick".into(),
            description: "Remove a member".into(),
            bot_username: "moderator".into(),
        };
        assert_eq!(
            bot_command_label(&described),
            "/kick@moderator, Remove a member"
        );
    }

    /// An empty answer still confirms the press; silence would read as a
    /// button that did nothing.
    #[test]
    fn a_silent_bot_still_confirms_the_press() {
        assert_eq!(callback_answer_announcement("   "), "Sent to the bot");
        assert_eq!(callback_answer_announcement(" Done "), "Done");
    }

    /// The bot chose the answer, so it is filtered like every other string
    /// a bot writes before it is spoken; nothing visible left is silence.
    #[test]
    fn a_bots_answer_is_cleaned_before_it_is_spoken() {
        assert_eq!(callback_answer_announcement("Done\u{202E}\u{200B}"), "Done");
        assert_eq!(
            callback_answer_announcement(" \u{2066}\u{200B} "),
            "Sent to the bot"
        );
    }

    /// Focus never leaves the message box, so this string is the only thing
    /// the user hears when the selection moves — it has to carry the command
    /// and what it does.
    #[test]
    fn a_moved_selection_says_the_command_and_its_description() {
        let command = BotCommand {
            command: "kick".into(),
            description: "Remove a member".into(),
            bot_username: String::new(),
        };
        assert_eq!(
            command_selection_announcement(&command, None),
            "/kick, Remove a member"
        );
    }

    /// The size is said once, on the same utterance as the first command,
    /// rather than as a separate event before it.
    #[test]
    fn the_opening_utterance_carries_both_the_count_and_the_first_command() {
        let command = BotCommand {
            command: "start".into(),
            description: "Start the bot".into(),
            bot_username: String::new(),
        };
        let text = command_selection_announcement(&command, Some(4));
        assert!(text.contains("4 commands"), "{text}");
        assert!(text.contains("/start, Start the bot"), "{text}");
    }

    #[test]
    fn mention_rows_name_the_person_and_primary_username() {
        let candidate = MentionCandidate {
            user_id: 5,
            first_name: "Alice".into(),
            last_name: "Ng".into(),
            usernames: vec!["alice".into()],
            is_bot: false,
        };
        assert_eq!(mention_candidate_label(&candidate), "Alice Ng, @alice");
        let opening = mention_selection_announcement(&candidate, Some(3));
        assert!(opening.contains("3 people"), "{opening}");
        assert!(opening.contains("Alice Ng, @alice"), "{opening}");
    }

    #[test]
    fn private_header_uses_privacy_preserving_presence() {
        let label = conversation_header_status(
            ChatKind::Private { user_id: 5 },
            Some(UserKind::Regular),
            Some(UserPresence::Recently),
            0,
            0,
            &[],
            None,
            NOW,
        );
        assert_eq!(label, "Last seen recently");
    }

    #[test]
    fn group_header_combines_members_and_online_people() {
        let label = conversation_header_status(
            ChatKind::Supergroup { is_channel: false },
            None,
            None,
            42,
            7,
            &[],
            None,
            NOW,
        );
        assert_eq!(label, "42 members, 7 online");
    }

    #[test]
    fn group_actions_replace_counts_and_name_typists() {
        let actions = vec![
            HeaderAction {
                sender: "Alice".into(),
                kind: ChatActionKind::Typing,
            },
            HeaderAction {
                sender: "Bob".into(),
                kind: ChatActionKind::UploadingPhoto,
            },
            HeaderAction {
                sender: "Carol".into(),
                kind: ChatActionKind::Typing,
            },
        ];
        let label = conversation_header_status(
            ChatKind::BasicGroup,
            None,
            None,
            42,
            7,
            &actions,
            None,
            NOW,
        );
        assert_eq!(label, "Alice, Bob and 1 more are typing");
    }

    #[test]
    fn one_group_action_keeps_its_specific_kind() {
        let actions = [HeaderAction {
            sender: "Alice".into(),
            kind: ChatActionKind::RecordingVoiceNote,
        }];
        let label = conversation_header_status(
            ChatKind::BasicGroup,
            None,
            None,
            42,
            7,
            &actions,
            None,
            NOW,
        );
        assert_eq!(label, "Alice is recording a voice message");
    }

    /// Focus does not move when a bot swaps its menu, so this string is the
    /// only signal the user gets that everything under the cursor changed.
    #[test]
    fn a_replaced_menu_announces_its_new_size_and_the_focused_row() {
        let text = menu_updated_announcement(3, "Balance");
        assert!(text.starts_with("Menu updated"), "{text}");
        assert!(text.contains("3 buttons"), "{text}");
        assert!(text.ends_with("Balance"), "{text}");
    }

    fn secret(state: SecretChatState, is_outbound: bool) -> SecretChat {
        SecretChat {
            id: 1,
            user_id: 5,
            state,
            is_outbound,
            key_hash: Vec::new(),
            layer: 101,
        }
    }

    #[test]
    fn a_secret_chat_names_who_is_being_waited_for() {
        assert_eq!(
            secret_chat_state_label(SecretChatState::Pending, true, "Alice"),
            "Waiting for Alice to come online"
        );
        assert_eq!(
            secret_chat_state_label(SecretChatState::Ready, true, "Alice"),
            "Alice joined your secret chat"
        );
        assert_eq!(
            secret_chat_state_label(SecretChatState::Ready, false, "Alice"),
            "You joined the secret chat"
        );
        assert_eq!(
            secret_chat_state_label(SecretChatState::Closed, false, "Alice"),
            "Secret chat cancelled"
        );
    }

    /// The header sits beside the name, so repeating it there would make the
    /// title button read "Alice, waiting for Alice…".
    #[test]
    fn the_header_reports_a_secret_chat_that_cannot_carry_messages_yet() {
        let pending = secret(SecretChatState::Pending, true);
        assert_eq!(
            conversation_header_status(
                ChatKind::Secret {
                    user_id: 5,
                    secret_chat_id: 1
                },
                Some(UserKind::Regular),
                Some(UserPresence::Online),
                0,
                0,
                &[],
                Some(&pending),
                NOW,
            ),
            "Waiting for the other person to come online"
        );
        // A ready one is an ordinary private chat again.
        let ready = secret(SecretChatState::Ready, true);
        assert_eq!(
            conversation_header_status(
                ChatKind::Secret {
                    user_id: 5,
                    secret_chat_id: 1
                },
                Some(UserKind::Regular),
                Some(UserPresence::Online),
                0,
                0,
                &[],
                Some(&ready),
                NOW,
            ),
            "Online"
        );
    }

    #[test]
    fn self_destruct_timers_are_spelled_out_for_speech() {
        assert_eq!(self_destruct_timer_label(0), "Off");
        assert_eq!(self_destruct_timer_label(1), "1 second");
        assert_eq!(self_destruct_timer_label(15), "15 seconds");
        assert_eq!(self_destruct_timer_label(60), "1 minute");
        assert_eq!(self_destruct_timer_label(60 * 60), "1 hour");
        assert_eq!(self_destruct_timer_label(60 * 60 * 24), "1 day");
        assert_eq!(self_destruct_timer_label(60 * 60 * 24 * 7), "1 week");
    }

    /// A timer is said as exactly the length it is, never rounded down to a
    /// coarser unit: Settings' own "After 1 month" is 31 days, not 4 weeks.
    #[test]
    fn a_timer_is_said_in_the_largest_unit_that_divides_it() {
        const DAY: i64 = 60 * 60 * 24;
        assert_eq!(self_destruct_timer_label(2_678_400), "31 days");
        assert_eq!(self_destruct_timer_label(10 * DAY), "10 days");
        assert_eq!(self_destruct_timer_label(90 * DAY), "90 days");
        assert_eq!(self_destruct_timer_label(365 * DAY), "365 days");
        assert_eq!(self_destruct_timer_label(14 * DAY), "2 weeks");
        assert_eq!(self_destruct_timer_label(90 * 60), "90 minutes");
        assert_eq!(self_destruct_timer_label(61), "61 seconds");
        assert_eq!(self_destruct_timer_label(-5), "Off");
    }

    /// The fingerprint is compared by ear or by eye against another device,
    /// so it is grouped; one 64-character run cannot be checked.
    #[test]
    fn the_encryption_key_is_grouped_uppercase_hex() {
        let hash: Vec<u8> = (0u8..16).collect();
        let text = encryption_key_text(&hash);
        assert_eq!(text, "00 01 02 03  04 05 06 07\n08 09 0A 0B  0C 0D 0E 0F");
        assert!(encryption_key_text(&[]).is_empty());
        let description = encryption_key_description("Alice");
        assert!(description.contains("Alice's device"), "{description}");
    }

    fn call_participant(is_current_user: bool) -> GroupCallParticipant {
        GroupCallParticipant {
            participant_id: tg_core::types::MessageSender::User(1),
            audio_source_id: 1,
            bio: String::new(),
            is_current_user,
            is_speaking: false,
            is_hand_raised: false,
            can_be_muted_for_all_users: true,
            can_be_unmuted_for_all_users: false,
            is_muted_for_all_users: false,
            is_muted_for_current_user: false,
            can_unmute_self: true,
            volume_level: 10_000,
            order: "5".into(),
        }
    }

    #[test]
    fn a_video_chat_control_names_the_state_it_is_in() {
        assert_eq!(video_chat_entry_label(&VideoChatEntry::None, NOW), None);
        assert_eq!(
            video_chat_entry_label(&VideoChatEntry::Start { is_channel: false }, NOW).unwrap(),
            "Start video chat"
        );
        assert_eq!(
            video_chat_entry_label(
                &VideoChatEntry::Join {
                    group_call_id: 1,
                    participant_count: 1
                },
                NOW
            )
            .unwrap(),
            "Join video chat, 1 participant"
        );
        // An unfetched call has no count to promise, so it says nothing.
        assert_eq!(
            video_chat_entry_label(
                &VideoChatEntry::Join {
                    group_call_id: 1,
                    participant_count: 0
                },
                NOW
            )
            .unwrap(),
            "Join video chat"
        );
        assert_eq!(
            video_chat_entry_label(&VideoChatEntry::Return { group_call_id: 1 }, NOW).unwrap(),
            "Return to video chat"
        );
    }

    #[test]
    fn a_scheduled_video_chat_says_whether_it_can_be_started_or_only_watched_for() {
        let admin = video_chat_entry_label(
            &VideoChatEntry::Scheduled {
                group_call_id: 1,
                start_date: NOW + 3600,
                can_start: true,
                notification_enabled: false,
            },
            NOW,
        )
        .unwrap();
        assert!(admin.contains("start it now"), "{admin}");

        let member = video_chat_entry_label(
            &VideoChatEntry::Scheduled {
                group_call_id: 1,
                start_date: NOW + 3600,
                can_start: false,
                notification_enabled: true,
            },
            NOW,
        )
        .unwrap();
        assert!(member.contains("you will be notified"), "{member}");
    }

    /// A chat scheduled for a later day once said only that day, never the
    /// hour it starts at.
    #[test]
    fn a_scheduled_video_chat_on_another_day_still_says_its_hour() {
        let scheduled = |start_date| VideoChatEntry::Scheduled {
            group_call_id: 1,
            start_date,
            can_start: false,
            notification_enabled: false,
        };
        let start = NOW + 3 * 86_400;
        assert_eq!(
            video_chat_entry_label(&scheduled(start), NOW).unwrap(),
            format!(
                "Video chat scheduled for {} at {}, get notified",
                format_day(tg_core::history::local_day(start)),
                format_clock(start)
            )
        );
        // Not a "scheduled for  at" with nothing in it.
        assert_eq!(
            video_chat_entry_label(&scheduled(0), NOW).unwrap(),
            "Video chat scheduled, get notified"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                video_chat_entry_label(&scheduled(start), NOW).unwrap(),
                format!(
                    "Görüntülü sohbet {} saat {} için planlandı, başlayınca haber alın",
                    format_day(tg_core::history::local_day(start)),
                    format_clock(start)
                )
            );
        });
    }

    #[test]
    fn a_participant_row_reads_who_then_what_they_are_doing() {
        let mut participant = call_participant(false);
        assert_eq!(
            group_call_participant_label("Alice", &participant),
            "Alice, listening"
        );

        participant.is_speaking = true;
        assert_eq!(
            group_call_participant_label("Alice", &participant),
            "Alice, speaking"
        );

        // Being silenced by an administrator outranks an ordinary mute,
        // because it is the one the user cannot undo.
        participant.is_speaking = false;
        participant.is_muted_for_all_users = true;
        participant.can_unmute_self = false;
        participant.is_hand_raised = true;
        assert_eq!(
            group_call_participant_label("Alice", &participant),
            "Alice, muted by admin, hand raised"
        );
    }

    #[test]
    fn the_current_user_is_named_as_such_in_the_participant_list() {
        let me = call_participant(true);
        assert_eq!(
            group_call_participant_label("Bob", &me),
            "Bob, you, listening"
        );
    }

    #[test]
    fn the_mute_button_names_what_pressing_it_does() {
        assert_eq!(self_mute_label(SelfMuteState::Unmuted), "Mute");
        assert_eq!(self_mute_label(SelfMuteState::Muted), "Unmute");
        // Nothing it could do is a mute, so it says what it does instead.
        assert_eq!(
            self_mute_label(SelfMuteState::MutedByAdmin { hand_raised: false }),
            "Muted by admin, ask to speak"
        );
    }

    #[test]
    fn the_call_status_leads_with_the_connection_then_who_is_speaking() {
        assert_eq!(
            group_call_status(true, "Standup", 3, &[]),
            "Connecting, Standup, 3 participants"
        );
        assert_eq!(
            group_call_status(false, "", 2, &["Alice".to_owned(), "Bob".to_owned()]),
            "2 participants, Alice, Bob are speaking"
        );
        assert_eq!(
            group_call_status(false, "", 1, &["Alice".to_owned()]),
            "1 participant, Alice is speaking"
        );
    }

    #[test]
    fn a_nameless_profile_still_has_something_to_call_it() {
        let mut profile = ChatProfile {
            user_kind: Some(UserKind::Deleted),
            can_block: true,
            ..ChatProfile::bare(0, ChatKind::Private { user_id: 5 }, String::new())
        };
        assert_eq!(profile_display_title(&profile), "Deleted account");
        profile.title = "  Alice  ".to_owned();
        assert_eq!(profile_display_title(&profile), "Alice");
        profile.title = String::new();
        profile.kind = ChatKind::Supergroup { is_channel: false };
        assert_eq!(profile_display_title(&profile), "Unnamed chat");
    }

    /// A preview names the kind and a venue; the message reads the address,
    /// the coordinates and how exact they are, and a stopped live location.
    #[test]
    fn a_place_is_read_in_full_and_previewed_short() {
        use tg_core::types::{Place, PlaceKind};
        let place = |kind| {
            MessageContent::Place(Place {
                latitude: 41.008_24,
                longitude: -28.978_36,
                horizontal_accuracy: 19.6,
                kind,
            })
        };
        let venue = place(PlaceKind::Venue {
            title: "Old Bazaar".into(),
            address: "Market Street 1".into(),
        });
        assert_eq!(content_summary(&venue), "Venue, Old Bazaar");
        assert_eq!(
            content_details(&venue),
            "Venue, Old Bazaar, Market Street 1, latitude 41.00824, longitude -28.97836, \
             accurate to 20 metres"
        );
        assert_eq!(content_summary(&place(PlaceKind::Location)), "Location");
        assert_eq!(
            content_details(&place(PlaceKind::LiveLocation { expires_in: 0 })),
            "Live location, latitude 41.00824, longitude -28.97836, accurate to 20 metres, \
             no longer updating"
        );
        assert_eq!(
            content_details(&place(PlaceKind::LiveLocation { expires_in: 60 })),
            "Live location, latitude 41.00824, longitude -28.97836, accurate to 20 metres"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                content_details(&place(PlaceKind::Location)),
                "Konum, enlem 41.00824, boylam -28.97836, 20 metre hassasiyetle"
            );
        });
    }

    /// A group with topics is created from the New Group window and says
    /// what it became.
    #[test]
    fn a_forum_is_announced_as_a_group_with_topics() {
        assert_eq!(new_chat_title(NewChatKind::Forum), "New Group");
        assert_eq!(
            chat_created_announcement(NewChatKind::Forum, "Team"),
            "Group Team created, with topics"
        );
        assert_eq!(
            chat_created_announcement(NewChatKind::Group, "Team"),
            "Group Team created"
        );
    }

    #[test]
    fn the_block_question_names_the_person_and_what_it_stops() {
        assert_eq!(block_confirmation_heading("Alice", true), "Block Alice?");
        assert_eq!(block_confirmation_heading("Alice", false), "Unblock Alice?");
        assert!(block_confirmation_body("Alice", true, false).contains("message or call you"));
        assert!(block_confirmation_body("Alice", false, false).contains("again"));
        // A bot is not called or told when you are online, so it is not
        // promised either.
        assert!(!block_confirmation_body("Helper", true, true).contains("call"));
        assert_eq!(block_announcement("Alice", true), "Alice blocked");
        assert_eq!(block_announcement("Alice", false), "Alice unblocked");
        // The heading and the announcement serve a bot as well as a person,
        // so the Turkish ones once wrongly called a bot "the user".
        tg_i18n::with_language("tr", || {
            assert_eq!(
                block_confirmation_heading("Yardımcı", false),
                "Yardımcı için engel kaldırılsın mı?"
            );
            assert_eq!(
                block_announcement("Yardımcı", false),
                "Yardımcı için engel kaldırıldı"
            );
        });
    }

    #[test]
    fn a_report_says_what_it_is_about_before_it_asks_anything() {
        assert_eq!(report_window_title(0), "Report chat");
        assert_eq!(report_window_title(1), "Report message");
        assert_eq!(report_window_title(4), "Report 4 messages");
        assert!(report_subject("Alice", 0).contains("Reporting Alice"));
        assert!(report_subject("Alice", 1).contains("one message"));
        assert!(report_subject("Alice", 3).contains("3 messages"));
    }

    #[test]
    fn an_optional_comment_says_so_in_its_own_name() {
        // The difference has to be in the name, because that is all a screen
        // reader reads when focus lands in the box.
        assert_eq!(report_comment_label(true), "Comment (optional)");
        assert_eq!(report_comment_label(false), "Comment");
    }

    #[test]
    fn the_comment_hint_names_the_kind_of_chat_being_reported() {
        assert!(report_comment_info(&ChatKind::Private { user_id: 7 }).contains("person"));
        assert!(report_comment_info(&ChatKind::BasicGroup).contains("group"));
        assert!(report_comment_info(&ChatKind::Supergroup { is_channel: false }).contains("group"));
        assert!(
            report_comment_info(&ChatKind::Supergroup { is_channel: true }).contains("channel")
        );
    }

    #[test]
    fn a_blocked_chat_explains_itself_in_the_peer_s_terms() {
        assert!(
            send_restriction_reason(SendRestriction::Blocked { bot: false })
                .contains("this person")
        );
        assert!(
            send_restriction_reason(SendRestriction::Blocked { bot: true }).contains("this bot")
        );
    }

    /// A closed topic says so, in either language, rather than borrowing
    /// another chat's reason.
    #[test]
    fn a_closed_topic_explains_itself() {
        assert_eq!(
            send_restriction_reason(SendRestriction::TopicClosed),
            "This topic is closed"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                send_restriction_reason(SendRestriction::TopicClosed),
                "Bu konu kapatıldı"
            );
        });
    }
}

// ---------------------------------------------------------------------------
// Moderation
// ---------------------------------------------------------------------------

/// The name of one administrator right, as the check box says it.
///
/// `is_channel` changes two of them: a channel's information is "channel
/// info", and adding users through a link is a different sentence from
/// adding them directly.
pub fn admin_right_label(right: AdminRight, is_channel: bool, invites_are_public: bool) -> String {
    match right {
        AdminRight::ChangeInfo if is_channel => t!("admin-right-change-channel-info"),
        AdminRight::ChangeInfo => t!("admin-right-change-group-info"),
        AdminRight::PostMessages => t!("admin-right-post-messages"),
        AdminRight::EditMessages => t!("admin-right-edit-messages"),
        AdminRight::DeleteMessages => t!("admin-right-delete-messages"),
        AdminRight::ManageDirectMessages => t!("admin-right-manage-direct-messages"),
        // This label switches on the chat's own permissions: where
        // everybody may already invite, an administrator's right is only the
        // one to invite by link.
        AdminRight::InviteUsers if invites_are_public => t!("admin-right-add-users-via-link"),
        AdminRight::InviteUsers => t!("admin-right-add-users"),
        AdminRight::PinMessages => t!("admin-right-pin-messages"),
        AdminRight::ManageTags => t!("admin-right-manage-tags"),
        AdminRight::ManageTopics => t!("admin-right-manage-topics"),
        AdminRight::RestrictMembers => t!("admin-right-ban-users"),
        AdminRight::PromoteMembers => t!("admin-right-add-administrators"),
        AdminRight::ManageVideoChats => t!("admin-right-manage-video-chats"),
        AdminRight::PostStories => t!("admin-right-post-stories"),
        AdminRight::EditStories => t!("admin-right-edit-stories"),
        AdminRight::DeleteStories => t!("admin-right-delete-stories"),
        AdminRight::IsAnonymous => t!("admin-right-remain-anonymous"),
    }
}

/// The sentence under the rights list, saying what this account may and may
/// not change here.
pub fn admin_rights_footer(can_edit: bool) -> String {
    if can_edit {
        t!("admin-rights-footer-editable")
    } else {
        t!("admin-rights-footer-locked")
    }
}

/// How long a restriction or a removal lasts.
pub fn restriction_duration_label(duration: RestrictionDuration) -> String {
    match duration {
        RestrictionDuration::Unchanged => t!("admin-duration-unchanged"),
        RestrictionDuration::Hour => t!("admin-duration-hour"),
        RestrictionDuration::Day => t!("admin-duration-day"),
        RestrictionDuration::Week => t!("admin-duration-week"),
        RestrictionDuration::Month => t!("admin-duration-month"),
        RestrictionDuration::Forever => t!("admin-duration-forever"),
    }
}

/// The name of one member list.
pub fn member_filter_label(filter: MemberFilter, is_channel: bool) -> String {
    match filter {
        MemberFilter::Recent if is_channel => t!("admin-filter-subscribers"),
        MemberFilter::Recent => t!("admin-filter-members"),
        MemberFilter::Administrators => t!("admin-filter-administrators"),
        MemberFilter::Restricted => t!("admin-filter-restricted"),
        MemberFilter::Banned => t!("admin-filter-removed"),
    }
}

/// The heading of the question asked before removing somebody.
pub fn member_removal_heading(name: &str, is_channel: bool) -> String {
    if is_channel {
        t!("admin-remove-from-channel-heading", name = name)
    } else {
        t!("admin-remove-from-group-heading", name = name)
    }
}

/// Its body. Both halves of what a removal actually does are named, because
/// neither is visible afterwards: they leave, and they cannot come back on
/// their own.
pub fn member_removal_body(name: &str, is_channel: bool) -> String {
    if is_channel {
        t!("admin-remove-from-channel-body", name = name)
    } else {
        t!("admin-remove-from-group-body", name = name)
    }
}

/// Said once the server has answered, naming the person: the list under the
/// cursor has already changed by then.
pub fn member_status_announcement(name: &str, status: &ChatMemberStatus) -> String {
    match status {
        ChatMemberStatus::Creator { .. } => t!("admin-status-owner", name = name),
        ChatMemberStatus::Administrator { .. } => t!("admin-status-administrator", name = name),
        ChatMemberStatus::Member => t!("admin-status-member", name = name),
        ChatMemberStatus::Restricted { .. } => t!("admin-status-restricted", name = name),
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => {
            t!("admin-status-removed", name = name)
        }
    }
}

/// The minimum interval between two members' messages.
pub fn slow_mode_label(seconds: i64) -> String {
    match seconds {
        0 => t!("common-off"),
        s if s < 60 => t!("admin-slow-mode-seconds", count = s),
        s if s < 3600 => t!("admin-slow-mode-minutes", count = s / 60),
        s => t!("admin-slow-mode-hours", count = s / 3600),
    }
}

/// What ownership transfer is not ready for, in the user's terms. Each of
/// TDLib's three refusals is something they can act on, so each says what to
/// do rather than only that it failed.
pub fn ownership_transfer_blocked(readiness: OwnershipTransferReadiness) -> String {
    match readiness {
        OwnershipTransferReadiness::Ready => String::new(),
        OwnershipTransferReadiness::PasswordNeeded => t!("admin-transfer-needs-password"),
        OwnershipTransferReadiness::PasswordTooFresh { retry_after } => t!(
            "admin-transfer-password-too-fresh",
            wait = approximate_wait(retry_after)
        ),
        OwnershipTransferReadiness::SessionTooFresh { retry_after } => t!(
            "admin-transfer-session-too-fresh",
            wait = approximate_wait(retry_after)
        ),
    }
}

/// The question asked before a chat changes hands. It names everything that
/// is lost, because none of it can be taken back afterwards.
pub fn ownership_transfer_body(name: &str, chat_title: &str, is_channel: bool) -> String {
    if is_channel {
        t!(
            "admin-transfer-channel-body",
            name = name,
            chat_title = chat_title
        )
    } else {
        t!(
            "admin-transfer-group-body",
            name = name,
            chat_title = chat_title
        )
    }
}

/// How long until a refused transfer can be tried again, rounded up to the
/// unit it is said in.
fn approximate_wait(seconds: i64) -> String {
    match seconds {
        s if s <= 0 => t!("admin-wait-moment"),
        s if s < 60 => t!("admin-wait-seconds", count = s),
        s if s < 3600 => t!("admin-wait-minutes", count = (s + 59) / 60),
        s if s < 86_400 => t!("admin-wait-hours", count = (s + 3599) / 3600),
        s => t!("admin-wait-days", count = (s + 86_399) / 86_400),
    }
}

// ---------------------------------------------------------------------------
// The event log
// ---------------------------------------------------------------------------

/// The second person an event names, when it names one. The surface resolves
/// it to a name and hands it back to [`chat_event_sentence`]; an event with
/// no second person passes an empty string.
pub fn chat_event_subject(action: &ChatEventAction) -> Option<MessageSender> {
    match action {
        ChatEventAction::MemberInvited { user_id, .. }
        | ChatEventAction::MemberPromoted { user_id, .. }
        | ChatEventAction::MemberTagChanged { user_id, .. }
        | ChatEventAction::MemberSubscriptionExtended { user_id }
        | ChatEventAction::MemberJoinedByRequest {
            approver_user_id: user_id,
        } => Some(MessageSender::User(*user_id)),
        ChatEventAction::MemberRestricted { member_id, .. }
        | ChatEventAction::VideoChatParticipantIsMutedToggled {
            participant_id: member_id,
            ..
        }
        | ChatEventAction::VideoChatParticipantVolumeLevelChanged {
            participant_id: member_id,
            ..
        } => *member_id,
        _ => None,
    }
}

/// One line of the event log.
///
/// The row is a single accessible node, so everything that explains the entry
/// has to be inside this one string: who did it, what they did, to whom, and
/// — where the event carries a message — what that message was. The order is
/// fixed and tested, as message narration's is: actor, action, subject,
/// detail.
///
/// Every sentence that names the second person is also given
/// `subject_known` ("yes" or "no"): a language that inflects names can say
/// "someone" with a sentence of its own rather than put a case ending on a
/// stand-in word.
pub fn chat_event_sentence(event: &ChatEvent, actor: &str, subject: &str) -> String {
    let actor = if actor.trim().is_empty() {
        t!("admin-event-unknown-actor")
    } else {
        actor.to_owned()
    };
    let (subject, subject_known) = if subject.trim().is_empty() {
        (t!("admin-event-unknown-subject"), "no")
    } else {
        (subject.to_owned(), "yes")
    };
    let actor = actor.as_str();
    let subject = subject.as_str();
    let preview = |message: &Message| {
        let summary = content_summary(&message.content);
        (!summary.trim().is_empty()).then_some(summary)
    };

    match &event.action {
        ChatEventAction::MessageEdited { new, .. } => match preview(new) {
            Some(preview) => t!(
                "admin-event-message-edited-preview",
                actor = actor,
                preview = preview
            ),
            None => t!("admin-event-message-edited", actor = actor),
        },
        ChatEventAction::MessageDeleted { message, .. } => match preview(message) {
            Some(preview) => t!(
                "admin-event-message-deleted-preview",
                actor = actor,
                preview = preview
            ),
            None => t!("admin-event-message-deleted", actor = actor),
        },
        ChatEventAction::MessagePinned { message } => match preview(message) {
            Some(preview) => t!(
                "admin-event-message-pinned-preview",
                actor = actor,
                preview = preview
            ),
            None => t!("admin-event-message-pinned", actor = actor),
        },
        ChatEventAction::MessageUnpinned { message } => match preview(message) {
            Some(preview) => t!(
                "admin-event-message-unpinned-preview",
                actor = actor,
                preview = preview
            ),
            None => t!("admin-event-message-unpinned", actor = actor),
        },
        ChatEventAction::PollStopped { message } => match preview(message) {
            Some(preview) => t!(
                "admin-event-poll-stopped-preview",
                actor = actor,
                preview = preview
            ),
            None => t!("admin-event-poll-stopped", actor = actor),
        },
        ChatEventAction::MemberJoined => t!("admin-event-member-joined", actor = actor),
        ChatEventAction::MemberJoinedByInviteLink { link_name } => t!(
            "admin-event-member-joined-by-link",
            actor = actor,
            link = link_name.as_str()
        ),
        ChatEventAction::MemberJoinedByRequest { .. } => t!(
            "admin-event-member-joined-by-request",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::MemberInvited { .. } => t!(
            "admin-event-member-invited",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::MemberLeft => t!("admin-event-member-left", actor = actor),
        ChatEventAction::MemberPromoted {
            old_status,
            new_status,
            ..
        } => member_rights_sentence(actor, subject, subject_known, *old_status, *new_status),
        ChatEventAction::MemberRestricted {
            old_status,
            new_status,
            ..
        } => member_rights_sentence(actor, subject, subject_known, *old_status, *new_status),
        ChatEventAction::MemberTagChanged { new_tag, .. } if new_tag.trim().is_empty() => t!(
            "admin-event-member-tag-removed",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::MemberTagChanged { new_tag, .. } => t!(
            "admin-event-member-tag-changed",
            actor = actor,
            subject = subject,
            subject_known = subject_known,
            tag = new_tag.as_str()
        ),
        // TDLib's own description: a member extended *their* subscription,
        // so whoever did it is normally the member it names, and the
        // sentence says so once rather than name them twice.
        ChatEventAction::MemberSubscriptionExtended { user_id }
            if event.member_id == Some(MessageSender::User(*user_id)) =>
        {
            t!(
                "admin-event-member-subscription-extended-own",
                actor = actor
            )
        }
        ChatEventAction::MemberSubscriptionExtended { .. } => t!(
            "admin-event-member-subscription-extended",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::TitleChanged { new_title, .. } => t!(
            "admin-event-title-changed",
            actor = actor,
            title = new_title.as_str()
        ),
        ChatEventAction::DescriptionChanged {
            old_description,
            new_description,
        } => match (old_description.trim(), new_description.trim()) {
            ("", "") => t!("admin-event-description-changed", actor = actor),
            ("", new) => t!("admin-event-description-set", actor = actor, value = new),
            (_, "") => t!("admin-event-description-removed", actor = actor),
            (_, new) => t!(
                "admin-event-description-changed-to",
                actor = actor,
                value = new
            ),
        },
        ChatEventAction::UsernameChanged {
            old_username,
            new_username,
        } => match (old_username.trim(), new_username.trim()) {
            ("", "") => t!("admin-event-link-changed", actor = actor),
            ("", new) => t!("admin-event-link-set", actor = actor, value = new),
            (_, "") => t!("admin-event-link-removed", actor = actor),
            (_, new) => t!("admin-event-link-changed-to", actor = actor, value = new),
        },
        ChatEventAction::ActiveUsernamesChanged { new_usernames, .. } => {
            if new_usernames.is_empty() {
                t!("admin-event-public-links-removed", actor = actor)
            } else {
                t!(
                    "admin-event-public-links-changed",
                    actor = actor,
                    links = new_usernames.join(", ")
                )
            }
        }
        ChatEventAction::PhotoChanged { removed: true } => {
            t!("admin-event-photo-removed", actor = actor)
        }
        ChatEventAction::PhotoChanged { .. } => t!("admin-event-photo-changed", actor = actor),
        ChatEventAction::PermissionsChanged { .. } => {
            t!("admin-event-permissions-changed", actor = actor)
        }
        ChatEventAction::MessageAutoDeleteTimeChanged { new_seconds, .. } => {
            if *new_seconds == 0 {
                t!("admin-event-auto-delete-off", actor = actor)
            } else {
                t!(
                    "admin-event-auto-delete-set",
                    actor = actor,
                    duration = self_destruct_timer_label(*new_seconds)
                )
            }
        }
        ChatEventAction::SlowModeDelayChanged { new_seconds, .. } => {
            if *new_seconds == 0 {
                t!("admin-event-slow-mode-off", actor = actor)
            } else {
                t!(
                    "admin-event-slow-mode-set",
                    actor = actor,
                    duration = slow_mode_label(*new_seconds)
                )
            }
        }
        ChatEventAction::LinkedChatChanged { new_chat_id, .. } => {
            if *new_chat_id == 0 {
                t!("admin-event-linked-chat-removed", actor = actor)
            } else {
                t!("admin-event-linked-chat-changed", actor = actor)
            }
        }
        ChatEventAction::StickerSetChanged { removed: true } => {
            t!("admin-event-sticker-set-removed", actor = actor)
        }
        ChatEventAction::StickerSetChanged { .. } => {
            t!("admin-event-sticker-set-changed", actor = actor)
        }
        ChatEventAction::CustomEmojiStickerSetChanged { removed: true } => {
            t!("admin-event-emoji-set-removed", actor = actor)
        }
        ChatEventAction::CustomEmojiStickerSetChanged { .. } => {
            t!("admin-event-emoji-set-changed", actor = actor)
        }
        ChatEventAction::AvailableReactionsChanged => {
            t!("admin-event-reactions-changed", actor = actor)
        }
        ChatEventAction::BackgroundChanged => t!("admin-event-background-changed", actor = actor),
        ChatEventAction::EmojiStatusChanged => {
            t!("admin-event-emoji-status-changed", actor = actor)
        }
        ChatEventAction::LocationChanged => t!("admin-event-location-changed", actor = actor),
        ChatEventAction::AccentColorChanged => {
            t!("admin-event-accent-colour-changed", actor = actor)
        }
        ChatEventAction::ProfileAccentColorChanged => {
            t!("admin-event-profile-colour-changed", actor = actor)
        }
        ChatEventAction::HasProtectedContentToggled(true) => {
            t!("admin-event-protected-content-on", actor = actor)
        }
        ChatEventAction::HasProtectedContentToggled(false) => {
            t!("admin-event-protected-content-off", actor = actor)
        }
        ChatEventAction::InvitesToggled(true) => t!("admin-event-invites-on", actor = actor),
        ChatEventAction::InvitesToggled(false) => t!("admin-event-invites-off", actor = actor),
        ChatEventAction::IsAllHistoryAvailableToggled(true) => {
            t!("admin-event-history-visible", actor = actor)
        }
        ChatEventAction::IsAllHistoryAvailableToggled(false) => {
            t!("admin-event-history-hidden", actor = actor)
        }
        ChatEventAction::HasAggressiveAntiSpamEnabledToggled(true) => {
            t!("admin-event-anti-spam-on", actor = actor)
        }
        ChatEventAction::HasAggressiveAntiSpamEnabledToggled(false) => {
            t!("admin-event-anti-spam-off", actor = actor)
        }
        ChatEventAction::SignMessagesToggled(true) => {
            t!("admin-event-signatures-on", actor = actor)
        }
        ChatEventAction::SignMessagesToggled(false) => {
            t!("admin-event-signatures-off", actor = actor)
        }
        ChatEventAction::ShowMessageSenderToggled(true) => {
            t!("admin-event-show-sender-on", actor = actor)
        }
        ChatEventAction::ShowMessageSenderToggled(false) => {
            t!("admin-event-show-sender-off", actor = actor)
        }
        ChatEventAction::AutomaticTranslationToggled(true) => {
            t!("admin-event-translation-on", actor = actor)
        }
        ChatEventAction::AutomaticTranslationToggled(false) => {
            t!("admin-event-translation-off", actor = actor)
        }
        ChatEventAction::InviteLinkEdited { link_name } => t!(
            "admin-event-invite-link-edited",
            actor = actor,
            link = link_name.as_str()
        ),
        ChatEventAction::InviteLinkRevoked { link_name } => t!(
            "admin-event-invite-link-revoked",
            actor = actor,
            link = link_name.as_str()
        ),
        ChatEventAction::InviteLinkDeleted { link_name } => t!(
            "admin-event-invite-link-deleted",
            actor = actor,
            link = link_name.as_str()
        ),
        ChatEventAction::VideoChatCreated => t!("admin-event-video-chat-started", actor = actor),
        ChatEventAction::VideoChatEnded => t!("admin-event-video-chat-ended", actor = actor),
        ChatEventAction::VideoChatMuteNewParticipantsToggled(true) => {
            t!("admin-event-video-chat-mute-new-on", actor = actor)
        }
        ChatEventAction::VideoChatMuteNewParticipantsToggled(false) => {
            t!("admin-event-video-chat-mute-new-off", actor = actor)
        }
        ChatEventAction::VideoChatParticipantIsMutedToggled { is_muted: true, .. } => t!(
            "admin-event-participant-muted",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::VideoChatParticipantIsMutedToggled { .. } => t!(
            "admin-event-participant-unmuted",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        ChatEventAction::VideoChatParticipantVolumeLevelChanged { volume_level, .. } => t!(
            "admin-event-participant-volume",
            actor = actor,
            subject = subject,
            subject_known = subject_known,
            // TDLib counts in hundredths of a per cent: 10000 is 100 %.
            percent = volume_level / 100
        ),
        ChatEventAction::IsForumToggled(true) => t!("admin-event-topics-on", actor = actor),
        ChatEventAction::IsForumToggled(false) => t!("admin-event-topics-off", actor = actor),
        ChatEventAction::ForumTopicCreated { name } => t!(
            "admin-event-topic-created",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicEdited { new_name, .. } => t!(
            "admin-event-topic-edited",
            actor = actor,
            name = new_name.as_str()
        ),
        ChatEventAction::ForumTopicToggleIsClosed {
            name,
            is_closed: true,
        } => t!(
            "admin-event-topic-closed",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicToggleIsClosed { name, .. } => t!(
            "admin-event-topic-reopened",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicToggleIsHidden {
            name,
            is_hidden: true,
        } => t!(
            "admin-event-topic-hidden",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicToggleIsHidden { name, .. } => t!(
            "admin-event-topic-shown",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicDeleted { name } => t!(
            "admin-event-topic-deleted",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicPinned { name, pinned: true } => t!(
            "admin-event-topic-pinned",
            actor = actor,
            name = name.as_str()
        ),
        ChatEventAction::ForumTopicPinned { name, .. } => t!(
            "admin-event-topic-unpinned",
            actor = actor,
            name = name.as_str()
        ),
        // A newer TDLib's action. The log says something happened and who did
        // it rather than skipping the line, which would leave a gap the user
        // cannot even tell is there.
        ChatEventAction::Unsupported(_) => t!("admin-event-unsupported", actor = actor),
    }
}

/// Promotions and restrictions both come as an old and a new status, and what
/// makes them readable is the *direction*: named as a promotion, a demotion,
/// a restriction or its removal rather than as two lists of rights.
/// Whether a member status puts the person in the chat.
fn in_chat(status: ChatMemberStatus) -> bool {
    match status {
        ChatMemberStatus::Creator { is_member, .. }
        | ChatMemberStatus::Restricted { is_member, .. } => is_member,
        ChatMemberStatus::Administrator { .. } | ChatMemberStatus::Member => true,
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => false,
    }
}

fn member_rights_sentence(
    actor: &str,
    subject: &str,
    subject_known: &str,
    old_status: ChatMemberStatus,
    new_status: ChatMemberStatus,
) -> String {
    match (old_status, new_status) {
        (_, ChatMemberStatus::Banned { .. }) => t!(
            "admin-event-member-removed",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        // "Added back" only when the new status puts them in the chat. An
        // unban is `chatMemberStatusLeft`, or a restriction that waits for
        // a join: the person may join again but has not been put back.
        (ChatMemberStatus::Banned { .. }, new) if !in_chat(new) => t!(
            "admin-event-member-unbanned",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (ChatMemberStatus::Banned { .. }, _) => t!(
            "admin-event-member-added-back",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (_, ChatMemberStatus::Restricted { .. }) => t!(
            "admin-event-member-restricted",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (ChatMemberStatus::Restricted { .. }, _) => t!(
            "admin-event-member-unrestricted",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (old, ChatMemberStatus::Administrator { .. }) if !old.is_administrator() => t!(
            "admin-event-member-promoted",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (ChatMemberStatus::Administrator { .. }, ChatMemberStatus::Administrator { .. }) => t!(
            "admin-event-admin-rights-changed",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        (ChatMemberStatus::Administrator { .. }, _) => t!(
            "admin-event-admin-dismissed",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
        _ => t!(
            "admin-event-member-rights-changed",
            actor = actor,
            subject = subject,
            subject_known = subject_known
        ),
    }
}

#[cfg(test)]
mod moderation_summary_tests {
    use super::*;
    use tg_core::types::{ChatAdministratorRights, ChatPermissions};

    pub(super) fn event(action: ChatEventAction) -> ChatEvent {
        ChatEvent {
            id: 1,
            date: 0,
            member_id: Some(MessageSender::User(7)),
            action,
        }
    }

    fn sentence(action: ChatEventAction) -> String {
        chat_event_sentence(&event(action), "Ada", "Bob")
    }

    /// TDLib's volume is in hundredths of a per cent (1–20000), so 10000 is
    /// the participant's own level and 5000 half of it.
    #[test]
    fn a_volume_change_is_said_in_per_cent() {
        let volume = |volume_level| ChatEventAction::VideoChatParticipantVolumeLevelChanged {
            participant_id: Some(MessageSender::User(8)),
            volume_level,
        };
        assert_eq!(
            sentence(volume(10_000)),
            "Ada set Bob's video chat volume to 100 per cent"
        );
        assert_eq!(
            sentence(volume(5_000)),
            "Ada set Bob's video chat volume to 50 per cent"
        );
    }

    #[test]
    fn a_rights_change_is_named_by_its_direction_not_by_its_fields() {
        let admin = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_change_info: true,
            ..ChatAdministratorRights::default()
        });
        let other = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        });
        let restricted = ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: ChatPermissions::NONE,
        };
        let banned = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };

        let promoted = |old, new| {
            sentence(ChatEventAction::MemberPromoted {
                user_id: 9,
                old_status: old,
                new_status: new,
            })
        };
        assert_eq!(
            promoted(ChatMemberStatus::Member, admin),
            "Ada promoted Bob to administrator"
        );
        assert_eq!(
            promoted(admin, other),
            "Ada changed Bob's administrator rights"
        );
        assert_eq!(
            promoted(admin, ChatMemberStatus::Member),
            "Ada dismissed Bob as administrator"
        );
        assert_eq!(
            promoted(ChatMemberStatus::Member, restricted),
            "Ada restricted Bob"
        );
        assert_eq!(
            promoted(restricted, ChatMemberStatus::Member),
            "Ada lifted the restrictions on Bob"
        );
        assert_eq!(
            promoted(ChatMemberStatus::Member, banned),
            "Ada removed Bob"
        );
        assert_eq!(
            promoted(banned, ChatMemberStatus::Member),
            "Ada added Bob back"
        );
    }

    /// An unban leaves the person outside the chat, free to join again
    /// (TDLib's `chatMemberStatusLeft`); only a return to the chat is
    /// "added back".
    #[test]
    fn an_unban_is_not_called_adding_someone_back() {
        let banned = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };
        let restricted = |is_member| ChatMemberStatus::Restricted {
            is_member,
            restricted_until_date: 0,
            permissions: ChatPermissions::NONE,
        };
        let restricted_event = |new| {
            sentence(ChatEventAction::MemberRestricted {
                member_id: Some(MessageSender::User(9)),
                old_status: banned,
                new_status: new,
            })
        };
        assert_eq!(
            restricted_event(ChatMemberStatus::Left),
            "Ada lifted Bob's ban"
        );
        assert_eq!(restricted_event(restricted(false)), "Ada lifted Bob's ban");
        assert_eq!(restricted_event(restricted(true)), "Ada added Bob back");
        assert_eq!(
            restricted_event(ChatMemberStatus::Member),
            "Ada added Bob back"
        );
    }

    #[test]
    fn a_toggle_says_which_way_it_went() {
        assert_eq!(
            sentence(ChatEventAction::HasAggressiveAntiSpamEnabledToggled(true)),
            "Ada turned aggressive anti-spam on"
        );
        assert_eq!(
            sentence(ChatEventAction::HasAggressiveAntiSpamEnabledToggled(false)),
            "Ada turned aggressive anti-spam off"
        );
        assert_eq!(
            sentence(ChatEventAction::IsAllHistoryAvailableToggled(false)),
            "Ada hid the history from new members"
        );
    }

    #[test]
    fn setting_a_value_to_nothing_reads_as_removing_it() {
        assert_eq!(
            sentence(ChatEventAction::DescriptionChanged {
                old_description: "old".to_owned(),
                new_description: String::new(),
            }),
            "Ada removed the description"
        );
        assert_eq!(
            sentence(ChatEventAction::DescriptionChanged {
                old_description: String::new(),
                new_description: "new".to_owned(),
            }),
            "Ada set the description to new"
        );
        assert_eq!(
            sentence(ChatEventAction::SlowModeDelayChanged {
                old_seconds: 30,
                new_seconds: 0,
            }),
            "Ada turned slow mode off"
        );
    }

    #[test]
    fn an_action_this_client_does_not_model_still_produces_a_line() {
        assert_eq!(
            sentence(ChatEventAction::Unsupported(
                "chatEventSomethingNew".to_owned()
            )),
            "Ada changed something in this chat"
        );
    }

    #[test]
    fn an_unknown_actor_is_named_rather_than_left_blank() {
        let line = chat_event_sentence(&event(ChatEventAction::MemberJoined), "", "");
        assert_eq!(line, "Someone joined");
    }

    /// The row once had no actor, so an unnamed member started it with a
    /// lowercase "someone's", and it alone left out who acted.
    #[test]
    fn a_subscription_renewal_says_who_renewed_it() {
        // `event` is performed by user 7.
        let own = event(ChatEventAction::MemberSubscriptionExtended { user_id: 7 });
        assert_eq!(
            chat_event_sentence(&own, "Ada", "Ada"),
            "Ada extended their subscription"
        );
        assert_eq!(
            chat_event_sentence(&own, "", ""),
            "Someone extended their subscription"
        );
        let other = event(ChatEventAction::MemberSubscriptionExtended { user_id: 9 });
        assert_eq!(
            chat_event_sentence(&other, "Ada", "Bob"),
            "Ada extended Bob's subscription"
        );
    }

    #[test]
    fn the_second_person_is_resolved_from_the_action_that_names_one() {
        assert_eq!(
            chat_event_subject(&ChatEventAction::MemberInvited {
                user_id: 42,
                status: ChatMemberStatus::Member,
            }),
            Some(MessageSender::User(42))
        );
        assert_eq!(chat_event_subject(&ChatEventAction::MemberJoined), None);
    }

    #[test]
    fn slow_mode_reads_in_whole_units() {
        assert_eq!(slow_mode_label(0), "Off");
        assert_eq!(slow_mode_label(30), "30 seconds");
        assert_eq!(slow_mode_label(60), "1 minute");
        assert_eq!(slow_mode_label(300), "5 minutes");
        assert_eq!(slow_mode_label(3600), "1 hour");
    }

    #[test]
    fn every_ownership_refusal_says_what_to_do_about_it() {
        assert!(
            ownership_transfer_blocked(OwnershipTransferReadiness::PasswordNeeded)
                .contains("two-step verification")
        );
        assert!(
            ownership_transfer_blocked(OwnershipTransferReadiness::SessionTooFresh {
                retry_after: 3_600
            })
            .contains("1 hour.")
        );
        assert!(ownership_transfer_blocked(OwnershipTransferReadiness::Ready).is_empty());
    }

    #[test]
    fn the_invite_right_changes_wording_with_the_chats_own_permissions() {
        assert_eq!(
            admin_right_label(AdminRight::InviteUsers, false, false),
            "Add users"
        );
        assert_eq!(
            admin_right_label(AdminRight::InviteUsers, false, true),
            "Add users via link"
        );
        assert_eq!(
            admin_right_label(AdminRight::ChangeInfo, true, false),
            "Change channel info"
        );
    }
}

/// The three moderator check boxes in the delete dialog, named after who they
/// act on. One sender is named; several are counted, because a dialog cannot
/// read out a list and still be a dialog.
pub fn delete_extra_labels(sender: &str, sender_count: usize) -> (String, String, String) {
    let (sweep, ban) = match sender_count {
        0 | 1 => (
            t!("admin-delete-extra-sweep-one", name = sender),
            t!("admin-delete-extra-ban-one", name = sender),
        ),
        n => (
            t!("admin-delete-extra-sweep-many", count = n),
            t!("admin-delete-extra-ban-many", count = n),
        ),
    };
    (sweep, ban, t!("admin-delete-extra-report"))
}

/// Said after a delete that carried moderator actions, naming each one that
/// was asked for. They are separate requests, so the sentence is built from
/// what actually succeeded rather than from what was ticked.
pub fn delete_extras_announcement(swept: bool, banned: bool, reported: bool) -> String {
    match (swept, banned, reported) {
        (false, false, false) => String::new(),
        (true, false, false) => t!("admin-delete-extras-swept"),
        (false, true, false) => t!("admin-delete-extras-banned"),
        (false, false, true) => t!("admin-delete-extras-reported"),
        (true, true, false) => t!("admin-delete-extras-swept-banned"),
        (true, false, true) => t!("admin-delete-extras-swept-reported"),
        (false, true, true) => t!("admin-delete-extras-banned-reported"),
        (true, true, true) => t!("admin-delete-extras-all"),
    }
}

// ---------------------------------------------------------------------------
// Forum topics
// ---------------------------------------------------------------------------

/// The whole narration of one topic row.
///
/// The row is a single accessible node, so everything that distinguishes it
/// has to be inside this string, and the order is fixed and tested the way
/// message narration's is: name → state → unread → preview. State comes
/// before the count because "closed" changes what the topic *is*, and a
/// closed topic with three unread messages is still closed.
pub fn topic_row_label(topic: &ForumTopic) -> String {
    let label = topic_name(topic);

    let mut parts: Vec<String> = Vec::new();
    if topic.info.is_closed {
        parts.push(t!("admin-topic-closed"));
    }
    if topic.is_pinned {
        parts.push(t!("admin-topic-pinned"));
    }
    if topic.is_muted {
        parts.push(t!("admin-topic-muted"));
    }
    if topic.unread_mention_count > 0 {
        parts.push(t!(
            "admin-topic-mentions",
            count = topic.unread_mention_count
        ));
    }
    if topic.unread_reaction_count > 0 {
        parts.push(t!(
            "admin-topic-unread-reactions",
            count = topic.unread_reaction_count
        ));
    }
    if topic.unread_poll_vote_count > 0 {
        parts.push(t!(
            "admin-topic-unread-poll-votes",
            count = topic.unread_poll_vote_count
        ));
    }
    if topic.unread_count > 0 {
        parts.push(t!("admin-topic-unread", count = topic.unread_count));
    }
    if let Some(message) = &topic.last_message {
        let preview = content_summary(&message.content);
        if !preview.trim().is_empty() {
            parts.push(preview);
        }
    }
    if parts.is_empty() {
        return label;
    }
    format!("{label}, {}", parts.join(", "))
}

/// A topic's name, as its row and every sentence about it say it.
///
/// TDLib leaves the General topic's name to the client in some versions;
/// naming it here means neither the first row nor a sentence about it names
/// nothing. The rest of the row (its state, counts and last message) belongs
/// to the row alone: an announcement or an error about the topic names it.
pub fn topic_name(topic: &ForumTopic) -> String {
    let name = topic.info.name.trim();
    if !name.is_empty() {
        name.to_owned()
    } else if topic.info.is_general {
        t!("admin-topic-general")
    } else {
        t!("admin-topic-untitled")
    }
}

/// What the topic list says about itself once a page has loaded.
pub fn topic_list_summary(shown: usize, total: i64, searching: bool, truncated: bool) -> String {
    if shown == 0 {
        return if searching {
            t!("admin-topic-list-no-match")
        } else {
            t!("admin-topic-list-empty")
        };
    }
    let text = if !searching && total > shown as i64 {
        t!("admin-topic-list-some", shown = shown, total = total)
    } else {
        t!("admin-topic-list-all", count = shown)
    };
    if truncated {
        t!("admin-topic-list-truncated", summary = text)
    } else {
        text
    }
}

/// Said once the server has answered, naming the topic: the list under the
/// cursor has already been rebuilt by then.
pub fn topic_action_announcement(name: &str, action: TopicAction) -> String {
    match action {
        TopicAction::Open => t!("admin-topic-opened", name = name),
        TopicAction::Edit => t!("admin-topic-saved", name = name),
        TopicAction::Pin => t!("admin-topic-now-pinned", name = name),
        TopicAction::Unpin => t!("admin-topic-now-unpinned", name = name),
        TopicAction::Close => t!("admin-topic-now-closed", name = name),
        TopicAction::Reopen => t!("admin-topic-reopened", name = name),
        TopicAction::Hide => t!("admin-topic-now-hidden", name = name),
        TopicAction::Unhide => t!("admin-topic-now-shown", name = name),
        TopicAction::Mute => t!("admin-topic-now-muted", name = name),
        TopicAction::Unmute => t!("admin-topic-now-unmuted", name = name),
        TopicAction::MarkRead => t!("admin-topic-marked-read", name = name),
        TopicAction::Delete => t!("admin-topic-deleted", name = name),
    }
}

/// The question asked before a topic is deleted. Deleting a topic deletes
/// every message in it, which is the part nobody can see from the row.
pub fn topic_delete_body(name: &str) -> String {
    t!("admin-topic-delete-body", name = name)
}

/// What is wrong with a topic name, in the user's terms. Shown in the
/// dialog's `Status` before the request, because TDLib's own rejection would
/// arrive after the dialog had closed.
pub fn topic_name_problem_text(problem: TopicNameProblem) -> String {
    match problem {
        TopicNameProblem::Empty => t!("admin-topic-name-empty"),
        TopicNameProblem::TooLong => t!("admin-topic-name-too-long", max = MAX_TOPIC_NAME),
    }
}

/// The name of one topic colour. Telegram gives them no names, so they are
/// named by what they look like — a colour with no name is a radio button
/// that cannot be chosen without sight.
pub fn topic_color_label(color: i64) -> String {
    match color {
        0x6F_B9F0 => t!("admin-topic-colour-blue"),
        0xFF_D67E => t!("admin-topic-colour-yellow"),
        0xCB_86DB => t!("admin-topic-colour-purple"),
        0x8E_EE98 => t!("admin-topic-colour-green"),
        0xFF_93B2 => t!("admin-topic-colour-pink"),
        0xFB_6F5F => t!("admin-topic-colour-red"),
        _ => t!("admin-topic-colour-other"),
    }
}

#[cfg(test)]
mod topic_summary_tests {
    use super::*;
    use tg_core::types::{ForumTopicIcon, ForumTopicInfo};

    pub(super) fn topic(name: &str) -> ForumTopic {
        ForumTopic {
            info: ForumTopicInfo {
                chat_id: 1,
                id: 2,
                name: name.to_owned(),
                icon: ForumTopicIcon::default(),
                creation_date: 0,
                creator_id: None,
                is_general: false,
                is_outgoing: false,
                is_closed: false,
                is_hidden: false,
            },
            last_message: None,
            order: 0,
            is_pinned: false,
            unread_count: 0,
            unread_mention_count: 0,
            unread_reaction_count: 0,
            unread_poll_vote_count: 0,
            last_read_inbox_message_id: 0,
            is_muted: false,
            draft: None,
        }
    }

    #[test]
    fn a_quiet_topic_is_named_and_nothing_else() {
        assert_eq!(topic_row_label(&topic("Announcements")), "Announcements");
    }

    #[test]
    fn state_comes_before_the_count_because_it_changes_what_the_topic_is() {
        let mut row = topic("Off topic");
        row.info.is_closed = true;
        row.is_muted = true;
        row.unread_count = 3;
        assert_eq!(topic_row_label(&row), "Off topic, closed, muted, 3 unread");
    }

    #[test]
    fn a_nameless_topic_still_reads_as_something() {
        let mut general = topic("");
        general.info.is_general = true;
        assert_eq!(topic_row_label(&general), "General");
        assert_eq!(topic_row_label(&topic("   ")), "Untitled topic");
    }

    /// A sentence about a topic names it, never its whole row: the state,
    /// counts and last message are the row's, and read as nonsense inside
    /// "… was not changed".
    #[test]
    fn a_topic_is_named_without_the_rest_of_its_row() {
        let mut row = topic(" Off topic ");
        row.is_pinned = true;
        row.unread_count = 3;
        assert_eq!(topic_name(&row), "Off topic");
        assert_eq!(
            t!(
                "topics-change-failed",
                name = topic_name(&row),
                error = "boom"
            ),
            "Off topic was not changed: boom"
        );
        let mut general = topic("");
        general.info.is_general = true;
        general.is_muted = true;
        assert_eq!(topic_name(&general), "General");
        tg_i18n::with_language("tr", || {
            assert_eq!(
                t!(
                    "topics-change-failed",
                    name = topic_name(&row),
                    error = "boom"
                ),
                "Off topic konusu değiştirilemedi: boom"
            );
        });
    }

    #[test]
    fn mentions_are_counted_separately_from_ordinary_unread_messages() {
        let mut row = topic("Support");
        row.unread_mention_count = 1;
        row.unread_count = 5;
        assert_eq!(topic_row_label(&row), "Support, 1 mention, 5 unread");
    }

    #[test]
    fn every_colour_has_a_name_because_a_radio_button_needs_one() {
        for color in tg_core::topics::TOPIC_COLORS {
            assert_ne!(topic_color_label(color), "Colour");
        }
    }

    #[test]
    fn the_delete_question_names_what_else_goes_with_the_topic() {
        assert!(topic_delete_body("Off topic").contains("every message in it"));
    }
}

/// The administration wording in Turkish, where the sentences are built
/// differently from English: names never take a case ending, counts take no
/// plural, and "someone" gets a sentence of its own.
#[cfg(test)]
mod admin_turkish_tests {
    use super::*;
    use tg_core::types::ChatAdministratorRights;

    use super::moderation_summary_tests::event;

    #[test]
    fn a_named_member_stands_alone_and_an_unknown_one_gets_its_own_sentence() {
        tg_i18n::with_language("tr", || {
            let promoted = event(ChatEventAction::MemberPromoted {
                user_id: 9,
                old_status: ChatMemberStatus::Member,
                new_status: ChatMemberStatus::administrator(ChatAdministratorRights {
                    can_change_info: true,
                    ..ChatAdministratorRights::default()
                }),
            });
            assert_eq!(
                chat_event_sentence(&promoted, "Ada", "Bob"),
                "Ada, Bob adlı kişiyi yönetici yaptı"
            );
            assert_eq!(
                chat_event_sentence(&promoted, "", ""),
                "Biri birini yönetici yaptı"
            );
            let approved = event(ChatEventAction::MemberJoinedByRequest {
                approver_user_id: 9,
            });
            assert_eq!(
                chat_event_sentence(&approved, "Ada", ""),
                "Ada, katılma isteğini biri onaylayınca katıldı"
            );
            let own = event(ChatEventAction::MemberSubscriptionExtended { user_id: 7 });
            assert_eq!(
                chat_event_sentence(&own, "Ada", "Ada"),
                "Ada aboneliğini uzattı"
            );
            let other = event(ChatEventAction::MemberSubscriptionExtended { user_id: 9 });
            assert_eq!(
                chat_event_sentence(&other, "Ada", ""),
                "Ada bir üyenin aboneliğini uzattı"
            );
        });
    }

    #[test]
    fn values_and_toggles_read_as_whole_sentences() {
        tg_i18n::with_language("tr", || {
            let slow = event(ChatEventAction::SlowModeDelayChanged {
                old_seconds: 0,
                new_seconds: 300,
            });
            assert_eq!(
                chat_event_sentence(&slow, "Ada", ""),
                "Ada yavaş modu 5 dakika olarak ayarladı"
            );
            let unmuted = event(ChatEventAction::VideoChatParticipantIsMutedToggled {
                participant_id: Some(MessageSender::User(9)),
                is_muted: false,
            });
            assert_eq!(
                chat_event_sentence(&unmuted, "Ada", "Bob"),
                "Ada, görüntülü sohbette Bob adlı katılımcının sesini açtı"
            );
            assert_eq!(
                chat_event_sentence(&unmuted, "Ada", " "),
                "Ada görüntülü sohbette bir katılımcının sesini açtı"
            );
            assert_eq!(
                chat_event_sentence(
                    &event(ChatEventAction::IsAllHistoryAvailableToggled(false)),
                    "Ada",
                    ""
                ),
                "Ada sohbet geçmişini yeni üyelerden gizledi"
            );
        });
    }

    #[test]
    fn counts_take_no_plural_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(slow_mode_label(1), "1 saniye");
            assert_eq!(slow_mode_label(30), "30 saniye");
            assert_eq!(slow_mode_label(7_200), "2 saat");
            assert_eq!(slow_mode_label(0), "Kapalı");
            assert_eq!(topic_list_summary(3, 3, false, false), "3 konu");
            assert_eq!(
                topic_list_summary(3, 10, false, true),
                "Toplam 10 konudan 3 tanesi gösteriliyor. Liste daha fazlasını gösteremiyor"
            );
            assert_eq!(
                delete_extra_labels("Bob", 3).1,
                "Bu 3 göndereni gruptan çıkar"
            );
        });
    }

    #[test]
    fn the_english_list_wording_keeps_its_plurals() {
        assert_eq!(topic_list_summary(1, 1, false, false), "1 topic");
        assert_eq!(
            topic_list_summary(3, 10, false, true),
            "3 of 10 topics. This is as far as the list goes"
        );
        // Each action names what it acted on: the sender, or the messages.
        assert_eq!(
            delete_extras_announcement(true, true, true),
            "Also deleted their other messages, removed them from the group and reported the \
             selected ones as spam"
        );
        assert_eq!(
            delete_extras_announcement(false, true, true),
            "Also removed them from the group and reported the selected messages as spam"
        );
        assert_eq!(
            delete_extras_announcement(true, true, false),
            "Also deleted their other messages and removed them from the group"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                delete_extras_announcement(false, false, true),
                "Ayrıca seçilen mesajlar spam olarak şikâyet edildi"
            );
        });
    }

    #[test]
    fn a_topic_row_reads_in_turkish_with_its_counts() {
        tg_i18n::with_language("tr", || {
            let mut row = super::topic_summary_tests::topic("");
            row.info.is_general = true;
            row.info.is_closed = true;
            row.unread_count = 4;
            row.unread_mention_count = 2;
            assert_eq!(
                topic_row_label(&row),
                "Genel, kapalı, sizden bahseden 2 mesaj, 4 okunmamış"
            );
            row.info.is_general = false;
            row.info.is_closed = false;
            row.unread_mention_count = 0;
            row.unread_count = 0;
            assert_eq!(topic_row_label(&row), "Adsız konu");
            assert_eq!(
                ownership_transfer_blocked(OwnershipTransferReadiness::SessionTooFresh {
                    retry_after: 90
                }),
                "Bu oturumda çok kısa süre önce giriş yapıldı. Yeniden denemek için 2 dakika bekleyin."
            );
        });
    }
}
