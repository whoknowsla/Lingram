//! tg-summary: the single source of user-facing summary/narration text
//! (design lesson: one text function per purpose family prevents
//! visual/spoken divergence — `Common/Automation.cs`).
//!
//! Pure functions over `tg-core` types; no GTK, no I/O.

mod shortcuts;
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
        return "Saved Messages".to_owned();
    }
    for candidate in names.iter().map(|name| name.trim()) {
        if !candidate.is_empty() {
            return candidate.to_owned();
        }
    }
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => "Deleted account".to_owned(),
        _ => "Unnamed chat".to_owned(),
    }
}

/// The same fallbacks for a chat that is only known as a profile. A deleted
/// account carries no name at all — TDLib leaves both the chat title and
/// every name field empty — so a control built from `profile.title` alone
/// would ask "Block ?" and announce " blocked".
pub fn profile_display_title(profile: &ChatProfile) -> String {
    display_title(profile.is_saved_messages, profile.kind, &[&profile.title])
}

/// Content summary, mirroring `Automation.GetSummary(details: false)`: the
/// type label plus the caption. Used for chat-list previews and anywhere a
/// short line is wanted.
pub fn content_summary(content: &MessageContent) -> String {
    compose_summary(content, false)
}

/// Narration form of the summary — `Automation.GetSummary(details: true)`.
/// Adds duration, unplayed state and (only while the file is not downloaded)
/// the size, exactly the extra segments Unigram speaks and does not show.
pub fn content_details(content: &MessageContent) -> String {
    compose_summary(content, true)
}

/// Said when editing starts: the text being edited, read once so the user
/// knows which message they are changing. Sanitized like every other message
/// body this crate speaks — bidi overrides and invisible characters from the
/// sender's text never reach the screen reader.
pub fn editing_announcement(text: &str) -> String {
    format!("Editing message: {}", tg_core::text::sanitize_spoken(text))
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
pub fn not_savable_sentence(count: usize) -> &'static str {
    if count == 1 {
        "This message is protected and cannot be copied or saved"
    } else {
        "These messages are protected and cannot be copied or saved"
    }
}

/// Accessible label for one entry in the focus-only reaction list. Reactions
/// intentionally do not enter `message_row_label`: arrowing through history
/// stays concise, while Tab exposes these counted entries on demand.
/// A name with the blanks taken out: the trimmed text, or the fallback when
/// there is nothing left of it. Remote names are routinely empty here — a
/// deleted account, a topic TDLib leaves to the client, an account whose
/// `getMe` has not answered — and a blank label is unusable by ear.
fn trimmed_or<'a>(text: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

/// What a group's people are called. A channel has subscribers, everything
/// else has members, and the two are never mixed in one sentence.
fn member_noun(is_channel: bool) -> &'static str {
    if is_channel {
        "subscriber"
    } else {
        "member"
    }
}

/// "1 reaction" / "3 reactions". Every counted noun this crate speaks takes
/// a plain "s" plural, and one place to say so keeps a mismatched one from
/// being read out.
fn plural<N>(count: N, unit: &str) -> String
where
    N: std::fmt::Display + PartialEq + From<u8>,
{
    if count == N::from(1) {
        format!("1 {unit}")
    } else {
        format!("{count} {unit}s")
    }
}

pub fn reaction_label(emoji: &str, total_count: i64, is_chosen: bool) -> String {
    let count = plural(total_count.max(0), "reaction");
    if is_chosen {
        format!("{emoji}: {count}, you reacted")
    } else {
        format!("{emoji}: {count}")
    }
}

/// One standard emoji category shared by every front end. The grouping and
/// names follow Unigram's `Common/Emoticon.cs` and English resources; keeping
/// them above the widget layer prevents the GTK and future front ends from
/// quietly offering different pickers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiCategory {
    pub name: &'static str,
    pub emoji: &'static [&'static str],
}

/// Standard Unicode emoji categories shown by the message composer picker.
/// Custom Telegram emoji are deliberately separate: inserting one requires a
/// formatted-text entity rather than an ordinary Unicode string.
pub const EMOJI_CATEGORIES: &[EmojiCategory] = &[
    EmojiCategory {
        name: "Emoji & People",
        emoji: &[
            "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣", "😊", "😇", "🙂", "🙃", "😉", "😌",
            "😍", "🥰", "😘", "😋", "😜", "🤪", "🤨", "🧐", "🤓", "😎", "🥳", "😏", "😒", "😞",
            "😢", "😭", "😡", "🤯", "😴", "🤗", "🤔", "🤭", "🤫", "🙄", "👍", "👎", "👏", "🙌",
            "👋", "🤝", "🙏", "💪", "❤️", "💔",
        ],
    },
    EmojiCategory {
        name: "Animals and nature",
        emoji: &[
            "🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼", "🐨", "🐯", "🦁", "🐮", "🐷", "🐸",
            "🐵", "🙈", "🙉", "🙊", "🐔", "🐧", "🐦", "🐤", "🦄", "🐝", "🦋", "🐌", "🐞", "🐢",
            "🐍", "🦎", "🐙", "🦀", "🐬", "🐳", "🌵", "🌲", "🌳", "🌴", "🌱", "🌿", "☘️", "🍀",
            "🌸", "🌹", "🌻", "🌞", "⭐", "🌈",
        ],
    },
    EmojiCategory {
        name: "Food and drink",
        emoji: &[
            "🍏", "🍎", "🍐", "🍊", "🍋", "🍌", "🍉", "🍇", "🍓", "🫐", "🍈", "🍒", "🍑", "🥭",
            "🍍", "🥥", "🥝", "🍅", "🥑", "🥦", "🥕", "🌽", "🌶️", "🍄", "🍞", "🥐", "🥨", "🧀",
            "🥚", "🍳", "🥞", "🥓", "🍔", "🍟", "🍕", "🌭", "🌮", "🍿", "🍣", "🍚", "🍜", "🍦",
            "🍩", "🍪", "🎂", "☕", "🍺", "🥤",
        ],
    },
    EmojiCategory {
        name: "Activity",
        emoji: &[
            "⚽", "🏀", "🏈", "⚾", "🥎", "🎾", "🏐", "🏉", "🥏", "🎱", "🏓", "🏸", "🏒", "🏑",
            "🥍", "🏏", "⛳", "🏹", "🎣", "🥊", "🥋", "⛸️", "🎿", "🏂", "🏋️", "🤼", "🤸", "⛹️",
            "🤺", "🤾", "🏌️", "🏇", "🧘", "🏄", "🏊", "🚴", "🏆", "🥇", "🥈", "🥉", "🎨", "🎭",
            "🎬", "🎤", "🎧", "🎮", "🎯", "🎲",
        ],
    },
    EmojiCategory {
        name: "Travel and places",
        emoji: &[
            "🚗", "🚕", "🚌", "🚎", "🏎️", "🚓", "🚑", "🚒", "🚚", "🚜", "🛵", "🚲", "🚂", "🚆",
            "🚇", "🚊", "✈️", "🚀", "🚁", "⛵", "🚢", "⚓", "⛽", "🚦", "🗺️", "🗿", "🗽", "🗼",
            "🏰", "🏯", "🎡", "🎢", "⛲", "🏖️", "🏝️", "🏜️", "🌋", "⛰️", "🏕️", "🏠", "🏢", "🏥",
            "🏦", "🏨", "⛪", "🌅", "🌃", "🌌",
        ],
    },
    EmojiCategory {
        name: "Objects",
        emoji: &[
            "⌚", "📱", "💻", "⌨️", "🖥️", "🖨️", "🕹️", "💾", "📷", "🎥", "☎️", "📺", "📻", "🎙️",
            "⏰", "⌛", "🔋", "🔌", "💡", "🔦", "💰", "💳", "💎", "🔧", "🔨", "⚙️", "🧲", "🔫",
            "💣", "🔪", "🛡️", "🔮", "💊", "💉", "🧬", "🔑", "🚪", "🛏️", "🧸", "🎁", "🎈", "✉️",
            "📦", "📚", "📎", "✂️", "✏️", "🔍",
        ],
    },
    EmojiCategory {
        name: "Symbols",
        emoji: &[
            "❤️", "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "❣️", "💕", "💯", "💢",
            "💥", "💫", "💦", "💨", "🕊️", "✅", "❌", "⭕", "❗", "❓", "⚠️", "♻️", "🔱", "🔰",
            "☑️", "✔️", "➕", "➖", "➗", "✖️", "♾️", "‼️", "▶️", "⏸️", "⏹️", "⏺️", "⬆️", "⬇️",
            "⬅️", "➡️", "🔄", "🔀", "🎵", "🔔",
        ],
    },
    EmojiCategory {
        name: "Flags",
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
    format!("{}, {} emoji", category.name, category.emoji.len())
}

/// Channel-post discussion entry, following Unigram's zero/non-zero wording.
pub fn comments_label(reply_count: i64) -> String {
    match reply_count.max(0) {
        0 => "Leave a comment".to_owned(),
        count => plural(count, "comment"),
    }
}

/// Title of an opened channel discussion. Unlike the post action, an empty
/// thread still names the place rather than instructing the user.
pub fn comments_title(reply_count: i64) -> String {
    match reply_count.max(0) {
        0 => "Comments".to_owned(),
        count => plural(count, "comment"),
    }
}

/// Concise, self-contained narration for a hit in the in-chat search dialog.
/// Reactions and delivery bookkeeping stay out of search results; the user
/// needs sender, matching content and time before deciding whether to jump.
pub fn message_search_result_label(msg: &Message, sender_name: &str, now_unix: i64) -> String {
    let mut parts = Vec::with_capacity(3);
    if msg.is_outgoing {
        parts.push("You".to_owned());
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    pub name: String,
    pub value: String,
    pub copy: Option<String>,
}

impl ProfileRow {
    fn plain(name: &str, value: impl Into<String>) -> ProfileRow {
        ProfileRow {
            name: name.to_owned(),
            value: value.into(),
            copy: None,
        }
    }

    fn copyable(name: &str, value: impl Into<String>, copy: impl Into<String>) -> ProfileRow {
        ProfileRow {
            name: name.to_owned(),
            value: value.into(),
            copy: Some(copy.into()),
        }
    }

    /// How the row is spoken: the name, the value, and — where activation
    /// copies — the fact that it does, because a keyboard promise that is
    /// not announced is a keyboard promise nobody uses.
    pub fn narration(&self) -> String {
        match &self.copy {
            Some(_) => format!("{}, {}, press Enter to copy", self.name, self.value),
            None => format!("{}, {}", self.name, self.value),
        }
    }
}

/// What was copied, for the announcement that follows an activated row.
pub fn profile_row_copied(row: &ProfileRow) -> String {
    format!("{} copied", row.name)
}

/// Label/value rows for the conversation information surface. Empty fields
/// are privacy decisions made by Telegram and are omitted rather than
/// announced as misleading placeholders.
pub fn chat_profile_rows(profile: &ChatProfile, now_unix: i64) -> Vec<ProfileRow> {
    let mut rows = Vec::with_capacity(8);
    let type_name = if profile.is_saved_messages {
        "Saved Messages"
    } else {
        match (profile.kind, profile.user_kind) {
            (_, Some(UserKind::Bot)) => "Bot",
            (_, Some(UserKind::Deleted)) => "Deleted account",
            (ChatKind::Secret { .. }, _) => "Secret chat",
            (ChatKind::Private { .. }, _) => "Person",
            (ChatKind::BasicGroup, _) | (ChatKind::Supergroup { is_channel: false }, _) => "Group",
            (ChatKind::Supergroup { is_channel: true }, _) => "Channel",
        }
    };
    rows.push(ProfileRow::plain("Type", type_name));

    if !profile.username.trim().is_empty() {
        let username = format!("@{}", profile.username.trim().trim_start_matches('@'));
        rows.push(ProfileRow::copyable("Username", username.clone(), username));
    }
    if !profile.phone_number.trim().is_empty() {
        let number = profile.phone_number.trim();
        let number = if number.starts_with('+') {
            number.to_owned()
        } else {
            format!("+{number}")
        };
        rows.push(ProfileRow::copyable("Phone", number.clone(), number));
    }
    if let Some(presence) = profile.presence {
        // The header's "just now" and "N minutes ago" steps are deliberately
        // absent here: a row that is read on demand says the time, and an
        // unknown presence gets no row at all rather than a guess.
        let value = match presence {
            UserPresence::Unknown => None,
            UserPresence::Offline(timestamp) if timestamp > 0 => {
                Some(format!("Last seen {}", relative_time(timestamp, now_unix)))
            }
            other => Some(user_presence_label(other, now_unix)),
        };
        if let Some(value) = value {
            rows.push(ProfileRow::plain("Status", value));
        }
    }
    if let Some(count) = profile.member_count.filter(|count| *count >= 0) {
        let channel = profile.kind.is_channel();
        rows.push(ProfileRow::plain(
            if channel { "Subscribers" } else { "Members" },
            plural(count, member_noun(channel)),
        ));
    }
    if profile.is_premium {
        rows.push(ProfileRow::plain("Account", "Telegram Premium"));
    }
    if !profile.about.trim().is_empty() {
        let about = profile.about.trim().to_owned();
        rows.push(ProfileRow::copyable("About", about.clone(), about));
    }
    if !profile.invite_link.trim().is_empty() {
        rows.push(ProfileRow::copyable(
            "Invite link",
            profile.invite_link.clone(),
            profile.invite_link.clone(),
        ));
    }
    if let Some(secret) = &profile.secret_chat {
        rows.push(ProfileRow::plain(
            "Encryption",
            secret_chat_state_label(secret.state, secret.is_outbound, &profile.title),
        ));
        rows.push(ProfileRow::plain(
            "Self-destruct timer",
            self_destruct_timer_label(profile.message_auto_delete_time),
        ));
    } else if profile.message_auto_delete_time > 0 {
        rows.push(ProfileRow::plain(
            "Auto-delete",
            self_destruct_timer_label(profile.message_auto_delete_time),
        ));
    }
    rows
}

/// The name of a chat information tab.
///
/// A tab's label is its accessible name, so these have to stand alone: "Media"
/// read on its own has to say what pressing it gets you.
pub fn profile_tab_label(tab: ProfileTab, is_channel: bool) -> &'static str {
    match tab {
        ProfileTab::Information => "Information",
        ProfileTab::Members => {
            if is_channel {
                "Subscribers"
            } else {
                "Members"
            }
        }
        ProfileTab::Media => "Media",
    }
}

/// The name of a shared-media kind, as the media filter chooser lists them.
///
/// Unigram's tab names (`Strings.Media`, `Files`, `Links`, `MusicFiles`,
/// `Voice`, `GIFs`), with photos and videos split out because here they are
/// entries in a chooser rather than tabs of their own.
pub fn media_filter_label(filter: MediaFilter) -> &'static str {
    match filter {
        MediaFilter::PhotoAndVideo => "Photos and videos",
        MediaFilter::Photo => "Photos",
        MediaFilter::Video => "Videos",
        MediaFilter::Animation => "GIFs",
        MediaFilter::Audio => "Music",
        MediaFilter::VoiceAndVideoNote => "Voice and video messages",
        MediaFilter::Document => "Files",
        MediaFilter::Url => "Links",
    }
}

/// What the media list says about itself once a page has loaded.
///
/// The count is a `Status`, so it reaches the screen reader without moving
/// focus; it has to name the kind as well as the number, because the kind is
/// what the user just changed.
pub fn media_result_summary(filter: MediaFilter, shown: usize, total: i64) -> String {
    let kind = media_filter_label(filter).to_lowercase();
    if shown == 0 {
        return format!("No {kind} in this chat");
    }
    if total > shown as i64 {
        format!("{shown} of {total} {kind}")
    } else if shown == 1 {
        format!("1 of the {kind}")
    } else {
        format!("{shown} {kind}")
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
    if member.is_bot {
        label.push_str(", bot");
    }
    let standing = match member.status {
        ChatMemberStatus::Creator { .. } => Some("creator"),
        ChatMemberStatus::Administrator { .. } => Some("administrator"),
        ChatMemberStatus::Restricted { .. } => Some("restricted"),
        ChatMemberStatus::Banned { .. } => Some("banned"),
        ChatMemberStatus::Left => Some("left"),
        ChatMemberStatus::Member => None,
    };
    if let Some(standing) = standing {
        label.push_str(", ");
        label.push_str(standing);
    }
    label
}

/// What the Members list says about itself once a page has loaded.
pub fn chat_member_summary(shown: usize, total: i64, is_channel: bool) -> String {
    let noun = member_noun(is_channel);
    if shown == 0 {
        return format!("No {noun}s listed");
    }
    if total > shown as i64 {
        format!("{shown} of {}", plural(total, noun))
    } else {
        plural(shown as i64, noun)
    }
}

/// Accessible body for the confirmation shown before joining through an
/// invite link. The dialog heading already says the chat's title, so this
/// describes the facts that determine whether joining is appropriate.
pub fn chat_invite_preview(invite: &ChatInvite) -> String {
    let channel = invite.kind == InviteChatKind::Channel;
    let mut parts = vec![if channel {
        "Channel".to_owned()
    } else {
        "Group".to_owned()
    }];
    if invite.member_count > 0 {
        parts.push(plural(invite.member_count, member_noun(channel)));
    }
    if !invite.description.trim().is_empty() {
        parts.push(tg_core::text::sanitize_spoken(invite.description.trim()));
    }
    if invite.requires_subscription {
        parts.push("This invite requires a paid subscription".to_owned());
    } else if invite.creates_join_request {
        parts.push("An administrator must approve your request".to_owned());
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

/// What a secret chat's key exchange has reached, in the words Unigram uses
/// (`AwaitingEncryption`, `EncryptedChatStartedOutgoing`,
/// `EncryptedChatStartedIncoming`, `EncryptionRejected`). This is both the
/// chat row's preview while there are no messages and the conversation
/// header's status, so the two cannot describe the same state differently.
pub fn secret_chat_state_label(state: SecretChatState, is_outbound: bool, title: &str) -> String {
    let title = title.trim();
    match state {
        SecretChatState::Pending => {
            if title.is_empty() {
                "Waiting for the other person to come online".to_owned()
            } else {
                format!("Waiting for {title} to come online")
            }
        }
        SecretChatState::Ready => {
            if is_outbound {
                if title.is_empty() {
                    "They joined your secret chat".to_owned()
                } else {
                    format!("{title} joined your secret chat")
                }
            } else {
                "You joined the secret chat".to_owned()
            }
        }
        SecretChatState::Closed => "Secret chat cancelled".to_owned(),
    }
}

/// A self-destruct timer as a menu entry and as a sentence fragment: spelled
/// out in full words because it is read aloud. Unigram's `Locale.FormatTtl`
/// abbreviates ("5s"), which a screen reader says as "five ess".
pub fn self_destruct_timer_label(seconds: i64) -> String {
    match seconds {
        s if s <= 0 => "Off".to_owned(),
        s if s < 60 => plural(s, "second"),
        s if s < 60 * 60 => plural(s / 60, "minute"),
        s if s < 60 * 60 * 24 => plural(s / (60 * 60), "hour"),
        s if s < 60 * 60 * 24 * 7 => plural(s / (60 * 60 * 24), "day"),
        s => plural(s / (60 * 60 * 24 * 7), "week"),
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
    let (count, unit) = [
        (MONTH, "month"),
        (WEEK, "week"),
        (DAY, "day"),
        (HOUR, "hour"),
        (MINUTE, "minute"),
    ]
    .into_iter()
    .find(|(size, _)| seconds % size == 0)
    .map(|(size, unit)| (seconds / size, unit))
    .unwrap_or((seconds, "second"));
    let period = if count == 1 {
        unit.to_owned()
    } else {
        plural(count, unit)
    };
    format!("Subscription renews every {period}.")
}

/// The sentence that says what the encryption key is for, from Unigram's
/// `EncryptionKeyDescription`. The image half of Unigram's popup is dropped:
/// an identicon cannot be compared without sight, and the hex fingerprint it
/// is drawn from carries exactly the same information.
pub fn encryption_key_description(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return "This key was derived from the encryption key for this secret chat. \
                If it reads the same on the other person's device, \
                end-to-end encryption is guaranteed."
            .to_owned();
    }
    format!(
        "This key was derived from the encryption key for this secret chat with {name}. \
         If it reads the same on {name}'s device, end-to-end encryption is guaranteed."
    )
}

/// The key fingerprint as text to compare aloud or on screen: uppercase hex,
/// in groups of four bytes, four bytes per group and two groups per line —
/// Unigram's `IdenticonPopup.Stringify` layout. The grouping is what makes it
/// checkable by ear; one 64-character run is not.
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
        UserPresence::Online => "Online".to_owned(),
        UserPresence::Offline(timestamp) if timestamp > 0 => {
            let elapsed = now_unix.saturating_sub(timestamp);
            if elapsed < 60 {
                "Last seen just now".to_owned()
            } else if elapsed < 60 * 60 {
                format!("Last seen {} ago", plural(elapsed / 60, "minute"))
            } else {
                format!("Last seen {}", relative_time(timestamp, now_unix))
            }
        }
        UserPresence::Offline(_) => "Offline".to_owned(),
        UserPresence::Recently => "Last seen recently".to_owned(),
        UserPresence::LastWeek => "Last seen within a week".to_owned(),
        UserPresence::LastMonth => "Last seen within a month".to_owned(),
        UserPresence::Unknown => "Last seen a long time ago".to_owned(),
    }
}

/// One resolved transient action: the store owns the action while the caller
/// resolves its sender id to the first name/title spoken by Unigram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderAction {
    pub sender: String,
    pub kind: ChatActionKind,
}

/// Visible subtitle and accessible status for the conversation header.
/// Active actions replace presence/member counts, exactly as Unigram's
/// `UpdateChatActions` hides the ordinary subtitle while they are present.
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
    // box is missing, and Unigram puts the same sentence in the banner it
    // draws over the composer (`ChatView.UpdateSecretChat`). A ready secret
    // chat reads like any other private chat.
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
            Some(UserKind::Bot) => "Bot".to_owned(),
            Some(UserKind::Deleted) => "Deleted account".to_owned(),
            _ => presence
                .map(|presence| user_presence_label(presence, now_unix))
                .unwrap_or_default(),
        },
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => {
            let mut parts = Vec::with_capacity(2);
            if member_count > 0 {
                parts.push(plural(member_count, member_noun(kind.is_channel())));
            }
            // Unigram suppresses 0 and 1: seeing yourself as the sole online
            // member adds no useful information.
            if online_member_count > 1 {
                parts.push(format!("{online_member_count} online"));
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
        return format!("{} is {}", action.sender, action_phrase(&action.kind));
    }
    let first = actions[0].sender.as_str();
    let second = actions[1].sender.as_str();
    if actions.len() == 2 {
        format!("{first}, {second} are typing")
    } else {
        format!(
            "{first}, {second} and {} more are typing",
            actions.len() - 2
        )
    }
}

fn action_phrase(action: &ChatActionKind) -> String {
    match action {
        ChatActionKind::Typing => "typing".to_owned(),
        ChatActionKind::RecordingVideo => "recording a video".to_owned(),
        ChatActionKind::UploadingVideo => "sending a video".to_owned(),
        ChatActionKind::RecordingVoiceNote => "recording a voice message".to_owned(),
        ChatActionKind::UploadingVoiceNote => "sending a voice message".to_owned(),
        ChatActionKind::UploadingPhoto => "sending a photo".to_owned(),
        ChatActionKind::UploadingDocument => "sending a file".to_owned(),
        ChatActionKind::ChoosingSticker => "choosing a sticker".to_owned(),
        ChatActionKind::ChoosingLocation => "choosing a location".to_owned(),
        ChatActionKind::ChoosingContact => "choosing a contact".to_owned(),
        ChatActionKind::PlayingGame => "playing a game".to_owned(),
        ChatActionKind::RecordingVideoNote => "recording a video message".to_owned(),
        ChatActionKind::UploadingVideoNote => "sending a video message".to_owned(),
        ChatActionKind::WatchingAnimations(emoji) if !emoji.is_empty() => {
            format!("watching {emoji} animations")
        }
        ChatActionKind::WatchingAnimations(_) => "watching an animation".to_owned(),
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
            return "Unsupported attachment, update the app".to_owned();
        }
        MessageContent::Photo { caption, file } => {
            parts.push("Photo".into());
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Video {
            caption,
            file,
            duration,
            file_name,
        } => {
            parts.push("Video".into());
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
            parts.push("GIF".into());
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
            parts.push("Music".into());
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
            parts.push("Voice message".into());
            push_caption(&mut parts, caption);
            if details {
                if !is_listened {
                    parts.push("Not played".into());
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
            parts.push("Round message".into());
            if details {
                if !is_listened {
                    parts.push("Not played".into());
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
                "Document".to_owned()
            } else {
                file_name.clone()
            });
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Sticker { emoji } => {
            parts.push(if emoji.is_empty() {
                "Sticker".to_owned()
            } else {
                format!("{emoji} Sticker")
            });
        }
        MessageContent::Poll(poll) => {
            let kind = match &poll.kind {
                tg_core::types::PollKind::Quiz { .. } => "Quiz",
                tg_core::types::PollKind::Regular if poll.is_anonymous => "Anonymous poll",
                tg_core::types::PollKind::Regular => "Poll",
            };
            parts.push(kind.to_owned());
            if !poll.question.is_empty() {
                parts.push(poll.question.clone());
            }
            if poll.is_closed {
                parts.push("Final results".to_owned());
            }
            if details && poll.total_voter_count > 0 {
                parts.push(plural(poll.total_voter_count, "vote"));
            }
        }
        MessageContent::Other { kind, caption } => {
            parts.push(kind.clone());
            push_caption(&mut parts, caption);
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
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
/// the number is noise (`accessibility-observations.md §2`).
fn push_size(parts: &mut Vec<String>, details: bool, file: &tg_core::types::FileRef) {
    if details && !file.is_downloading_completed {
        let size = file.best_size();
        if size > 0 {
            parts.push(format_size(size));
        }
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
    format!("{rate}×")
}

/// The rate as it is *said*. "×" is read out by screen readers as anything
/// from "multiplication sign" to nothing at all, so the spoken form spells
/// the word and names normal speed rather than reciting "1".
pub fn playback_speed_announcement(rate: f64) -> String {
    if (rate - 1.0).abs() < f64::EPSILON {
        "Speed: normal".to_owned()
    } else {
        format!("Speed: {rate} times")
    }
}

/// The volume as it is said, on every press of Up or Down. A percentage
/// rather than a bare number because the value has no unit of its own, and
/// the two ends are named: "0 percent" leaves the user guessing whether the
/// key did anything.
pub fn volume_announcement(volume: f64) -> String {
    let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as i64;
    match percent {
        0 => "Volume: muted".to_owned(),
        100 => "Volume: full".to_owned(),
        percent => format!("Volume: {percent} percent"),
    }
}

/// The media window's non-standard key map, read from the position slider's
/// description. `Description` rather than help text because gtk4-rs 0.11
/// does not bind `HELP_TEXT` and Orca reads this one.
pub fn player_keys(has_speed_control: bool) -> &'static str {
    if has_speed_control {
        "Left and Right seek five seconds, with Shift one minute, with Control five minutes. \
         Up and Down change the volume. Control and Shift with Left and Right change the speed. \
         Space plays or pauses. Escape closes the player"
    } else {
        "Left and Right seek five seconds, with Shift one minute, with Control five minutes. \
         Up and Down change the volume. Space plays or pauses. Escape closes the player"
    }
}

/// The play button's description: the short form of [`player_keys`], read
/// on landing in the player. Speed is Control *and* Shift with the arrows —
/// Shift alone seeks a minute (`tg_core::playback::playback_command`) — so
/// this must not say otherwise, or the key the user is told changes the speed
/// jumps them a minute through the recording instead.
pub fn player_button_description(has_speed_control: bool) -> &'static str {
    if has_speed_control {
        "Space plays or pauses, Left and Right seek, Control and Shift with Left and Right \
         change the speed, Escape closes the player"
    } else {
        "Space plays or pauses, Left and Right seek five seconds, Escape closes the player"
    }
}

/// Why a chat has no message box. One sentence, because it is both the
/// visible text and what the screen reader says on entering the chat.
pub fn send_restriction_reason(restriction: SendRestriction) -> &'static str {
    match restriction {
        SendRestriction::ChannelReadOnly => "Only admins can post in this channel",
        SendRestriction::GroupMuted => "Sending messages is turned off in this group",
        SendRestriction::Restricted => "You are not allowed to send messages here",
        SendRestriction::NotMember => "Join this chat to send messages",
        SendRestriction::SecretChatPending => {
            "Waiting for the other person's device to accept this secret chat"
        }
        SendRestriction::SecretChatClosed => "This secret chat was cancelled",
        SendRestriction::Blocked { bot: false } => {
            "You blocked this person. Unblock them to send messages"
        }
        SendRestriction::Blocked { bot: true } => "You blocked this bot. Unblock it to write here",
    }
}

/// The heading of the question asked before blocking or unblocking someone.
/// Both Unigram and this client confirm both directions
/// (`AreYouSureBlockContact`, `AreYouSureUnblockContact`), because either one
/// silently changes what a person can do to you.
pub fn block_confirmation_heading(title: &str, blocking: bool) -> String {
    if blocking {
        format!("Block {title}?")
    } else {
        format!("Unblock {title}?")
    }
}

/// The body of that question. Unigram's `BlockUserAlert` names what a block
/// actually stops — "from messaging and calling you on Telegram" — and that
/// is the part being decided, so it is kept.
pub fn block_confirmation_body(title: &str, blocking: bool, bot: bool) -> String {
    match (blocking, bot) {
        (true, false) => {
            format!("{title} will not be able to message or call you, and will not see when you are online.")
        }
        (true, true) => {
            format!("{title} will stop sending you messages. You can unblock it again at any time.")
        }
        (false, false) => {
            format!("{title} will be able to message and call you again.")
        }
        (false, true) => format!("{title} will be able to message you again."),
    }
}

/// Said once the server has answered, naming who it was about: the row or
/// conversation the user acted on may no longer be where the focus is.
pub fn block_announcement(title: &str, blocking: bool) -> String {
    if blocking {
        format!("{title} blocked")
    } else {
        format!("{title} unblocked")
    }
}

/// The window title and heading of a report, naming what is being reported.
/// A report of the whole chat and a report of three messages are different
/// enough that the difference has to be spoken, not inferred from a count
/// nobody reads out.
pub fn report_window_title(message_count: usize) -> String {
    match message_count {
        0 => "Report chat".to_owned(),
        1 => "Report message".to_owned(),
        n => format!("Report {n} messages"),
    }
}

/// What the report is about, said once at the top of the dialog so the user
/// knows what leaves the app if they finish the walk.
pub fn report_subject(title: &str, message_count: usize) -> String {
    match message_count {
        0 => format!("Reporting {title} to Telegram's moderators."),
        1 => format!("Reporting one message in {title} to Telegram's moderators."),
        n => format!("Reporting {n} messages in {title} to Telegram's moderators."),
    }
}

/// The comment box's own name. Unigram's `Report2Comment` /
/// `Report2CommentOptional` make the same distinction, and it is the whole
/// difference between a field that must be filled and one that may be
/// skipped — so it belongs in the name a screen reader reads, not only in a
/// disabled button.
pub fn report_comment_label(is_optional: bool) -> &'static str {
    if is_optional {
        "Comment (optional)"
    } else {
        "Comment"
    }
}

/// The sentence under the comment box, which Unigram varies by chat kind
/// (`Report2CommentInfoUser` / `Group` / `Channel`).
pub fn report_comment_info(kind: &ChatKind) -> &'static str {
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => {
            "Please help the moderators by saying what is wrong with the person you are reporting."
        }
        ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false } => {
            "Please help the moderators by saying what is wrong with the group you are reporting."
        }
        ChatKind::Supergroup { is_channel: true } => {
            "Please help the moderators by saying what is wrong with the channel you are reporting."
        }
    }
}

/// Said when the report has reached the moderators. Unigram's `Reported2`
/// says the same two things: it was received, and a person will look at it.
pub fn report_sent() -> &'static str {
    "Report sent. Telegram moderators will review it."
}

/// Said when the server answers `reportChatResultMessagesRequired`: the
/// dialog closes and the conversation enters selection mode, which is a
/// change of surface the user cannot see happen.
pub fn report_choose_messages() -> &'static str {
    "Choose the messages to report with the space bar, then report the \
     selection from the message menu."
}

/// Human byte size with one decimal above the kilobyte.
pub fn format_size(bytes: i64) -> String {
    const UNITS: [(&str, f64); 3] = [("GB", 1_073_741_824.0), ("MB", 1_048_576.0), ("KB", 1024.0)];
    let value = bytes.max(0) as f64;
    for (unit, scale) in UNITS {
        if value >= scale {
            return format!("{:.1} {unit}", value / scale);
        }
    }
    format!("{} bytes", bytes.max(0))
}

/// Chat-list row narration, spoken order per
/// `accessibility-observations.md §3`, including the documented Linux fix:
/// drafts are spoken ("Draft: …") when they exist, matching the visual cell.
pub fn chat_row_label(chat: &Chat, facts: &ChatRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(10);

    // Identity block.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        parts.push("Secret chat".into());
    }
    let title = chat_display_title(chat, facts);
    if facts.is_saved_messages {
        parts.push(title);
    } else {
        match &chat.kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => {
                if facts.is_bot {
                    parts.push(format!("Bot, {title}"));
                } else {
                    parts.push(title);
                }
            }
            ChatKind::BasicGroup => parts.push(format!("Group, {title}")),
            ChatKind::Supergroup { is_channel: true } => {
                parts.push(format!("Channel, {title}"));
            }
            ChatKind::Supergroup { is_channel: false } => {
                parts.push(format!("Group, {title}"));
            }
        }
    }
    if facts.is_online {
        parts.push("Online".into());
    }

    // Badges.
    if chat.unread_count > 0 {
        parts.push(plural(chat.unread_count, "new message"));
    } else if chat.is_marked_as_unread {
        parts.push("Marked unread".into());
    }
    if chat.unread_mention_count > 0 {
        parts.push(plural(chat.unread_mention_count, "mention"));
    }
    if chat.unread_reaction_count > 0 {
        parts.push("New reactions".into());
    }
    if chat.is_muted {
        parts.push("Notifications muted".into());
    }

    // Preview: draft wins over last message (Linux fix for Unigram's
    // visual/spoken divergence); secret chats never speak content.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        // No content for a secret chat — the row says where the key exchange
        // has got to instead, as Unigram's `ChatCell` does.
        if let Some(secret) = &facts.secret_chat {
            parts.push(secret_chat_state_label(
                secret.state,
                secret.is_outbound,
                &chat_display_title(chat, facts),
            ));
        }
    } else if let Some(draft) = &chat.draft {
        parts.push(format!("Draft: {}", trim_preview(&draft.text.text, 80)));
    } else if let Some(last) = &chat.last_message {
        let summary = trim_preview(&content_summary(&last.content), 80);
        if facts.last_is_own {
            parts.push(format!("From you: {summary}"));
        } else if facts.last_sender_name.is_empty() {
            parts.push(summary);
        } else {
            parts.push(format!("From {}: {summary}", facts.last_sender_name));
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
/// exchange has got to instead, as Unigram's `ChatCell` does.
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
        return format!("Draft: {}", draft.text.text);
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
}

/// Message row narration, composed in Unigram's exact order
/// (`MessageBubble.GetAutomationName`, `accessibility-observations.md §1`):
/// sender → unread → reply → forward → content → edited → sending state /
/// date → read.
pub fn message_row_label(msg: &Message, facts: &MessageRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(8);

    if !facts.sender_name.is_empty() {
        parts.push(facts.sender_name.clone());
    }
    if msg.reply_to.is_some() {
        let target = if facts.reply_sender.is_empty() {
            "Replying to message".to_owned()
        } else {
            format!("Replying to {}", facts.reply_sender)
        };
        if facts.reply_preview.is_empty() {
            parts.push(target);
        } else {
            parts.push(format!(
                "{target}: {}",
                trim_preview(&tg_core::text::sanitize_spoken(&facts.reply_preview), 60)
            ));
        }
    }
    if let Some(origin) = &msg.forward_origin {
        if origin.is_empty() {
            parts.push("Forwarded".into());
        } else {
            parts.push(format!(
                "Forwarded from {}",
                tg_core::text::sanitize_spoken(origin)
            ));
        }
    }

    parts.push(content_details(&msg.content));

    if msg.is_channel_post {
        if let Some(reply_info) = &msg.reply_info {
            parts.push(comments_label(reply_info.reply_count));
        }
    }

    if msg.is_pinned {
        parts.push("Pinned".into());
    }
    if msg.edit_date > 0 {
        parts.push("Edited".into());
    }

    match &msg.sending_state {
        SendingState::Pending => parts.push("Sending…".into()),
        SendingState::Failed { error, .. } => {
            if error.is_empty() {
                parts.push("Not sent, retry available".into());
            } else {
                parts.push(format!("Not sent: {error}, retry available"));
            }
        }
        SendingState::Sent => {
            let verb = if msg.is_outgoing { "sent" } else { "received" };
            parts.push(format!("{verb} {}", relative_time(msg.date, now_unix)));
            // Delivery state comes last, after the text and the time.
            // Unigram instead announces "Unread" up front, before the
            // message itself (`MessageBubble.xaml.cs:402`), which puts
            // bookkeeping ahead of content on every unacknowledged message.
            if msg.is_outgoing && !msg.is_channel_post {
                parts.push(if facts.is_read_by_recipient {
                    "Seen".into()
                } else {
                    "Not seen".into()
                });
            }
        }
    }

    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// Draft-restored announcement (`accessibility-observations.md §6`).
pub fn draft_restored_announcement(draft: &Draft) -> String {
    format!("Draft: {}", trim_preview(&draft.text.text, 40))
}

/// Human date separator text ("Today", "Yesterday", "12 March 2026").
pub fn date_separator_label(day: i64, now_unix: i64) -> String {
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ => format_day(day),
    }
}

/// Human short time for a same-day timestamp, or a date otherwise.
pub fn relative_time(unix: i64, now_unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let day = tg_core::history::local_day(unix);
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => format!("at {}", format_clock(unix)),
        1 => format!("yesterday at {}", format_clock(unix)),
        _ => format_day(day),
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
        1 => "Yesterday".to_owned(),
        // Day 0 of the ordinal is 1 January 1970, a Thursday.
        2..=6 => WEEKDAYS[(day + 3).rem_euclid(7) as usize].to_owned(),
        _ => {
            let Some(local) = tg_core::localtime::local_time(unix) else {
                return String::new();
            };
            let this_year = tg_core::localtime::local_time(now_unix).map(|now| now.year);
            let month = MONTHS
                .get(local.month as usize - 1)
                .map_or("", |name| &name[..3]);
            if this_year == Some(local.year) {
                format!("{} {month}", local.day)
            } else {
                format!("{} {month} {}", local.day, local.year)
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
        format!("edited {}", format_clock(date))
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
            PreviewPrefix::Draft => "Draft:".to_owned(),
            PreviewPrefix::You => "You:".to_owned(),
            PreviewPrefix::Sender(name) => format!("{name}:"),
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
        return (Some(PreviewPrefix::Draft), draft.text.text.clone());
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

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn format_clock(unix: i64) -> String {
    let (h, m) = local_hm(unix);
    format!("{h:02}:{m:02}")
}

fn local_hm(unix: i64) -> (i64, i64) {
    tg_core::localtime::local_time(unix).map_or((0, 0), |local| (local.hour, local.minute))
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn format_day(day: i64) -> String {
    // Name the calendar date from the local day ordinal. Noon rather than
    // midnight, which a daylight-saving jump can move onto the day before.
    let Some(local) = tg_core::localtime::local_time(tg_core::localtime::midday_of(day)) else {
        return String::new();
    };
    let month = MONTHS.get(local.month as usize - 1).copied().unwrap_or("");
    format!("{} {} {}", local.day, month, local.year)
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
        LinkAction::Open(url) => {
            if label_reveals_target(&label, url) {
                label
            } else {
                format!("{label}, {}", link_host(url))
            }
        }
        LinkAction::Mention(username) => format!("{username}, open chat"),
        LinkAction::MentionUser(_) => format!("{label}, open chat"),
        LinkAction::Email(address) => format!("{address}, write mail"),
        LinkAction::Phone(number) => format!("{number}, call"),
        LinkAction::Command(command) => format!("{command}, send command"),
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
                format!("{text}, opens {}", link_host(url))
            }
        }
        ButtonAction::Copy(_) => format!("{text}, copies text"),
        ButtonAction::User(_) => format!("{text}, opens a chat"),
        ButtonAction::Buy => format!("{text}, opens secure checkout"),
        ButtonAction::Unsupported(_) => format!("{text}, not supported yet"),
        // A callback or a text button simply does what it says.
        ButtonAction::Callback(_) | ButtonAction::SendText(_) => text,
    }
}

/// Names the region that holds a message's buttons and links, and says how
/// it is worked — it is one Tab stop, and its rows are reached with the
/// arrows rather than by tabbing on.
pub fn bot_items_region_label() -> &'static str {
    "Buttons and links in focused message"
}

pub fn bot_items_region_description() -> &'static str {
    "Up and Down move between them, Enter activates. Shift Tab returns to the message."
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
    match matches {
        0 => "No matching people".to_owned(),
        1 => "1 person, Tab completes the mention".to_owned(),
        n => format!("{n} people, Up and Down to choose, Tab completes the mention"),
    }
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
    match matches {
        0 => "No matching commands".to_owned(),
        1 => "1 command, Tab completes it".to_owned(),
        n => format!("{n} commands, Up and Down to choose, Tab completes"),
    }
}

/// Spoken when a bot replaces its menu under the user — the case a
/// button-driven bot creates on every press.
///
/// Focus is already inside the menu, so the screen reader has no event of its
/// own to report: the rows changed, not the focus. One utterance carries that
/// the menu changed, how big it is now, and what is under the cursor.
pub fn menu_updated_announcement(count: usize, focused: &str) -> String {
    format!("Menu updated, {}. {focused}", plural(count, "button"))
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
    let text = text.trim();
    if text.is_empty() {
        "Sent to the bot".to_owned()
    } else {
        text.to_owned()
    }
}

// -- Attaching ------------------------------------------------------------

/// Why the poll cannot be created yet. Spoken by the dialog's status line and
/// shown beside the Create button, so the same sentence covers both.
pub fn poll_problem_message(problem: PollProblem) -> &'static str {
    match problem {
        PollProblem::NoQuestion => "Enter a question before creating the poll",
        PollProblem::QuestionTooLong => "The question is too long",
        PollProblem::TooFewOptions => "Enter at least two answers",
        PollProblem::TooManyOptions => "That is more answers than Telegram allows",
        PollProblem::OptionTooLong => "One of the answers is too long",
        PollProblem::DuplicateOption => "Two answers are the same; make them different",
    }
}

/// Spoken once an attachment has been handed to TDLib. It says *sending*,
/// not *sent*: the upload has only started, and the message row's own
/// delivery state reports the rest.
pub fn attachment_sending(kind: &str, file_name: &str) -> String {
    if file_name.is_empty() {
        format!("Sending {kind}")
    } else {
        format!("Sending {kind}, {file_name}")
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
        return format!("Account {ordinal}, not signed in");
    }
    let name = record.name.trim();
    if name.is_empty() {
        // Authorized but `getMe` has not answered yet, or the account has no
        // name at all: the phone number is the only thing that identifies it.
        if record.phone.is_empty() {
            format!("Account {ordinal}")
        } else {
            format!("Account {ordinal}, {}", record.phone)
        }
    } else {
        name.to_owned()
    }
}

/// Spoken when the shell finishes switching accounts. Says the destination
/// rather than "switched", because the destination is the thing the user
/// cannot otherwise perceive.
pub fn account_switch_announcement(record: &AccountRecord, position: usize) -> String {
    format!("{}, chat list", account_menu_label(record, position))
}

/// Spoken when an account is signed out — including from another device,
/// which is the case that has no other signal at all.
///
/// Names the account, because with more than one configured the question the
/// user has is *which*, and says the database is gone because that is not
/// recoverable and nothing else will mention it.
pub fn account_signed_out_announcement(record: &AccountRecord) -> String {
    let who = trimmed_or(&record.name, trimmed_or(&record.phone, "This account"));
    format!("{who} was signed out. Its messages on this device have been deleted.")
}

/// Said after [`account_signed_out_announcement`] when that deletion could
/// not be carried out, so the sentence the user heard is not left standing.
pub fn account_files_kept_announcement(record: &AccountRecord) -> String {
    let who = trimmed_or(&record.name, trimmed_or(&record.phone, "This account"));
    format!(
        "The messages and files of {who} could not be removed from this device, \
         and are still there."
    )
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
        tg_core::types::StorageProtection::Unknown => "Checking…".to_owned(),
        tg_core::types::StorageProtection::Encrypted => {
            "Encrypted with a key kept in your password store".to_owned()
        }
        tg_core::types::StorageProtection::Unencrypted(reason) => {
            format!("Not encrypted: {reason}")
        }
    }
}

/// Spoken once when the message database could not be encrypted. Urgent,
/// because it changes what losing the device costs and nothing else says so.
pub fn storage_unprotected_announcement(reason: &str) -> String {
    format!(
        "Your messages are stored on this device without encryption, because {reason}. \
         Anyone who can read the files can use this account. \
         Settings, Privacy and security says the same."
    )
}

/// The sign-in steps' Change phone number button: which number this sign-in
/// is for, so a typo is heard before a code is waited for in vain.
pub fn change_phone_number_description(number: &str) -> String {
    let number = number.trim();
    if number.is_empty() {
        "Goes back to the phone number, to sign in with a different one".to_owned()
    } else {
        format!("Signing in with {number}. Goes back to the phone number to change it")
    }
}

/// Why this account's message database cannot be opened — the sign-in
/// screen's message in place of "Connecting to Telegram…", spoken once and
/// carried by its Try again button. Each refusal names its own cause.
pub fn database_refusal(refusal: &tg_core::types::DatabaseRefusal) -> String {
    use tg_core::keystore::StoreProblem;
    use tg_core::types::DatabaseRefusal;
    let cause = match refusal {
        DatabaseRefusal::KeyMissing => {
            "it is encrypted, and its key is no longer in your password store"
        }
        DatabaseRefusal::KeyWrong => "the key in your password store does not unlock it",
        DatabaseRefusal::KeyUnreadable(StoreProblem::Missing) => {
            "its key is kept in a password store, and none is running on this system. Start one, \
             such as GNOME Keyring or KWallet, then try again"
        }
        DatabaseRefusal::KeyUnreadable(StoreProblem::Locked) => {
            "its key is in your password store, which is locked. Unlock it, then try again"
        }
        DatabaseRefusal::KeyUnreadable(StoreProblem::Unreadable) => {
            "its key could not be read from your password store. Try again"
        }
        DatabaseRefusal::Failed(error) => {
            return format!("This account's message database cannot be opened: {error}")
        }
    };
    format!("This account's message database cannot be opened: {cause}")
}

/// What setting the database aside does, said before it is done.
pub fn database_set_aside_description() -> &'static str {
    "Keeps the old database folder under a new name and starts this account over. After you \
     sign in, your chats come back from Telegram; secret chats and downloaded files stay in the \
     old folder"
}

/// Said once the database has been set aside.
pub fn database_set_aside_done(kept: &str) -> String {
    format!("The old database is kept in {kept}. Sign in to start this account again")
}

/// Said when it could not be, and nothing moved.
pub fn database_set_aside_failed(reason: &str) -> String {
    format!("The database could not be set aside: {reason}. Nothing was changed")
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
            format!("Open {file_name}?")
        }
        tg_core::launch::FileRisk::LocalWebPage => format!("Open {file_name} in your browser?"),
    }
}

/// The body of that question: what will happen, in one sentence.
pub fn open_risky_file_detail(risk: tg_core::launch::FileRisk) -> String {
    match risk {
        tg_core::launch::FileRisk::Executable => {
            "This kind of file is run by the system rather than read. Only open it if you \
             know who sent it and what it does."
                .to_owned()
        }
        tg_core::launch::FileRisk::LocalWebPage => {
            "A web page opened from this device can read files on it and can tell the sender \
             that you opened it."
                .to_owned()
        }
    }
}

/// Said when a risky file is opened somewhere no question can be asked. It
/// refuses rather than warns, and says the way to get at the file anyway.
pub fn open_risky_file_refusal(file_name: &str) -> String {
    format!(
        "{file_name} was not opened: this kind of file is run by the system. \
         Use Save to put it somewhere you choose first."
    )
}

/// The question asked before a URI with a scheme this client does not vouch
/// for reaches the desktop. The whole URI is spoken, because the label the
/// user activated may say nothing about where it goes.
pub fn open_uri_question(uri: &str) -> String {
    format!("Open {uri}?")
}

/// The body of that question.
pub fn open_uri_detail(uri: &str) -> String {
    let scheme = uri.split_once(':').map(|(s, _)| s).unwrap_or(uri);
    format!(
        "This is not a web address. It opens with whatever application handles \
         {scheme} links on this system."
    )
}

/// Shown and spoken when the account cap stops another sign-in.
pub fn accounts_full_message(max_accounts: usize) -> String {
    format!(
        "This is the limit of {max_accounts} accounts. Log out of one from its Settings tab before adding another."
    )
}

/// The Cancel control on the sign-in screen of an account being added: it
/// names the account it would return to, so the way out is unambiguous.
pub fn cancel_new_account_label(returning_to: &AccountRecord, position: usize) -> String {
    format!(
        "Cancel and return to {}",
        account_menu_label(returning_to, position)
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
        VideoChatEntry::Start { is_channel: true } => "Start live stream".to_owned(),
        VideoChatEntry::Start { is_channel: false } => "Start video chat".to_owned(),
        VideoChatEntry::Join {
            participant_count, ..
        } => match participant_count {
            0 => "Join video chat".to_owned(),
            count => format!("Join video chat, {}", participant_phrase(*count)),
        },
        VideoChatEntry::Scheduled {
            start_date,
            can_start,
            notification_enabled,
            ..
        } => {
            let when = relative_time(*start_date, now_unix);
            if *can_start {
                format!("Video chat scheduled for {when}, start it now")
            } else if *notification_enabled {
                format!("Video chat scheduled for {when}, you will be notified")
            } else {
                format!("Video chat scheduled for {when}, get notified")
            }
        }
        VideoChatEntry::Return { .. } => "Return to video chat".to_owned(),
    })
}

/// "3 participants", with the singular TDLib's count needs.
pub fn participant_phrase(count: i64) -> String {
    plural(count, "participant")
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
        parts.push("Connecting".to_owned());
    }
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    parts.push(participant_phrase(participant_count));
    match speaking {
        [] => {}
        [one] => parts.push(format!("{one} is speaking")),
        many => parts.push(format!("{} are speaking", many.join(", "))),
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
        format!("{name}, you")
    } else {
        name.to_owned()
    }];
    if participant.is_speaking {
        parts.push("speaking".to_owned());
    } else if participant.is_muted_for_all_users && !participant.can_unmute_self {
        parts.push("muted by admin".to_owned());
    } else if participant.is_muted_for_all_users {
        parts.push("muted".to_owned());
    } else {
        parts.push("listening".to_owned());
    }
    if participant.is_hand_raised {
        parts.push("hand raised".to_owned());
    }
    if !participant.bio.is_empty() {
        parts.push(participant.bio.clone());
    }
    parts.join(", ")
}

/// The mute button's label. It names what pressing it does, except where it
/// cannot do anything — a user an administrator has silenced is told so, and
/// the button raises a hand instead.
pub fn self_mute_label(state: SelfMuteState) -> &'static str {
    match state {
        SelfMuteState::Unmuted => "Mute",
        SelfMuteState::Muted => "Unmute",
        SelfMuteState::MutedByAdmin { hand_raised: false } => "Muted by admin, ask to speak",
        SelfMuteState::MutedByAdmin { hand_raised: true } => "Muted by admin, hand raised",
    }
}

/// Spoken when the microphone state changes. This is `Class::Info`: the user
/// has no other way to tell whether they are live.
pub fn self_mute_announcement(state: SelfMuteState) -> &'static str {
    match state {
        SelfMuteState::Unmuted => "Microphone on",
        SelfMuteState::Muted => "Microphone off",
        SelfMuteState::MutedByAdmin { hand_raised: false } => "Muted by an administrator",
        SelfMuteState::MutedByAdmin { hand_raised: true } => "Hand raised",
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
pub fn call_control_failed(control: CallControl) -> &'static str {
    match control {
        CallControl::Mute => "The microphone could not be changed. The call is still connected",
        CallControl::Devices => {
            "The call could not switch audio device. The call is still connected"
        }
        CallControl::Signaling => "A call connection message was not delivered",
        CallControl::StartScreenShare => {
            "The screen could not be shared. The call is still connected"
        }
        // The one control failure here that is not merely something that did
        // not happen: the screen may still be going out, and the user cannot
        // see that it is. Leaving the call is the certain way out, so say so.
        CallControl::StopScreenShare => {
            "Screen sharing may not have stopped. Your screen could still be shared; \
             leave the call to be certain"
        }
    }
}

/// The screen-sharing button's label, which is also its accessible name: the
/// one control here says two different things, so the label has to carry which.
pub fn screen_share_label(sharing: bool) -> &'static str {
    if sharing {
        "Stop sharing screen"
    } else {
        "Share screen"
    }
}

/// Spoken when a screen share starts or stops.
///
/// `Class::Urgent` in both directions, and deliberately: a screen going out to
/// other people is the one state in this window with a consequence outside it,
/// and the user cannot see that it is happening. The stop is just as urgent as
/// the start, because "it stopped" is what confirms the screen is private
/// again.
pub fn screen_share_announcement(sharing: bool) -> &'static str {
    if sharing {
        "Sharing your screen with the call"
    } else {
        "Screen sharing stopped. Your screen is no longer shared"
    }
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
        ParticipantAction::MuteForAll => format!("Mute {name} for everyone"),
        ParticipantAction::AllowToUnmute => format!("Allow {name} to speak"),
        ParticipantAction::LowerHand => format!("Lower {name}'s hand"),
        ParticipantAction::RaiseHand => "Raise hand to speak".to_owned(),
    }
}

/// Why Ctrl+M did nothing to the participant under the cursor.
pub fn participant_mute_refused(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return "You cannot change this participant's microphone".to_owned();
    }
    format!("You cannot change {name}'s microphone")
}

/// What Ctrl+M or the participant menu just did, named after the person so a
/// mistaken row is heard immediately.
pub fn participant_mute_result(name: &str, muted: bool) -> String {
    let name = name.trim();
    match (name.is_empty(), muted) {
        (true, true) => "Muted for everyone".to_owned(),
        (true, false) => "Allowed to speak".to_owned(),
        (false, true) => format!("Muted {name} for everyone"),
        (false, false) => format!("Allowed {name} to speak"),
    }
}

/// One participant's microphone changed while a video chat is running.
pub fn participant_mute_change(name: &str, muted: bool) -> String {
    let name = name.trim();
    let who = if name.is_empty() {
        "A participant"
    } else {
        name
    };
    if muted {
        format!("{who} muted")
    } else {
        format!("{who} unmuted")
    }
}

/// Spoken when the call ends, so the reason is never left to be inferred from
/// a window closing.
pub fn group_call_ended_announcement(reason: GroupCallEnd) -> &'static str {
    match reason {
        GroupCallEnd::Left => "You left the video chat",
        GroupCallEnd::EndedForEveryone => "The video chat ended",
        GroupCallEnd::Disconnected => "Disconnected from the video chat",
    }
}

// -- Calls: the encryption emoji ----------------------------------------

/// The four emoji TDLib derives from a call's key (`callStateReady.emojis`),
/// spaced so a screen reader announces them one at a time.
///
/// Telegram's own check: if the same four appear on the other person's
/// screen, nobody is between you. Unigram shows them run together as one
/// glyph string (`VoipPage.Emoji.Content`); run together they are read as a
/// single unpronounceable token, so they are separated here. The same string
/// is what the copy button puts on the clipboard.
pub fn call_encryption_emoji_text(emojis: &[String]) -> String {
    emojis
        .iter()
        .map(|emoji| emoji.trim())
        .filter(|emoji| !emoji.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the emoji are for, named after Unigram's `CallEmojiKeyTooltip`.
pub fn call_encryption_description(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return "This call is end-to-end encrypted. If these emoji are the same \
                on the other person's screen, the call is secure."
            .to_owned();
    }
    format!(
        "This call is end-to-end encrypted. If these emoji are the same on \
         {name}'s screen, the call is secure."
    )
}

/// Spoken once the key is known, so the check is offered rather than hidden
/// behind a control the user has to go looking for.
pub fn call_encryption_announcement(emojis: &[String]) -> String {
    let text = call_encryption_emoji_text(emojis);
    if text.is_empty() {
        return String::new();
    }
    format!("Encryption key: {text}")
}

/// What the other person just did to one of their streams.
///
/// Only the microphone and camera are phrased: a screen share is not a thing
/// this client sends or renders, so announcing one would name a capability
/// that is not there.
pub fn remote_media_announcement(name: &str, change: RemoteMediaChange) -> Option<String> {
    let name = name.trim();
    let who = if name.is_empty() {
        "The other person"
    } else {
        name
    };
    match (change.stream, change.state) {
        (RemoteStream::Microphone, RemoteStreamState::Active) => {
            Some(format!("{who} unmuted their microphone"))
        }
        (RemoteStream::Microphone, _) => Some(format!("{who} muted their microphone")),
        (RemoteStream::Camera, RemoteStreamState::Active) => {
            Some(format!("{who} turned their camera on"))
        }
        (RemoteStream::Camera, RemoteStreamState::Paused) => {
            Some(format!("{who} paused their camera"))
        }
        (RemoteStream::Camera, RemoteStreamState::Inactive) => {
            Some(format!("{who} turned their camera off"))
        }
        (RemoteStream::Screen, _) => None,
    }
}

/// The line in the call window that says what the other side is sending.
/// Empty while nothing has been reported, so the window shows no claim it
/// cannot back up.
pub fn remote_media_status(microphone_muted: bool, camera_on: Option<bool>) -> String {
    let mut parts = vec![if microphone_muted {
        "Their microphone is off".to_owned()
    } else {
        "Their microphone is on".to_owned()
    }];
    match camera_on {
        Some(true) => parts.push("camera on".to_owned()),
        Some(false) => parts.push("camera off".to_owned()),
        None => {}
    }
    parts.join(", ")
}

// -- Creating and editing groups and channels ---------------------------

/// The window title of the create flow.
pub fn new_chat_title(kind: NewChatKind) -> &'static str {
    match kind {
        NewChatKind::Group => "New Group",
        NewChatKind::Channel => "New Channel",
    }
}

/// What the name field is called. Telegram names it after the thing being
/// created, and so does the accessible name.
pub fn chat_name_label(is_channel: bool) -> &'static str {
    if is_channel {
        "Channel name"
    } else {
        "Group name"
    }
}

pub fn chat_created_announcement(kind: NewChatKind, title: &str) -> String {
    match kind {
        NewChatKind::Group => format!("Group {title} created"),
        NewChatKind::Channel => format!("Channel {title} created"),
    }
}

/// Unigram's `CreateGroupError`, named for the people it happened to. A
/// silent omission would leave the user believing they invited someone.
pub fn failed_to_add_members_message(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(
        "{} could not be added because of their privacy settings",
        names.join(", ")
    )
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
    let noun = if is_channel { "subscriber" } else { "member" };
    let place = if is_channel { "channel" } else { "group" };
    let mut sentences = vec![match added {
        0 => "Nobody was added".to_owned(),
        1 => format!("1 {noun} added"),
        n => format!("{n} {noun}s added"),
    }];
    let mut causes: Vec<(String, Vec<&str>)> = Vec::new();
    for (name, refusal) in refused {
        let cause = match refusal {
            Refusal::Privacy => "could not be added because of their privacy settings".to_owned(),
            Refusal::NotMutualContact => {
                format!("left this {place}, and only a mutual contact can add them back")
            }
            Refusal::YouBlockedThem => "could not be added because you blocked them".to_owned(),
            Refusal::Removed => {
                format!("were removed from this {place}; take them off the removed list first")
            }
            Refusal::ChatFull => format!("could not be added because this {place} is full"),
            Refusal::Limited => {
                "could not be added: Telegram is limiting invitations from this account for now"
                    .to_owned()
            }
            Refusal::NotAllowed => format!("cannot be added to this {place}"),
            Refusal::Other(detail) => format!("could not be added: {detail}"),
        };
        match causes.iter_mut().find(|(known, _)| *known == cause) {
            Some((_, names)) => names.push(name),
            None => causes.push((cause, vec![name])),
        }
    }
    for (cause, names) in causes {
        sentences.push(format!("{} {cause}", names.join(", ")));
    }
    sentences.join(". ")
}

/// The edit window's title.
pub fn chat_edit_title(is_channel: bool) -> &'static str {
    if is_channel {
        "Edit channel"
    } else {
        "Edit group"
    }
}

/// The row that opens the public/private page, and the badge Unigram puts on
/// it — which is the whole answer, so it belongs in the name.
pub fn chat_type_row_label(is_channel: bool, is_public: bool) -> String {
    let subject = if is_channel {
        "Channel type"
    } else {
        "Group type"
    };
    let value = if is_public { "Public" } else { "Private" };
    format!("{subject}: {value}")
}

/// What choosing public or private means, from Unigram's `ChannelPublicInfo`,
/// `ChannelPrivateInfo`, `MegaPublicInfo` and `MegaPrivateInfo`.
pub fn chat_type_description(is_channel: bool, is_public: bool) -> &'static str {
    match (is_channel, is_public) {
        (true, true) => "Public channels can be found in search, and anyone can join them.",
        (true, false) => "Private channels can only be joined through an invite link.",
        (false, true) => {
            "Public groups can be found in search, their history is available to everyone, \
             and anyone can join."
        }
        (false, false) => {
            "Private groups can only be joined by invitation or through an invite link."
        }
    }
}

pub fn history_visibility_label(visible: bool) -> &'static str {
    if visible {
        "Visible"
    } else {
        "Hidden"
    }
}

/// Unigram's `ChatHistoryVisibleInfo` / `ChatHistoryHiddenInfo`.
pub fn history_visibility_description(visible: bool) -> &'static str {
    if visible {
        "New members will see messages that were sent before they joined."
    } else {
        "New members will not see earlier messages."
    }
}

/// The row that opens the permissions page, carrying Unigram's "3/14" badge
/// as words.
pub fn permissions_row_label(granted: usize, total: usize) -> String {
    format!("Permissions: {granted} of {total} allowed")
}

/// One permission switch. These are Telegram's own names
/// (`UserRestrictionsSend` and its neighbours), kept verbatim so a user who
/// knows another Telegram client recognises them.
pub fn permission_label(flag: PermissionFlag) -> &'static str {
    match flag {
        PermissionFlag::SendBasicMessages => "Send Messages",
        PermissionFlag::SendPhotos => "Send Photos",
        PermissionFlag::SendVideos => "Send Videos",
        PermissionFlag::SendOtherMessages => "Send Stickers and GIFs",
        PermissionFlag::SendAudios => "Send Music",
        PermissionFlag::SendDocuments => "Send Files",
        PermissionFlag::SendVoiceNotes => "Send Voice Messages",
        PermissionFlag::SendVideoNotes => "Send Video Messages",
        PermissionFlag::SendPolls => "Send Polls",
        PermissionFlag::AddLinkPreviews => "Embed Links",
        PermissionFlag::ReactToMessages => "Send Reactions",
        PermissionFlag::InviteUsers => "Add Users",
        PermissionFlag::PinMessages => "Pin Messages",
        PermissionFlag::ChangeInfo => "Change Chat Info",
    }
}

/// Why the link the user typed cannot be used, checked before TDLib is asked.
pub fn username_problem_message(problem: UsernameProblem) -> &'static str {
    match problem {
        UsernameProblem::Empty => "Enter a link.",
        UsernameProblem::TooShort => "Links must have at least 5 characters.",
        UsernameProblem::TooLong => "A link cannot be longer than 32 characters.",
        UsernameProblem::StartsWithDigit => "A link cannot start with a number.",
        UsernameProblem::InvalidCharacter => {
            "A link may only contain letters, numbers and underscores."
        }
    }
}

/// What TDLib said about the link. The available case names the link back, so
/// the user hears which one was accepted.
pub fn username_availability_message(result: UsernameAvailability, username: &str) -> String {
    match result {
        UsernameAvailability::Available => format!("{username} is available."),
        UsernameAvailability::Occupied => "This link is already taken.".to_owned(),
        UsernameAvailability::Invalid => "This link is invalid.".to_owned(),
        UsernameAvailability::PublicChatsTooMany => {
            "You already have as many public groups and channels as this account allows.".to_owned()
        }
        UsernameAvailability::Purchasable => {
            "This link is not free; it can only be bought, which Lingram does not do.".to_owned()
        }
        UsernameAvailability::PublicGroupsUnavailable => {
            "This account cannot be a member of public groups, so it cannot give this chat a \
             public link. The link itself is fine."
                .to_owned()
        }
    }
}

/// Said when clearing the editable link will not actually make the chat
/// private, because another live link remains that this surface cannot touch
/// (a collectible username, typically).
pub fn other_active_usernames_warning(names: &[&str]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(
        "This chat also stays reachable at {}, which Lingram cannot remove, so it will \
         not become private.",
        names.join(", ")
    )
}

pub fn delete_chat_label(is_channel: bool) -> &'static str {
    if is_channel {
        "Delete Channel"
    } else {
        "Delete Group"
    }
}

/// The question asked before a chat is deleted for everyone. It names both
/// what goes and who it goes for, because neither can be undone.
pub fn delete_chat_confirmation(is_channel: bool, title: &str) -> String {
    if is_channel {
        format!(
            "Delete the channel {title}? Every subscriber is removed and all messages are \
             deleted. This cannot be undone."
        )
    } else {
        format!(
            "Delete the group {title}? Every member is removed and all messages are deleted. \
             This cannot be undone."
        )
    }
}

/// Said after the edit surface finishes, naming how much of it landed. An
/// edit is several requests, and "saved" alone would hide a partial write.
pub fn chat_edit_saved_announcement(applied: usize) -> String {
    match applied {
        0 => "Nothing was changed".to_owned(),
        n => format!("{} saved", plural(n, "change")),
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

    #[test]
    fn stopping_a_screen_share_says_the_screen_is_private_again() {
        // "Stopped" alone leaves the question the user actually has open.
        let stopped = screen_share_announcement(false);
        assert!(stopped.contains("no longer shared"), "{stopped}");
        assert_ne!(stopped, screen_share_announcement(true));
        assert_ne!(screen_share_label(true), screen_share_label(false));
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
        for sentence in all {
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
    use tg_core::types::{ChatPosition, FormattedText, ReplyTo};

    #[test]
    fn emoji_categories_match_unigrams_eight_named_groups() {
        assert_eq!(EMOJI_CATEGORIES.len(), 8);
        assert_eq!(EMOJI_CATEGORIES[0].name, "Emoji & People");
        assert_eq!(EMOJI_CATEGORIES[7].name, "Flags");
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
            id,
            chat_id: 1,
            sender_user_id: Some(5),
            sender_chat_id: None,
            date: 1_700_000_000,
            edit_date: 0,
            is_outgoing: outgoing,
            is_channel_post: false,
            is_pinned: false,
            topic: None,
            reply_info: None,
            reply_to: None,
            sending_state: SendingState::Sent,
            content: MessageContent::Text(FormattedText::plain(text)),
            is_service: false,
            content_type: "messageText".into(),
            forward_origin: None,
            reactions: Vec::new(),
            reply_markup: Default::default(),
        }
    }

    fn chat(title: &str) -> Chat {
        Chat {
            id: 1,
            kind: ChatKind::Private { user_id: 5 },
            supergroup_id: 0,
            basic_group_id: 0,
            title: title.into(),
            photo: None,
            permissions: Default::default(),
            positions: Vec::<ChatPosition>::new(),
            last_message: Some(text_message(9, "hello there", false)),
            draft: None,
            unread_count: 0,
            unread_mention_count: 0,
            unread_reaction_count: 0,
            last_read_inbox_message_id: 0,
            last_read_outbox_message_id: 0,
            is_marked_as_unread: false,
            is_muted: false,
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

    const NOW: i64 = 1_700_000_000;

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
        assert!(WEEKDAYS.contains(&weekday.as_str()), "{weekday}");
        // Day 19675 is 14 November 2023, a Tuesday.
        let tuesday = tg_core::localtime::midday_of(19_675);
        let two_days_on = tg_core::localtime::midday_of(19_677);
        assert_eq!(chat_row_time(tuesday, two_days_on), "Tue");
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
        assert_eq!(comments_label(1), "1 comment");
        assert_eq!(comments_label(5), "5 comments");
        assert_eq!(comments_title(0), "Comments");
        assert_eq!(participant_phrase(1), "1 participant");
        assert_eq!(participant_phrase(9), "9 participants");
        assert_eq!(
            menu_updated_announcement(1, "Play"),
            "Menu updated, 1 button. Play"
        );
        assert_eq!(chat_edit_saved_announcement(1), "1 change saved");
        assert_eq!(chat_edit_saved_announcement(2), "2 changes saved");
        assert_eq!(chat_edit_saved_announcement(0), "Nothing was changed");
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
        assert_eq!(format_size(1), "1 bytes");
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
        use tg_core::playback::{playback_command, PlaybackCommand, PlaybackKey};
        let with_speed = player_button_description(true);
        assert!(with_speed.contains("Control and Shift with Left and Right change the speed"));
        assert!(!with_speed.contains("  "));
        assert_eq!(
            playback_command(PlaybackKey::Right, true, true, true),
            Some(PlaybackCommand::Speed(true))
        );
        assert!(matches!(
            playback_command(PlaybackKey::Right, false, true, true),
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
        let mut named = member("Cleo", ChatMemberStatus::Member, false);
        named.username = "cleo".into();
        assert_eq!(chat_member_label(&named), "Cleo, @cleo");
    }

    #[test]
    fn list_summaries_distinguish_a_partial_page_from_the_whole_list() {
        assert_eq!(chat_member_summary(20, 300, false), "20 of 300 members");
        assert_eq!(chat_member_summary(3, 3, true), "3 subscribers");
        assert_eq!(chat_member_summary(0, 0, false), "No members listed");
        assert_eq!(
            media_result_summary(MediaFilter::Photo, 10, 44),
            "10 of 44 photos"
        );
        assert_eq!(
            media_result_summary(MediaFilter::Audio, 0, 0),
            "No music in this chat"
        );
    }

    #[test]
    fn profile_rows_omit_private_empty_fields() {
        let profile = ChatProfile {
            title: "Alice".into(),
            kind: ChatKind::Private { user_id: 5 },
            user_kind: Some(UserKind::Regular),
            is_saved_messages: false,
            username: "alice".into(),
            phone_number: String::new(),
            about: "Hello".into(),
            presence: Some(UserPresence::Online),
            is_premium: true,
            member_count: None,
            invite_link: String::new(),
            message_auto_delete_time: 0,
            secret_chat: None,
            can_set_auto_delete: true,
            can_edit: false,
            can_get_members: false,
            can_block: true,
            is_blocked: false,
            can_report: false,
            can_read_event_log: false,
            supergroup_id: 0,
        };
        let rows = chat_profile_rows(&profile, NOW);
        let row = |name: &str| rows.iter().find(|row| row.name == name);
        assert_eq!(
            row("Username").map(|row| row.value.as_str()),
            Some("@alice")
        );
        assert_eq!(row("Status").map(|row| row.value.as_str()), Some("Online"));
        assert_eq!(
            row("Account").map(|row| row.value.as_str()),
            Some("Telegram Premium")
        );
        assert!(row("Phone").is_none());
    }

    #[test]
    fn the_identifiers_worth_passing_on_are_the_copyable_rows() {
        let profile = ChatProfile {
            title: "News".into(),
            kind: ChatKind::Supergroup { is_channel: true },
            user_kind: None,
            is_saved_messages: false,
            username: "@news".into(),
            phone_number: String::new(),
            about: "Daily".into(),
            presence: None,
            is_premium: false,
            member_count: Some(3),
            invite_link: "https://t.me/+abc".into(),
            message_auto_delete_time: 0,
            secret_chat: None,
            can_set_auto_delete: false,
            can_edit: false,
            can_get_members: true,
            can_block: false,
            is_blocked: false,
            can_report: false,
            can_read_event_log: false,
            supergroup_id: 0,
        };
        let rows = chat_profile_rows(&profile, NOW);
        let row = |name: &str| rows.iter().find(|row| row.name == name).expect(name);
        // A single leading sigil, whichever way TDLib gave it to us.
        assert_eq!(row("Username").copy.as_deref(), Some("@news"));
        assert_eq!(
            row("Invite link").copy.as_deref(),
            Some("https://t.me/+abc")
        );
        assert_eq!(row("About").copy.as_deref(), Some("Daily"));
        // Counts and types are facts, not identifiers: nothing to copy.
        assert!(row("Subscribers").copy.is_none());
        assert!(row("Type").copy.is_none());
        assert_eq!(
            row("Username").narration(),
            "Username, @news, press Enter to copy"
        );
        assert_eq!(row("Type").narration(), "Type, Channel");
        assert_eq!(profile_row_copied(row("Username")), "Username copied");
    }

    #[test]
    fn chat_row_basic_order() {
        let mut c = chat("Alice");
        c.unread_count = 5;
        c.is_muted = true;
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        let name_pos = label.find("Alice").unwrap();
        let unread_pos = label.find("5 new messages").unwrap();
        let muted_pos = label.find("Notifications muted").unwrap();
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
        };
        let label = message_row_label(&m, &facts, NOW);
        let reply_pos = label.find("Replying to Alice: the question").unwrap();
        let content_pos = label.find("the answer").unwrap();
        assert!(reply_pos < content_pos);
        assert!(label.ends_with("Seen"));
    }

    /// Delivery state must never precede the message text.
    #[test]
    fn delivery_state_comes_after_content_and_time() {
        let m = text_message(10, "sent this", true);
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        let content = label.find("sent this").unwrap();
        let time = label.find("sent at").unwrap();
        let state = label.find("Not seen").unwrap();
        assert!(content < time && time < state, "{label}");
        assert!(label.ends_with("Not seen"));

        let facts = MessageRowFacts {
            is_read_by_recipient: true,
            ..Default::default()
        };
        let label = message_row_label(&m, &facts, NOW);
        assert!(label.ends_with("Seen"));
        assert!(!label.contains("Not seen"));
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

    #[test]
    fn message_row_failed_state() {
        let mut m = text_message(10, "oops", true);
        m.sending_state = SendingState::Failed {
            error: "Network unavailable".into(),
            can_retry: true,
        };
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        assert!(label.contains("Not sent: Network unavailable, retry available"));
    }

    #[test]
    fn pending_and_failed_states_replace_the_delivery_state() {
        let mut m = text_message(10, "sent this", true);
        m.sending_state = SendingState::Pending;
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        assert!(label.ends_with("Sending…"));
        assert!(!label.contains("seen"));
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
        let pinned = label.find("Pinned").unwrap();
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

    #[test]
    fn region_labels_count_what_they_contain() {
        assert!(command_popup_announcement(0).contains("No matching"));
        assert!(command_popup_announcement(4).contains("4 commands"));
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
        assert!(menu_updated_announcement(1, "Back").contains("1 button"));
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

    /// A callback button with no payload would be rejected by the server, so
    /// it is refused at parse time and says so rather than failing on press.
    #[test]
    fn a_callback_button_without_data_is_marked_unsupported() {
        let button = MenuButton {
            text: "Broken".into(),
            action: ButtonAction::Unsupported("inlineKeyboardButtonTypeCallback".into()),
        };
        assert!(menu_button_label(&button).contains("not supported"));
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
            title: String::new(),
            kind: ChatKind::Private { user_id: 5 },
            user_kind: Some(UserKind::Deleted),
            is_saved_messages: false,
            username: String::new(),
            phone_number: String::new(),
            about: String::new(),
            presence: None,
            is_premium: false,
            member_count: None,
            invite_link: String::new(),
            message_auto_delete_time: 0,
            secret_chat: None,
            can_set_auto_delete: false,
            can_edit: false,
            can_get_members: false,
            can_block: true,
            is_blocked: false,
            can_report: false,
            can_read_event_log: false,
            supergroup_id: 0,
        };
        assert_eq!(profile_display_title(&profile), "Deleted account");
        profile.title = "  Alice  ".to_owned();
        assert_eq!(profile_display_title(&profile), "Alice");
        profile.title = String::new();
        profile.kind = ChatKind::Supergroup { is_channel: false };
        assert_eq!(profile_display_title(&profile), "Unnamed chat");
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
}

// ---------------------------------------------------------------------------
// Moderation
// ---------------------------------------------------------------------------

/// The name of one administrator right, as the check box says it.
///
/// `is_channel` changes two of them, as it does in Unigram: a channel's
/// information is "channel info", and adding users through a link is a
/// different sentence from adding them directly.
pub fn admin_right_label(right: AdminRight, is_channel: bool, invites_are_public: bool) -> String {
    match right {
        AdminRight::ChangeInfo if is_channel => "Change channel info".to_owned(),
        AdminRight::ChangeInfo => "Change group info".to_owned(),
        AdminRight::PostMessages => "Post messages".to_owned(),
        AdminRight::EditMessages => "Edit messages of others".to_owned(),
        AdminRight::DeleteMessages => "Delete messages of others".to_owned(),
        AdminRight::ManageDirectMessages => "Manage direct messages".to_owned(),
        // Unigram switches this label on the chat's own permissions: where
        // everybody may already invite, an administrator's right is only the
        // one to invite by link.
        AdminRight::InviteUsers if invites_are_public => "Add users via link".to_owned(),
        AdminRight::InviteUsers => "Add users".to_owned(),
        AdminRight::PinMessages => "Pin messages".to_owned(),
        AdminRight::ManageTags => "Manage tags".to_owned(),
        AdminRight::ManageTopics => "Manage topics".to_owned(),
        AdminRight::RestrictMembers => "Ban users".to_owned(),
        AdminRight::PromoteMembers => "Add new administrators".to_owned(),
        AdminRight::ManageVideoChats => "Manage video chats".to_owned(),
        AdminRight::PostStories => "Post stories".to_owned(),
        AdminRight::EditStories => "Edit stories of others".to_owned(),
        AdminRight::DeleteStories => "Delete stories of others".to_owned(),
        AdminRight::IsAnonymous => "Remain anonymous".to_owned(),
    }
}

/// The sentence under the rights list, saying what this account may and may
/// not change here.
pub fn admin_rights_footer(can_edit: bool) -> &'static str {
    if can_edit {
        "An administrator can only be given rights this account holds itself."
    } else {
        "This administrator was appointed by someone else, so their rights \
         cannot be changed from here."
    }
}

/// How long a restriction or a removal lasts.
pub fn restriction_duration_label(duration: RestrictionDuration) -> &'static str {
    match duration {
        RestrictionDuration::Unchanged => "Leave unchanged",
        RestrictionDuration::Hour => "1 hour",
        RestrictionDuration::Day => "1 day",
        RestrictionDuration::Week => "1 week",
        RestrictionDuration::Month => "1 month",
        RestrictionDuration::Forever => "Forever",
    }
}

/// The name of one member list.
pub fn member_filter_label(filter: MemberFilter, is_channel: bool) -> &'static str {
    match filter {
        MemberFilter::Recent if is_channel => "Subscribers",
        MemberFilter::Recent => "Members",
        MemberFilter::Administrators => "Administrators",
        MemberFilter::Restricted => "Restricted",
        MemberFilter::Banned => "Removed",
    }
}

/// The heading of the question asked before removing somebody.
pub fn member_removal_heading(name: &str, is_channel: bool) -> String {
    if is_channel {
        format!("Remove {name} from the channel?")
    } else {
        format!("Remove {name} from the group?")
    }
}

/// Its body. Both halves of what a removal actually does are named, because
/// neither is visible afterwards: they leave, and they cannot come back on
/// their own.
pub fn member_removal_body(name: &str, is_channel: bool) -> String {
    let where_from = if is_channel { "channel" } else { "group" };
    format!(
        "{name} will be removed from the {where_from} and will not be able to \
         rejoin on their own. You can add them back from the Removed list."
    )
}

/// Said once the server has answered, naming the person: the list under the
/// cursor has already changed by then.
pub fn member_status_announcement(name: &str, status: &ChatMemberStatus) -> String {
    match status {
        ChatMemberStatus::Creator { .. } => format!("{name} is now the owner"),
        ChatMemberStatus::Administrator { .. } => format!("{name} is now an administrator"),
        ChatMemberStatus::Member => format!("{name} is now an ordinary member"),
        ChatMemberStatus::Restricted { .. } => format!("{name} restricted"),
        ChatMemberStatus::Left => format!("{name} removed"),
        ChatMemberStatus::Banned { .. } => format!("{name} removed"),
    }
}

/// The minimum interval between two members' messages.
pub fn slow_mode_label(seconds: i64) -> String {
    match seconds {
        0 => "Off".to_owned(),
        1 => "1 second".to_owned(),
        s if s < 60 => format!("{s} seconds"),
        60 => "1 minute".to_owned(),
        s if s < 3600 => format!("{} minutes", s / 60),
        3600 => "1 hour".to_owned(),
        s => format!("{} hours", s / 3600),
    }
}

/// What ownership transfer is not ready for, in the user's terms. Each of
/// TDLib's three refusals is something they can act on, so each says what to
/// do rather than only that it failed.
pub fn ownership_transfer_blocked(readiness: OwnershipTransferReadiness) -> String {
    match readiness {
        OwnershipTransferReadiness::Ready => String::new(),
        OwnershipTransferReadiness::PasswordNeeded => {
            "Handing a chat over needs two-step verification on this account. \
             Turn it on in Settings, Privacy and security, then try again."
                .to_owned()
        }
        OwnershipTransferReadiness::PasswordTooFresh { retry_after } => format!(
            "Two-step verification was changed too recently. Try again in {}.",
            approximate_wait(retry_after)
        ),
        OwnershipTransferReadiness::SessionTooFresh { retry_after } => format!(
            "This session signed in too recently. Try again in {}.",
            approximate_wait(retry_after)
        ),
    }
}

/// The question asked before a chat changes hands. It names everything that
/// is lost, because none of it can be taken back afterwards.
pub fn ownership_transfer_body(name: &str, chat_title: &str, is_channel: bool) -> String {
    let kind = if is_channel { "channel" } else { "group" };
    format!(
        "{name} will become the owner of {chat_title}. You will stay an \
         administrator of the {kind}, but you will not be able to take \
         ownership back, and only {name} will be able to delete it. This \
         cannot be undone."
    )
}

fn approximate_wait(seconds: i64) -> String {
    match seconds {
        s if s <= 0 => "a moment".to_owned(),
        s if s < 60 => format!("{s} seconds"),
        s if s < 3600 => format!("{} minutes", (s + 59) / 60),
        s if s < 86_400 => format!("{} hours", (s + 3599) / 3600),
        s => format!("{} days", (s + 86_399) / 86_400),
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
pub fn chat_event_sentence(event: &ChatEvent, actor: &str, subject: &str) -> String {
    let actor = if actor.trim().is_empty() {
        "Someone"
    } else {
        actor
    };
    let subject = if subject.trim().is_empty() {
        "someone"
    } else {
        subject
    };
    let preview = |message: &Message| {
        let summary = content_summary(&message.content);
        if summary.trim().is_empty() {
            String::new()
        } else {
            format!(": {summary}")
        }
    };
    let changed = |what: &str, old: &str, new: &str| match (old.trim(), new.trim()) {
        ("", "") => format!("{actor} changed the {what}"),
        ("", new) => format!("{actor} set the {what} to {new}"),
        (_, "") => format!("{actor} removed the {what}"),
        (_, new) => format!("{actor} changed the {what} to {new}"),
    };
    let toggled = |on: bool, when_on: &str, when_off: &str| {
        format!("{actor} {}", if on { when_on } else { when_off })
    };

    match &event.action {
        ChatEventAction::MessageEdited { new, .. } => {
            format!("{actor} edited a message{}", preview(new))
        }
        ChatEventAction::MessageDeleted { message, .. } => {
            format!("{actor} deleted a message{}", preview(message))
        }
        ChatEventAction::MessagePinned { message } => {
            format!("{actor} pinned a message{}", preview(message))
        }
        ChatEventAction::MessageUnpinned { message } => {
            format!("{actor} unpinned a message{}", preview(message))
        }
        ChatEventAction::PollStopped { message } => {
            format!("{actor} stopped a poll{}", preview(message))
        }
        ChatEventAction::MemberJoined => format!("{actor} joined"),
        ChatEventAction::MemberJoinedByInviteLink { link_name } => {
            format!("{actor} joined using the invite link {link_name}")
        }
        ChatEventAction::MemberJoinedByRequest { .. } => {
            format!("{actor} joined after {subject} approved the request")
        }
        ChatEventAction::MemberInvited { .. } => format!("{actor} added {subject}"),
        ChatEventAction::MemberLeft => format!("{actor} left"),
        ChatEventAction::MemberPromoted {
            old_status,
            new_status,
            ..
        } => member_rights_sentence(actor, subject, *old_status, *new_status),
        ChatEventAction::MemberRestricted {
            old_status,
            new_status,
            ..
        } => member_rights_sentence(actor, subject, *old_status, *new_status),
        ChatEventAction::MemberTagChanged { new_tag, .. } if new_tag.trim().is_empty() => {
            format!("{actor} removed {subject}'s tag")
        }
        ChatEventAction::MemberTagChanged { new_tag, .. } => {
            format!("{actor} changed {subject}'s tag to {new_tag}")
        }
        ChatEventAction::MemberSubscriptionExtended { .. } => {
            format!("{subject}'s subscription was extended")
        }
        ChatEventAction::TitleChanged { new_title, .. } => {
            format!("{actor} changed the title to {new_title}")
        }
        ChatEventAction::DescriptionChanged {
            old_description,
            new_description,
        } => changed("description", old_description, new_description),
        ChatEventAction::UsernameChanged {
            old_username,
            new_username,
        } => changed("link", old_username, new_username),
        ChatEventAction::ActiveUsernamesChanged { new_usernames, .. } => {
            if new_usernames.is_empty() {
                format!("{actor} removed the public links")
            } else {
                format!(
                    "{actor} changed the public links to {}",
                    new_usernames.join(", ")
                )
            }
        }
        ChatEventAction::PhotoChanged { removed } => {
            toggled(*removed, "removed the photo", "changed the photo")
        }
        ChatEventAction::PermissionsChanged { .. } => {
            format!("{actor} changed the default permissions")
        }
        ChatEventAction::MessageAutoDeleteTimeChanged { new_seconds, .. } => {
            if *new_seconds == 0 {
                format!("{actor} turned auto-delete off")
            } else {
                format!(
                    "{actor} set auto-delete to {}",
                    self_destruct_timer_label(*new_seconds)
                )
            }
        }
        ChatEventAction::SlowModeDelayChanged { new_seconds, .. } => {
            if *new_seconds == 0 {
                format!("{actor} turned slow mode off")
            } else {
                format!("{actor} set slow mode to {}", slow_mode_label(*new_seconds))
            }
        }
        ChatEventAction::LinkedChatChanged { new_chat_id, .. } => toggled(
            *new_chat_id == 0,
            "removed the linked chat",
            "changed the linked chat",
        ),
        ChatEventAction::StickerSetChanged { removed } => toggled(
            *removed,
            "removed the sticker set",
            "changed the sticker set",
        ),
        ChatEventAction::CustomEmojiStickerSetChanged { removed } => toggled(
            *removed,
            "removed the custom emoji set",
            "changed the custom emoji set",
        ),
        ChatEventAction::AvailableReactionsChanged => {
            format!("{actor} changed the available reactions")
        }
        ChatEventAction::BackgroundChanged => format!("{actor} changed the background"),
        ChatEventAction::EmojiStatusChanged => format!("{actor} changed the emoji status"),
        ChatEventAction::LocationChanged => format!("{actor} changed the location"),
        ChatEventAction::AccentColorChanged => format!("{actor} changed the accent colour"),
        ChatEventAction::ProfileAccentColorChanged => {
            format!("{actor} changed the profile colour")
        }
        ChatEventAction::HasProtectedContentToggled(on) => toggled(
            *on,
            "turned restricted saving on",
            "turned restricted saving off",
        ),
        ChatEventAction::InvitesToggled(on) => toggled(
            *on,
            "allowed members to add others",
            "stopped members adding others",
        ),
        ChatEventAction::IsAllHistoryAvailableToggled(on) => toggled(
            *on,
            "made the history visible to new members",
            "hid the history from new members",
        ),
        ChatEventAction::HasAggressiveAntiSpamEnabledToggled(on) => toggled(
            *on,
            "turned aggressive anti-spam on",
            "turned aggressive anti-spam off",
        ),
        ChatEventAction::SignMessagesToggled(on) => toggled(
            *on,
            "turned signed messages on",
            "turned signed messages off",
        ),
        ChatEventAction::ShowMessageSenderToggled(on) => toggled(
            *on,
            "started showing the author of each message",
            "stopped showing the author of each message",
        ),
        ChatEventAction::AutomaticTranslationToggled(on) => toggled(
            *on,
            "turned automatic translation on",
            "turned automatic translation off",
        ),
        ChatEventAction::InviteLinkEdited { link_name } => {
            format!("{actor} edited the invite link {link_name}")
        }
        ChatEventAction::InviteLinkRevoked { link_name } => {
            format!("{actor} revoked the invite link {link_name}")
        }
        ChatEventAction::InviteLinkDeleted { link_name } => {
            format!("{actor} deleted the invite link {link_name}")
        }
        ChatEventAction::VideoChatCreated => format!("{actor} started a video chat"),
        ChatEventAction::VideoChatEnded => format!("{actor} ended the video chat"),
        ChatEventAction::VideoChatMuteNewParticipantsToggled(on) => toggled(
            *on,
            "muted new video chat participants by default",
            "unmuted new video chat participants by default",
        ),
        ChatEventAction::VideoChatParticipantIsMutedToggled { is_muted: true, .. } => {
            format!("{actor} muted {subject} in the video chat")
        }
        ChatEventAction::VideoChatParticipantIsMutedToggled { .. } => {
            format!("{actor} unmuted {subject} in the video chat")
        }
        ChatEventAction::VideoChatParticipantVolumeLevelChanged { volume_level, .. } => {
            format!(
                "{actor} set {subject}'s video chat volume to {} per cent",
                volume_level / 10
            )
        }
        ChatEventAction::IsForumToggled(on) => {
            toggled(*on, "turned topics on", "turned topics off")
        }
        ChatEventAction::ForumTopicCreated { name } => {
            format!("{actor} created the topic {name}")
        }
        ChatEventAction::ForumTopicEdited { new_name, .. } => {
            format!("{actor} edited the topic {new_name}")
        }
        ChatEventAction::ForumTopicToggleIsClosed {
            name,
            is_closed: true,
        } => format!("{actor} closed the topic {name}"),
        ChatEventAction::ForumTopicToggleIsClosed { name, .. } => {
            format!("{actor} reopened the topic {name}")
        }
        ChatEventAction::ForumTopicToggleIsHidden {
            name,
            is_hidden: true,
        } => format!("{actor} hid the topic {name}"),
        ChatEventAction::ForumTopicToggleIsHidden { name, .. } => {
            format!("{actor} showed the topic {name}")
        }
        ChatEventAction::ForumTopicDeleted { name } => {
            format!("{actor} deleted the topic {name}")
        }
        ChatEventAction::ForumTopicPinned { name, pinned: true } => {
            format!("{actor} pinned the topic {name}")
        }
        ChatEventAction::ForumTopicPinned { name, .. } => {
            format!("{actor} unpinned the topic {name}")
        }
        // A newer TDLib's action. The log says something happened and who did
        // it rather than skipping the line, which would leave a gap the user
        // cannot even tell is there.
        ChatEventAction::Unsupported(_) => format!("{actor} changed something in this chat"),
    }
}

/// Promotions and restrictions both come as an old and a new status, and what
/// makes them readable is the *direction*: named as a promotion, a demotion,
/// a restriction or its removal rather than as two lists of rights.
fn member_rights_sentence(
    actor: &str,
    subject: &str,
    old_status: ChatMemberStatus,
    new_status: ChatMemberStatus,
) -> String {
    match (old_status, new_status) {
        (_, ChatMemberStatus::Banned { .. }) => format!("{actor} removed {subject}"),
        (ChatMemberStatus::Banned { .. }, _) => format!("{actor} added {subject} back"),
        (_, ChatMemberStatus::Restricted { .. }) => format!("{actor} restricted {subject}"),
        (ChatMemberStatus::Restricted { .. }, _) => {
            format!("{actor} lifted the restrictions on {subject}")
        }
        (old, ChatMemberStatus::Administrator { .. }) if !old.is_administrator() => {
            format!("{actor} promoted {subject} to administrator")
        }
        (ChatMemberStatus::Administrator { .. }, ChatMemberStatus::Administrator { .. }) => {
            format!("{actor} changed {subject}'s administrator rights")
        }
        (ChatMemberStatus::Administrator { .. }, _) => {
            format!("{actor} dismissed {subject} as administrator")
        }
        _ => format!("{actor} changed {subject}'s rights"),
    }
}

#[cfg(test)]
mod moderation_summary_tests {
    use super::*;
    use tg_core::types::{ChatAdministratorRights, ChatPermissions};

    fn event(action: ChatEventAction) -> ChatEvent {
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
            .contains("1 hours")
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
    let who = match sender_count {
        0 | 1 => sender.to_owned(),
        n => format!("{n} senders"),
    };
    (
        format!("Also delete everything else {who} posted here"),
        format!("Remove {who} from the group"),
        "Report as spam to Telegram".to_owned(),
    )
}

/// Said after a delete that carried moderator actions, naming each one that
/// was asked for. They are separate requests, so the sentence is built from
/// what actually succeeded rather than from what was ticked.
pub fn delete_extras_announcement(swept: bool, banned: bool, reported: bool) -> String {
    let mut done: Vec<&str> = Vec::new();
    if swept {
        done.push("their other messages deleted");
    }
    if banned {
        done.push("removed from the group");
    }
    if reported {
        done.push("reported as spam");
    }
    match done.len() {
        0 => String::new(),
        1 => format!("Also {}", done[0]),
        2 => format!("Also {} and {}", done[0], done[1]),
        _ => format!("Also {}, {} and {}", done[0], done[1], done[2]),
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
    // TDLib leaves the General topic's name to the client in some versions;
    // naming it here means the first row is never blank.
    let label = trimmed_or(
        &topic.info.name,
        if topic.info.is_general {
            "General"
        } else {
            "Untitled topic"
        },
    )
    .to_owned();

    let mut parts: Vec<String> = Vec::new();
    if topic.info.is_closed {
        parts.push("closed".to_owned());
    }
    if topic.is_pinned {
        parts.push("pinned".to_owned());
    }
    if topic.is_muted {
        parts.push("muted".to_owned());
    }
    if topic.unread_mention_count > 0 {
        parts.push(plural(topic.unread_mention_count, "mention"));
    }
    if topic.unread_reaction_count > 0 {
        parts.push(plural(topic.unread_reaction_count, "unread reaction"));
    }
    if topic.unread_poll_vote_count > 0 {
        parts.push(plural(topic.unread_poll_vote_count, "unread poll vote"));
    }
    if topic.unread_count > 0 {
        parts.push(format!("{} unread", topic.unread_count));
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

/// What the topic list says about itself once a page has loaded.
pub fn topic_list_summary(shown: usize, total: i64, searching: bool, truncated: bool) -> String {
    if shown == 0 {
        return if searching {
            "No topics match".to_owned()
        } else {
            "No topics yet".to_owned()
        };
    }
    let noun = if shown == 1 { "topic" } else { "topics" };
    let mut text = if !searching && total > shown as i64 {
        format!("{shown} of {total} topics")
    } else {
        format!("{shown} {noun}")
    };
    if truncated {
        text.push_str(". This is as far as the list goes");
    }
    text
}

/// Said once the server has answered, naming the topic: the list under the
/// cursor has already been rebuilt by then.
pub fn topic_action_announcement(name: &str, action: TopicAction) -> String {
    match action {
        TopicAction::Open => format!("{name} opened"),
        TopicAction::Edit => format!("{name} saved"),
        TopicAction::Pin => format!("{name} pinned"),
        TopicAction::Unpin => format!("{name} unpinned"),
        TopicAction::Close => format!("{name} closed"),
        TopicAction::Reopen => format!("{name} reopened"),
        TopicAction::Hide => format!("{name} hidden"),
        TopicAction::Unhide => format!("{name} shown"),
        TopicAction::Mute => format!("{name} muted"),
        TopicAction::Unmute => format!("{name} unmuted"),
        TopicAction::MarkRead => format!("{name} marked as read"),
        TopicAction::Delete => format!("{name} deleted"),
    }
}

/// The question asked before a topic is deleted. Deleting a topic deletes
/// every message in it, which is the part nobody can see from the row.
pub fn topic_delete_body(name: &str) -> String {
    format!(
        "{name} and every message in it will be deleted for everyone. \
         This cannot be undone."
    )
}

/// What is wrong with a topic name, in the user's terms. Shown in the
/// dialog's `Status` before the request, because TDLib's own rejection would
/// arrive after the dialog had closed.
pub fn topic_name_problem_text(problem: TopicNameProblem) -> String {
    match problem {
        TopicNameProblem::Empty => "A topic needs a name.".to_owned(),
        TopicNameProblem::TooLong => {
            format!("A topic name can be at most {MAX_TOPIC_NAME} characters.")
        }
    }
}

/// The name of one topic colour. Telegram gives them no names, so they are
/// named by what they look like — a colour with no name is a radio button
/// that cannot be chosen without sight.
pub fn topic_color_label(color: i64) -> &'static str {
    match color {
        0x6F_B9F0 => "Blue",
        0xFF_D67E => "Yellow",
        0xCB_86DB => "Purple",
        0x8E_EE98 => "Green",
        0xFF_93B2 => "Pink",
        0xFB_6F5F => "Red",
        _ => "Colour",
    }
}

#[cfg(test)]
mod topic_summary_tests {
    use super::*;
    use tg_core::types::{ForumTopicIcon, ForumTopicInfo};

    fn topic(name: &str) -> ForumTopic {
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
