//! Message actions: what a context menu may offer for a message or for a
//! multi-message selection.
//!
//! This is a pure decision layer, deliberately separated from the widget that
//! renders it — the same list drives the popup menu, the keyboard shortcuts,
//! and (later) AT-SPI actions on the row. The entries the server decides are
//! derived from `messageProperties`, never hardcoded.

use crate::call::CallChoices;
use crate::permissions::AttachRights;
use crate::shortcuts::{Chord, Command, Keymap};
use crate::types::{ChatListKey, MediaKind, MessageProperties, SendingState};
use tg_i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
    /// Read the article a link in the message leads to, in Lingram.
    InstantView,
    /// Forward the message to Saved Messages in one step.
    SaveToSavedMessages,
    /// Send a copy of the message to this same conversation.
    SendAgain,
    /// The message's identifier, exact times and counters, in a window.
    Details,
    /// Every message from this message's sender in the conversation.
    SearchFromSender,
    Reply,
    Edit,
    React,
    /// Open the discussion attached to a channel post.
    OpenComments,
    /// Jump to the message this one replies to.
    ShowOriginal,
    Pin,
    Unpin,
    Forward,
    Delete,
    /// Enter selection mode with this message selected.
    Select,
    Copy,
    CopyLink,
    /// Open the attached photo/video/voice note in the viewer.
    OpenMedia(MediaKind),
    /// Open the poll's accessible option list and voting controls.
    OpenPoll,
    SaveMedia,
    /// Retry a failed send.
    Retry,
    /// Report this message to Telegram's moderators. Gated on
    /// `messageProperties.can_report_chat` *and* the chat's own
    /// `can_be_reported` (`report::can_report_message`).
    Report,
    /// Open the conversation with the person a contact card names.
    OpenContactChat,
    /// Save the person a contact card names in this account's contacts.
    AddContact,
    /// Copy the phone number a contact card carries.
    CopyPhoneNumber,
}

/// What a contact card in a message allows (`messageContact`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContactCard {
    /// The card names a Telegram account (`contact.user_id` is not 0).
    pub on_telegram: bool,
    /// That account can be added: it is a person, not this account, and not
    /// a contact already (`contacts::can_add`).
    pub can_add: bool,
    /// The card carries a phone number.
    pub has_phone: bool,
}

/// What the Attach menu offers. Named for what the user is doing, not for
/// the TDLib content type: "File" rather than "Document", because the file
/// manager the entry opens says "file" too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachAction {
    Photo,
    File,
    Poll,
    Contact,
    /// A location typed as coordinates.
    Location,
}

impl AttachAction {
    /// Stable name used as the `GAction` name and in tests.
    pub fn id(self) -> &'static str {
        match self {
            AttachAction::Photo => "attach-photo",
            AttachAction::File => "attach-file",
            AttachAction::Poll => "attach-poll",
            AttachAction::Contact => "attach-contact",
            AttachAction::Location => "attach-location",
        }
    }

    /// The ellipsis is load-bearing: every one of these opens something else
    /// before anything is sent.
    pub fn label(self) -> String {
        match self {
            AttachAction::Photo => t!("core-attach-photo"),
            AttachAction::File => t!("core-attach-file"),
            AttachAction::Poll => t!("core-attach-poll"),
            AttachAction::Contact => t!("core-attach-contact"),
            AttachAction::Location => t!("core-attach-location"),
        }
    }
}

/// The Attach menu for a chat, in a fixed order: photo, then file, then
/// poll.
///
/// The separator marks the change of kind: everything above it attaches a
/// file that already exists, below it composes something new.
pub fn attach_menu(rights: AttachRights) -> Vec<MenuEntry<AttachAction>> {
    let mut items = Vec::new();
    if rights.photo {
        items.push(MenuEntry::Item(AttachAction::Photo));
    }
    if rights.document {
        items.push(MenuEntry::Item(AttachAction::File));
    }
    // Below the separator, what is composed here rather than chosen from
    // the disk.
    let composed: Vec<AttachAction> = [
        (rights.poll, AttachAction::Poll),
        (rights.contact, AttachAction::Contact),
        // Locations are basic messages, as contacts are.
        (rights.contact, AttachAction::Location),
    ]
    .into_iter()
    .filter_map(|(allowed, action)| allowed.then_some(action))
    .collect();
    if !composed.is_empty() && !items.is_empty() {
        items.push(MenuEntry::Separator);
    }
    items.extend(composed.into_iter().map(MenuEntry::Item));
    items
}

/// Selection-mode actions ("delete all", "forward all").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    ForwardAll,
    DeleteAll,
    CopyAll,
    /// Reports every selected message together. All of them have to qualify
    /// (`report::can_report_selection`).
    ReportAll,
    ClearSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAction {
    Archive,
    Unarchive,
    Pin,
    Unpin,
    Mute,
    Unmute,
    MarkRead,
    MarkUnread,
    /// Calls the person, without video. In the Call submenu
    /// (`call::call_choices`).
    VoiceCall,
    /// Calls the person with the camera on.
    VideoCall,
    /// The group's video chat, in whatever state its header control shows:
    /// start, join, return, or a scheduled one. Its label is the entry's
    /// (`tg_summary::video_chat_entry_label`), not [`ChatAction::label`].
    VideoChat,
    /// Opens a new end-to-end encrypted chat with the same person. Offered
    /// only on a private chat row (`secret::can_start_secret_chat`).
    StartSecretChat,
    /// Stops this person messaging and calling. Offered only where
    /// `block::can_block` allows it; `bot` decides only the wording, because
    /// Telegram calls the same request "stop" when the peer is a bot.
    Block {
        bot: bool,
    },
    Unblock {
        bot: bool,
    },
    /// Reports this chat to Telegram's moderators. Gated on
    /// `report::can_report_chat`, which is TDLib's own `chat.can_be_reported`.
    Report,
    /// Starts choosing several chats, with this one ticked
    /// (`chat_selection`).
    Select,
    Delete,
}

/// One line of a rendered menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry<T> {
    Item(T),
    Separator,
    /// An entry that opens a second level of the menu, holding `items`.
    /// Right, Enter or Space opens it; Left or Escape comes back.
    Submenu {
        label: String,
        items: Vec<T>,
    },
}

impl<T: Copy> MenuEntry<T> {
    /// Every action the entries hold, submenus included, in menu order.
    pub fn actions(entries: &[MenuEntry<T>]) -> Vec<T> {
        let mut actions = Vec::new();
        for entry in entries {
            match entry {
                MenuEntry::Item(action) => actions.push(*action),
                MenuEntry::Separator => {}
                MenuEntry::Submenu { items, .. } => actions.extend(items.iter().copied()),
            }
        }
        actions
    }
}

impl MessageAction {
    /// Stable name used as the `GAction` name and in tests.
    pub fn id(self) -> &'static str {
        match self {
            MessageAction::Reply => "reply",
            MessageAction::Edit => "edit",
            MessageAction::React => "react",
            MessageAction::OpenComments => "open-comments",
            MessageAction::ShowOriginal => "show-original",
            MessageAction::Pin => "pin",
            MessageAction::Unpin => "unpin",
            MessageAction::Forward => "forward",
            MessageAction::Delete => "delete",
            MessageAction::Select => "select",
            MessageAction::Copy => "copy",
            MessageAction::CopyLink => "copy-link",
            MessageAction::OpenMedia(_) => "open-media",
            MessageAction::OpenPoll => "open-poll",
            MessageAction::InstantView => "instant-view",
            MessageAction::SaveToSavedMessages => "save-to-saved",
            MessageAction::SendAgain => "send-again",
            MessageAction::Details => "details",
            MessageAction::SearchFromSender => "search-from-sender",
            MessageAction::SaveMedia => "save-media",
            MessageAction::Retry => "retry",
            MessageAction::Report => "report",
            MessageAction::OpenContactChat => "open-contact-chat",
            MessageAction::AddContact => "add-contact",
            MessageAction::CopyPhoneNumber => "copy-phone-number",
        }
    }

    pub fn label(self) -> String {
        match self {
            MessageAction::Reply => t!("core-message-reply"),
            MessageAction::Edit => t!("common-edit"),
            MessageAction::React => t!("core-message-react"),
            MessageAction::OpenComments => t!("core-message-open-comments"),
            MessageAction::ShowOriginal => t!("core-message-show-original"),
            MessageAction::Pin => t!("core-message-pin"),
            MessageAction::Unpin => t!("core-message-unpin"),
            MessageAction::Forward => t!("core-message-forward"),
            MessageAction::Delete => t!("common-delete"),
            MessageAction::Select => t!("core-message-select"),
            MessageAction::Copy => t!("core-message-copy-text"),
            MessageAction::CopyLink => t!("core-message-copy-link"),
            MessageAction::OpenMedia(kind) => kind.open_label(),
            MessageAction::OpenPoll => t!("core-message-open-poll"),
            MessageAction::InstantView => t!("core-message-instant-view"),
            MessageAction::SaveToSavedMessages => t!("core-message-save-to-saved"),
            MessageAction::SendAgain => t!("core-message-send-again"),
            MessageAction::Details => t!("core-message-details"),
            MessageAction::SearchFromSender => t!("core-message-search-from-sender"),
            MessageAction::SaveMedia => t!("core-message-save-as"),
            MessageAction::Retry => t!("core-message-retry"),
            // The ellipsis is the honest part: nothing is reported until the
            // user has walked the moderators' own questions.
            MessageAction::Report => t!("core-message-report"),
            MessageAction::OpenContactChat => t!("core-contact-send-message"),
            MessageAction::AddContact => t!("core-action-bar-add-contact"),
            MessageAction::CopyPhoneNumber => t!("core-message-copy-phone"),
        }
    }

    /// Shortcut shown next to the item, in GTK's accelerator syntax. It is
    /// read from the keymap the history listens with, so the menu teaches the
    /// keys the user actually has — a shortcut that drifts from its menu entry
    /// teaches something untrue. Enter is the row's own key and cannot be
    /// changed; Select shows the key that starts selection mode, since Space
    /// ticks a message only once the mode is on.
    pub fn accelerator(self, keymap: &Keymap) -> Option<String> {
        let command = match self {
            MessageAction::OpenMedia(_)
            | MessageAction::OpenPoll
            | MessageAction::OpenContactChat => return Some("Return".to_owned()),
            // No key of their own: Enter on the row does something else.
            MessageAction::InstantView
            | MessageAction::SaveToSavedMessages
            | MessageAction::SendAgain
            | MessageAction::Details
            | MessageAction::SearchFromSender => return None,
            MessageAction::Select => Command::SelectMessages,
            MessageAction::Reply => Command::Reply,
            MessageAction::Edit => Command::Edit,
            MessageAction::Delete => Command::Delete,
            MessageAction::Copy => Command::CopyText,
            MessageAction::Forward => Command::Forward,
            MessageAction::OpenComments => Command::OpenComments,
            MessageAction::SaveMedia => Command::SaveFile,
            MessageAction::Retry => Command::RetrySend,
            // Listed rather than caught: a new action has to be given a key
            // or be named here, never left without one by default.
            MessageAction::React
            | MessageAction::ShowOriginal
            | MessageAction::Pin
            | MessageAction::Unpin
            | MessageAction::CopyLink
            | MessageAction::Report
            | MessageAction::AddContact
            | MessageAction::CopyPhoneNumber => return None,
        };
        keymap.chord(command).map(Chord::to_accelerator)
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, MessageAction::Delete)
    }
}

impl ChatAction {
    pub fn id(self) -> &'static str {
        match self {
            ChatAction::Archive => "archive",
            ChatAction::Unarchive => "unarchive",
            ChatAction::Pin => "pin",
            ChatAction::Unpin => "unpin",
            ChatAction::Mute => "mute",
            ChatAction::Unmute => "unmute",
            ChatAction::MarkRead => "mark-read",
            ChatAction::MarkUnread => "mark-unread",
            ChatAction::VoiceCall => "voice-call",
            ChatAction::VideoCall => "video-call",
            ChatAction::VideoChat => "video-chat",
            ChatAction::StartSecretChat => "start-secret-chat",
            ChatAction::Block { .. } => "block",
            ChatAction::Unblock { .. } => "unblock",
            ChatAction::Report => "report",
            ChatAction::Select => "select",
            ChatAction::Delete => "delete",
        }
    }

    pub fn label(self) -> String {
        match self {
            ChatAction::Archive => t!("core-chat-archive"),
            ChatAction::Unarchive => t!("core-chat-unarchive"),
            ChatAction::Pin => t!("core-chat-pin"),
            ChatAction::Unpin => t!("core-chat-unpin"),
            ChatAction::Mute => t!("core-chat-mute"),
            ChatAction::Unmute => t!("core-chat-unmute"),
            ChatAction::MarkRead => t!("core-chat-mark-read"),
            ChatAction::MarkUnread => t!("core-chat-mark-unread"),
            ChatAction::VoiceCall => t!("core-chat-voice-call"),
            ChatAction::VideoCall => t!("core-chat-video-call"),
            ChatAction::VideoChat => t!("core-chat-video-chat"),
            ChatAction::StartSecretChat => t!("core-chat-start-secret"),
            ChatAction::Block { bot: false } => t!("core-chat-block-user"),
            ChatAction::Block { bot: true } => t!("core-chat-block-bot"),
            ChatAction::Unblock { bot: false } => t!("core-chat-unblock-user"),
            // Not "Restart Bot": that label promises a `/start` sent along
            // with the unblock. This client only unblocks, so the label says
            // only that: a button must not promise a message it never sends.
            ChatAction::Unblock { bot: true } => t!("core-chat-unblock-bot"),
            ChatAction::Report => t!("core-chat-report"),
            ChatAction::Select => t!("core-chat-select"),
            ChatAction::Delete => t!("core-chat-delete"),
        }
    }

    /// The key that does the same from anywhere, as a menu accelerator.
    /// The group's video-chat entry is Voice call's: on a group that key
    /// goes to the video chat (`call::call_shortcut`).
    pub fn accelerator(self, keymap: &Keymap) -> Option<String> {
        let command = match self {
            ChatAction::VoiceCall | ChatAction::VideoChat => Command::VoiceCall,
            ChatAction::VideoCall => Command::VideoCall,
            ChatAction::Select => Command::SelectMessages,
            // Listed rather than caught, as for the message menu.
            ChatAction::Archive
            | ChatAction::Unarchive
            | ChatAction::Pin
            | ChatAction::Unpin
            | ChatAction::Mute
            | ChatAction::Unmute
            | ChatAction::MarkRead
            | ChatAction::MarkUnread
            | ChatAction::StartSecretChat
            | ChatAction::Block { .. }
            | ChatAction::Unblock { .. }
            | ChatAction::Report
            | ChatAction::Delete => return None,
        };
        keymap.chord(command).map(Chord::to_accelerator)
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, ChatAction::Delete)
    }
}

impl SelectionAction {
    pub fn id(self) -> &'static str {
        match self {
            SelectionAction::ForwardAll => "forward-all",
            SelectionAction::DeleteAll => "delete-all",
            SelectionAction::CopyAll => "copy-all",
            SelectionAction::ReportAll => "report-all",
            SelectionAction::ClearSelection => "clear-selection",
        }
    }

    /// Counted label ("Forward 3 messages"), so the button says how many
    /// messages it acts on.
    pub fn label(self, count: usize) -> String {
        match self {
            SelectionAction::ForwardAll => t!("core-selection-forward", count = count),
            SelectionAction::DeleteAll => t!("core-selection-delete", count = count),
            SelectionAction::CopyAll => t!("core-selection-copy", count = count),
            SelectionAction::ReportAll => t!("core-selection-report", count = count),
            SelectionAction::ClearSelection => t!("core-selection-clear"),
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, SelectionAction::DeleteAll)
    }
}

/// Everything the menu needs to know about one message.
#[derive(Debug, Clone, Default)]
pub struct MessageContext {
    pub properties: MessageProperties,
    pub is_pinned: bool,
    /// The message body is text — editable and copyable.
    pub has_text: bool,
    /// The media carries a caption — copyable, but editing a caption is a
    /// different TDLib call and is out of scope here.
    pub has_caption: bool,
    pub media: Option<MediaKind>,
    pub has_poll: bool,
    pub has_reply_target: bool,
    pub sending_state: Option<SendingState>,
    /// True only when `getMessageAvailableReactions` returned at least one
    /// reaction this account can send.
    pub can_react: bool,
    /// Present only for a channel post whose thread TDLib says can be opened.
    pub comment_count: Option<i64>,
    /// `report::can_report_message` for this message: the chat's own
    /// `can_be_reported` and this message's `can_report_chat` together.
    /// Resolved by the caller because the message alone does not know the
    /// chat's flag.
    pub can_report: bool,
    /// Present for a contact card.
    pub contact: Option<ContactCard>,
    /// The text holds a web link, which may have an Instant View.
    pub has_web_link: bool,
    /// The conversation is Saved Messages itself.
    pub in_saved_messages: bool,
    /// This account may send messages here.
    pub can_send_here: bool,
    /// A group conversation whose messages can be searched by this
    /// message's sender (not a secret chat, and the sender is known).
    pub can_search_sender: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ChatContext {
    pub list: ChatListKey,
    pub is_pinned: bool,
    pub is_muted: bool,
    /// Saved Messages, whose notification settings TDLib refuses to change.
    pub is_saved_messages: bool,
    /// `Chat::can_be_archived`: TDLib refuses to archive Saved Messages and
    /// Telegram's service notifications.
    pub can_be_archived: bool,
    pub is_unread: bool,
    pub can_delete: bool,
    /// `secret::can_start_secret_chat` for this row's peer.
    pub can_start_secret_chat: bool,
    /// `block::can_block` for this row's peer: a group, a channel and Saved
    /// Messages are all false, and get no block entry at all.
    pub can_block: bool,
    /// Whether that peer is already on the main block list, which turns the
    /// entry into its unblock.
    pub is_blocked: bool,
    /// Whether the peer is a bot, which changes only the wording.
    pub peer_is_bot: bool,
    /// `report::can_report_chat` for this row.
    pub can_report: bool,
    /// `call::call_choices` for this row: what its Call submenu holds.
    pub calls: CallChoices,
}

/// What the selection as a whole allows.
#[derive(Debug, Clone, Copy, Default)]
pub struct SelectionContext {
    pub count: usize,
    pub can_forward_all: bool,
    pub can_delete_all: bool,
    pub can_copy_any: bool,
    /// `report::can_report_selection` over the whole selection.
    pub can_report_all: bool,
}

/// Whether a send may be retried: it failed, and TDLib's
/// `messageSendingStateFailed.can_retry` says `resendMessages` would accept
/// it. A failure the server will not take again offers no Retry at all, from
/// the menu or the key, rather than one that can only be refused.
pub fn can_retry_send(state: &SendingState) -> bool {
    matches!(
        state,
        SendingState::Failed {
            can_retry: true,
            ..
        }
    )
}

/// Menu for a single focused message.
pub fn message_menu(context: &MessageContext) -> Vec<MenuEntry<MessageAction>> {
    let mut groups: Vec<Vec<MessageAction>> = Vec::new();

    // Compose group: the actions that put something in the composer.
    let mut compose = Vec::new();
    if context.properties.can_be_replied {
        compose.push(MessageAction::Reply);
    }
    if context.properties.can_be_edited && context.has_text {
        compose.push(MessageAction::Edit);
    }
    if context.can_react {
        compose.push(MessageAction::React);
    }
    if context.comment_count.is_some() {
        compose.push(MessageAction::OpenComments);
    }
    if context.has_reply_target {
        compose.push(MessageAction::ShowOriginal);
    }
    groups.push(compose);

    // Media group, first among the "do something with it" actions because
    // opening is what the user came for on a photo or a voice message.
    let mut media = Vec::new();
    if context.has_poll {
        media.push(MessageAction::OpenPoll);
    }
    // Reading the linked article inside Lingram, as plain text with its
    // headings and lists, instead of in a browser.
    if context.has_web_link {
        media.push(MessageAction::InstantView);
    }
    if let Some(kind) = context.media {
        media.push(MessageAction::OpenMedia(kind));
        if context.properties.can_be_saved {
            media.push(MessageAction::SaveMedia);
        }
    }
    // A contact card is what the message is for, like a photo: reaching the
    // person comes first. Copying the number is a saved copy, so it takes
    // the gate Copy does.
    if let Some(card) = context.contact {
        if card.on_telegram {
            media.push(MessageAction::OpenContactChat);
        }
        if card.can_add {
            media.push(MessageAction::AddContact);
        }
        if card.has_phone && context.properties.can_be_saved {
            media.push(MessageAction::CopyPhoneNumber);
        }
    }
    groups.push(media);

    // Manage group.
    let mut manage = Vec::new();
    if context.properties.can_be_forwarded {
        manage.push(MessageAction::Forward);
        if !context.in_saved_messages {
            manage.push(MessageAction::SaveToSavedMessages);
        }
    }
    // Sent as this account's own copy, so it takes TDLib's copy gate and
    // whatever the chat lets this account send.
    if context.properties.can_be_copied && context.can_send_here {
        manage.push(MessageAction::SendAgain);
    }
    if context.properties.can_be_pinned {
        manage.push(if context.is_pinned {
            MessageAction::Unpin
        } else {
            MessageAction::Pin
        });
    }
    if context.sending_state.as_ref().is_some_and(can_retry_send) {
        manage.push(MessageAction::Retry);
    }
    if context.properties.can_be_deleted() {
        manage.push(MessageAction::Delete);
    }
    manage.push(MessageAction::Select);
    groups.push(manage);

    // Copy group. A copy of the text is a saved copy, so it takes the same
    // server gate Save as does.
    let mut copy = Vec::new();
    if context.properties.can_be_saved && (context.has_text || context.has_caption) {
        copy.push(MessageAction::Copy);
    }
    if context.properties.can_get_link {
        copy.push(MessageAction::CopyLink);
    }
    if context.can_search_sender {
        copy.push(MessageAction::SearchFromSender);
    }
    if context.sending_state.is_none() || context.sending_state == Some(SendingState::Sent) {
        copy.push(MessageAction::Details);
    }
    groups.push(copy);

    // Last, and in a group of its own: reporting is the only entry that sends
    // this message to people outside the conversation.
    let mut report = Vec::new();
    if context.can_report {
        report.push(MessageAction::Report);
    }
    groups.push(report);

    flatten_groups(groups)
}

/// Context menu for a focused chat row. The current list decides whether
/// the move action says Archive or Unarchive; all remaining state comes from
/// TDLib's chat snapshot. Archive and Mute are left out where TDLib would
/// refuse them, as the chat-selection menu leaves them out.
pub fn chat_menu(context: &ChatContext) -> Vec<MenuEntry<ChatAction>> {
    let pin = if context.is_pinned {
        ChatAction::Unpin
    } else {
        ChatAction::Pin
    };
    let move_and_pin = match context.list {
        ChatListKey::Main if context.can_be_archived => vec![ChatAction::Archive, pin],
        ChatListKey::Main => vec![pin],
        ChatListKey::Archive => vec![ChatAction::Unarchive, pin],
        ChatListKey::Folder(_) => vec![pin],
    };
    let mut state = Vec::new();
    // "Notification settings of the Saved Messages chat can't be changed".
    if !context.is_saved_messages {
        state.push(if context.is_muted {
            ChatAction::Unmute
        } else {
            ChatAction::Mute
        });
    }
    state.push(if context.is_unread {
        ChatAction::MarkRead
    } else {
        ChatAction::MarkUnread
    });
    // A submenu of its own, so the top level stays one entry long however
    // many ways the chat can be called.
    let mut calls = Vec::new();
    if context.calls.voice {
        calls.push(ChatAction::VoiceCall);
    }
    if context.calls.video {
        calls.push(ChatAction::VideoCall);
    }
    if context.calls.video_chat {
        calls.push(ChatAction::VideoChat);
    }
    // Its own group: starting a secret chat opens a *different* conversation,
    // so it must not sit next to the items that act on this one.
    let secret = context
        .can_start_secret_chat
        .then_some(ChatAction::StartSecretChat);
    // Also its own group: blocking acts on the *person*, not on this chat,
    // and it is the one entry here that changes what they can do to you.
    let block = context.can_block.then_some(if context.is_blocked {
        ChatAction::Unblock {
            bot: context.peer_is_bot,
        }
    } else {
        ChatAction::Block {
            bot: context.peer_is_bot,
        }
    });
    // Also its own group, and for the same reason the message entry is:
    // this is the one item that sends the conversation to Telegram.
    let report = context.can_report.then_some(ChatAction::Report);
    let delete = context.can_delete.then_some(ChatAction::Delete);
    // Choosing several chats: its own group, since it acts on none of them
    // until a second choice is made.
    let mut entries = flatten_groups(vec![move_and_pin, state, vec![ChatAction::Select]]);
    // The same rule `flatten_groups` keeps: a separator only *between* two
    // groups, never in front of the first.
    let separate = |entries: &mut Vec<MenuEntry<ChatAction>>| {
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
    };
    if !calls.is_empty() {
        separate(&mut entries);
        entries.push(MenuEntry::Submenu {
            label: t!("core-chat-call-submenu"),
            items: calls,
        });
    }
    for action in [secret, block, report, delete].into_iter().flatten() {
        separate(&mut entries);
        entries.push(MenuEntry::Item(action));
    }
    entries
}

/// Menu shown while messages are selected. Every entry is counted ("Forward
/// 3 messages"), so the menu states how much it is about to act on before the
/// user commits to it.
pub fn selection_menu(context: &SelectionContext) -> Vec<MenuEntry<SelectionAction>> {
    if context.count == 0 {
        return Vec::new();
    }
    let mut bulk = Vec::new();
    if context.can_forward_all {
        bulk.push(SelectionAction::ForwardAll);
    }
    if context.can_copy_any {
        bulk.push(SelectionAction::CopyAll);
    }
    if context.can_delete_all {
        bulk.push(SelectionAction::DeleteAll);
    }
    let report = context.can_report_all.then_some(SelectionAction::ReportAll);
    flatten_groups(vec![
        bulk,
        report.into_iter().collect(),
        vec![SelectionAction::ClearSelection],
    ])
}

/// What pinning a message may ask, by the kind of chat: TDLib always pins
/// silently in channels and private chats, so only a group can choose to
/// notify its members, and only a chat with one other person can pin for
/// this account alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PinChoices {
    /// Offer "Notify all members" — ticked by default, as Telegram does.
    pub notify: bool,
    /// Offer "Pin only for me" — unticked by default.
    pub only_for_self: bool,
}

impl PinChoices {
    pub fn asks_anything(self) -> bool {
        self.notify || self.only_for_self
    }
}

pub fn pin_choices(kind: &crate::types::ChatKind, is_saved_messages: bool) -> PinChoices {
    use crate::types::ChatKind;
    match kind {
        ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false } => PinChoices {
            notify: true,
            only_for_self: false,
        },
        ChatKind::Private { .. } if !is_saved_messages => PinChoices {
            notify: false,
            only_for_self: true,
        },
        _ => PinChoices::default(),
    }
}

/// Joins non-empty groups with one separator between them. Shared with
/// `moderation`, which builds its member menu the same way.
pub fn flatten_groups<T: Copy>(groups: Vec<Vec<T>>) -> Vec<MenuEntry<T>> {
    let mut out = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !out.is_empty() {
            out.push(MenuEntry::Separator);
        }
        out.extend(group.into_iter().map(MenuEntry::Item));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_and_sending_again_follow_their_gates() {
        let mut context = MessageContext {
            properties: MessageProperties {
                can_be_forwarded: true,
                can_be_copied: true,
                ..Default::default()
            },
            can_send_here: true,
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert!(actions.contains(&MessageAction::SaveToSavedMessages));
        assert!(actions.contains(&MessageAction::SendAgain));
        context.in_saved_messages = true;
        context.can_send_here = false;
        let actions = items(&message_menu(&context));
        assert!(!actions.contains(&MessageAction::SaveToSavedMessages));
        assert!(!actions.contains(&MessageAction::SendAgain));
        context.sending_state = Some(SendingState::Pending);
        assert!(!items(&message_menu(&context)).contains(&MessageAction::Details));
    }

    #[test]
    fn pinning_asks_only_what_the_chat_kind_allows() {
        use crate::types::ChatKind;
        let group = pin_choices(&ChatKind::BasicGroup, false);
        assert!(group.notify && !group.only_for_self);
        let supergroup = pin_choices(&ChatKind::Supergroup { is_channel: false }, false);
        assert!(supergroup.notify);
        let private = pin_choices(&ChatKind::Private { user_id: 7 }, false);
        assert!(private.only_for_self && !private.notify);
        assert!(!pin_choices(&ChatKind::Private { user_id: 7 }, true).asks_anything());
        assert!(!pin_choices(&ChatKind::Supergroup { is_channel: true }, false).asks_anything());
        // Either question alone is something to ask.
        assert!(group.asks_anything() && private.asks_anything());
    }

    fn items<T: Copy>(entries: &[MenuEntry<T>]) -> Vec<T> {
        MenuEntry::actions(entries)
    }

    /// The menu shows the keys the history listens with — after a change as
    /// well as before one — and nothing for a command left without a key.
    #[test]
    fn menu_accelerators_follow_the_keymap() {
        use crate::shortcuts::Overrides;

        let defaults = Keymap::default();
        assert_eq!(
            MessageAction::Reply.accelerator(&defaults).as_deref(),
            Some("r")
        );
        assert_eq!(
            MessageAction::Copy.accelerator(&defaults).as_deref(),
            Some("<Control>c")
        );
        assert_eq!(
            MessageAction::Select.accelerator(&defaults).as_deref(),
            Some("<Control>space")
        );
        assert_eq!(MessageAction::Pin.accelerator(&defaults), None);

        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, Chord::parse("<Control>e").expect("chord"));
        overrides.assign(Command::Forward, Chord::parse("r").expect("chord"));
        let changed = Keymap::new(&overrides);
        assert_eq!(
            MessageAction::Reply.accelerator(&changed).as_deref(),
            Some("<Control>e")
        );
        assert_eq!(
            MessageAction::Forward.accelerator(&changed).as_deref(),
            Some("r")
        );

        overrides.assign(Command::Edit, Chord::parse("<Control>e").expect("chord"));
        let taken = Keymap::new(&overrides);
        assert_eq!(MessageAction::Reply.accelerator(&taken), None);
    }

    #[test]
    fn a_contact_card_reaches_the_person_and_copies_only_where_saving_is_allowed() {
        let mut context = MessageContext {
            properties: MessageProperties {
                can_be_saved: true,
                ..Default::default()
            },
            contact: Some(ContactCard {
                on_telegram: true,
                can_add: true,
                has_phone: true,
            }),
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert_eq!(
            actions[..3],
            [
                MessageAction::OpenContactChat,
                MessageAction::AddContact,
                MessageAction::CopyPhoneNumber
            ]
        );
        context.properties.can_be_saved = false;
        context.contact = Some(ContactCard {
            on_telegram: false,
            can_add: false,
            has_phone: true,
        });
        let actions = items(&message_menu(&context));
        assert!(!actions.contains(&MessageAction::OpenContactChat));
        assert!(!actions.contains(&MessageAction::CopyPhoneNumber));
        assert_eq!(
            MessageAction::OpenContactChat
                .accelerator(&Keymap::default())
                .as_deref(),
            Some("Return")
        );
    }

    #[test]
    fn protected_text_offers_no_copy() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_replied: true,
                can_be_saved: false,
                ..Default::default()
            },
            has_text: true,
            ..Default::default()
        };
        assert!(!items(&message_menu(&context)).contains(&MessageAction::Copy));
    }

    #[test]
    fn incoming_text_message_offers_reply_not_edit() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_replied: true,
                can_be_forwarded: true,
                can_be_deleted_only_for_self: true,
                can_be_saved: true,
                ..Default::default()
            },
            has_text: true,
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert_eq!(
            actions,
            vec![
                MessageAction::Reply,
                MessageAction::Forward,
                MessageAction::SaveToSavedMessages,
                MessageAction::Delete,
                MessageAction::Select,
                MessageAction::Copy,
                MessageAction::Details,
            ]
        );
    }

    #[test]
    fn properties_gate_every_action() {
        // Nothing permitted: only "Select" survives, because selecting is a
        // client-side state and never a server permission.
        let actions = items(&message_menu(&MessageContext::default()));
        assert_eq!(actions, vec![MessageAction::Select, MessageAction::Details]);
    }

    #[test]
    fn media_message_opens_before_it_manages() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_replied: true,
                can_be_saved: true,
                can_be_forwarded: true,
                ..Default::default()
            },
            media: Some(MediaKind::Voice),
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert_eq!(
            actions,
            vec![
                MessageAction::Reply,
                MessageAction::OpenMedia(MediaKind::Voice),
                MessageAction::SaveMedia,
                MessageAction::Forward,
                MessageAction::SaveToSavedMessages,
                MessageAction::Select,
                MessageAction::Details,
            ]
        );
        assert_eq!(
            MessageAction::OpenMedia(MediaKind::Voice).label(),
            "Play voice message"
        );
    }

    #[test]
    fn unsaveable_media_hides_save_as() {
        let context = MessageContext {
            media: Some(MediaKind::Photo),
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert!(actions.contains(&MessageAction::OpenMedia(MediaKind::Photo)));
        assert!(!actions.contains(&MessageAction::SaveMedia));
    }

    #[test]
    fn failed_send_offers_retry_and_pin_reflects_state() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_pinned: true,
                ..Default::default()
            },
            is_pinned: true,
            sending_state: Some(SendingState::Failed {
                error: "NETWORK".into(),
                can_retry: true,
            }),
            ..Default::default()
        };
        let actions = items(&message_menu(&context));
        assert!(actions.contains(&MessageAction::Unpin));
        assert!(!actions.contains(&MessageAction::Pin));
        assert!(actions.contains(&MessageAction::Retry));
    }

    #[test]
    fn failed_send_the_server_will_not_take_again_offers_no_retry() {
        let context = MessageContext {
            sending_state: Some(SendingState::Failed {
                error: "MESSAGE_TOO_LONG".into(),
                can_retry: false,
            }),
            ..Default::default()
        };
        assert!(!items(&message_menu(&context)).contains(&MessageAction::Retry));
        assert!(!can_retry_send(&SendingState::Pending));
        assert!(!can_retry_send(&SendingState::Sent));
    }

    #[test]
    fn separators_only_between_populated_groups() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_replied: true,
                can_get_link: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let menu = message_menu(&context);
        // Reply | Select | Copy link — two separators, none leading/trailing.
        assert_eq!(menu.first(), Some(&MenuEntry::Item(MessageAction::Reply)));
        assert_eq!(menu.last(), Some(&MenuEntry::Item(MessageAction::Details)));
        assert_eq!(
            menu.iter()
                .filter(|e| matches!(e, MenuEntry::Separator))
                .count(),
            2
        );
    }

    #[test]
    fn selection_menu_counts_and_gates() {
        let context = SelectionContext {
            count: 3,
            can_forward_all: true,
            can_delete_all: false,
            can_copy_any: true,
            can_report_all: false,
        };
        let menu = selection_menu(&context);
        assert_eq!(
            items(&menu),
            vec![
                SelectionAction::ForwardAll,
                SelectionAction::CopyAll,
                SelectionAction::ClearSelection,
            ]
        );
        assert_eq!(SelectionAction::ForwardAll.label(3), "Forward 3 messages…");
        assert_eq!(SelectionAction::DeleteAll.label(1), "Delete 1 message");
    }

    #[test]
    fn empty_selection_has_no_menu() {
        assert!(selection_menu(&SelectionContext::default()).is_empty());
    }

    #[test]
    fn react_is_offered_only_after_tdlib_returns_available_reactions() {
        let mut context = MessageContext::default();
        assert!(!items(&message_menu(&context)).contains(&MessageAction::React));
        context.can_react = true;
        assert!(items(&message_menu(&context)).contains(&MessageAction::React));
    }

    #[test]
    fn channel_comments_are_a_properties_gated_message_action() {
        let mut context = MessageContext {
            comment_count: Some(4),
            ..Default::default()
        };
        assert_eq!(
            items(&message_menu(&context)),
            vec![
                MessageAction::OpenComments,
                MessageAction::Select,
                MessageAction::Details
            ]
        );
        context.comment_count = None;
        assert!(!items(&message_menu(&context)).contains(&MessageAction::OpenComments));
    }

    #[test]
    fn reporting_is_offered_only_where_tdlib_allows_it() {
        // Message menu: last, and its own group.
        let mut context = MessageContext {
            properties: MessageProperties {
                can_get_link: true,
                ..MessageProperties::default()
            },
            can_report: true,
            ..MessageContext::default()
        };
        let entries = items(&message_menu(&context));
        assert_eq!(entries.last(), Some(&MessageAction::Report));
        context.can_report = false;
        assert!(!items(&message_menu(&context)).contains(&MessageAction::Report));

        // Selection menu: counted like every other bulk entry.
        let mut selection = SelectionContext {
            count: 2,
            can_forward_all: false,
            can_delete_all: false,
            can_copy_any: false,
            can_report_all: true,
        };
        assert!(items(&selection_menu(&selection)).contains(&SelectionAction::ReportAll));
        assert_eq!(
            SelectionAction::ReportAll.label(2),
            "Report 2 messages\u{2026}"
        );
        selection.can_report_all = false;
        assert!(!items(&selection_menu(&selection)).contains(&SelectionAction::ReportAll));

        // Chat menu: after the block entry, before the delete.
        let mut chat = ChatContext {
            list: ChatListKey::Main,
            is_pinned: false,
            is_muted: false,
            is_saved_messages: false,
            can_be_archived: true,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: false,
            can_block: true,
            is_blocked: false,
            peer_is_bot: false,
            can_report: true,
            calls: CallChoices::default(),
        };
        let entries = items(&chat_menu(&chat));
        let position = |wanted: ChatAction| entries.iter().position(|item| *item == wanted);
        assert!(position(ChatAction::Report) > position(ChatAction::Block { bot: false }));
        assert!(position(ChatAction::Report) < position(ChatAction::Delete));
        chat.can_report = false;
        assert!(!items(&chat_menu(&chat)).contains(&ChatAction::Report));
    }

    #[test]
    fn chat_menu_reflects_list_and_server_state() {
        let menu = chat_menu(&ChatContext {
            list: ChatListKey::Archive,
            is_pinned: true,
            is_muted: true,
            is_saved_messages: false,
            can_be_archived: true,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: false,
            can_block: false,
            is_blocked: false,
            peer_is_bot: false,
            can_report: false,
            calls: CallChoices::default(),
        });
        assert_eq!(
            items(&menu),
            vec![
                ChatAction::Unarchive,
                ChatAction::Unpin,
                ChatAction::Unmute,
                ChatAction::MarkUnread,
                ChatAction::Select,
                ChatAction::Delete,
            ]
        );
        assert!(ChatAction::Delete.is_destructive());
    }

    /// TDLib refuses to archive Saved Messages or the service chat, and to
    /// change Saved Messages' notifications, so neither entry is offered.
    #[test]
    fn saved_messages_offers_no_archive_and_no_mute() {
        let mut context = ChatContext {
            list: ChatListKey::Main,
            is_pinned: false,
            is_muted: false,
            is_saved_messages: true,
            can_be_archived: false,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: false,
            can_block: false,
            is_blocked: false,
            peer_is_bot: false,
            can_report: false,
            calls: CallChoices::default(),
        };
        assert_eq!(
            items(&chat_menu(&context)),
            vec![
                ChatAction::Pin,
                ChatAction::MarkUnread,
                ChatAction::Select,
                ChatAction::Delete,
            ]
        );
        // The service chat: muted like any chat, never archived.
        context.is_saved_messages = false;
        let entries = items(&chat_menu(&context));
        assert!(entries.contains(&ChatAction::Mute));
        assert!(!entries.contains(&ChatAction::Archive));
    }

    #[test]
    fn the_call_entries_teach_their_keys() {
        let keymap = Keymap::default();
        assert_eq!(
            ChatAction::VoiceCall.accelerator(&keymap).as_deref(),
            Some("<Alt>v")
        );
        assert_eq!(
            ChatAction::VideoChat.accelerator(&keymap).as_deref(),
            Some("<Alt>v")
        );
        assert_eq!(
            ChatAction::VideoCall.accelerator(&keymap).as_deref(),
            Some("<Alt><Shift>v")
        );
        assert_eq!(ChatAction::Archive.accelerator(&keymap), None);
    }

    /// The ways to call a chat are one entry at the top level, a submenu,
    /// after what acts on this chat and before what starts another one.
    #[test]
    fn calls_are_one_submenu_entry() {
        let mut context = ChatContext {
            list: ChatListKey::Main,
            is_pinned: false,
            is_muted: false,
            is_saved_messages: false,
            can_be_archived: true,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: true,
            can_block: true,
            is_blocked: false,
            peer_is_bot: false,
            can_report: false,
            calls: CallChoices {
                voice: true,
                video: true,
                video_chat: false,
            },
        };
        let menu = chat_menu(&context);
        let submenus: Vec<_> = menu
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Submenu { label, items } => Some((label.as_str(), items.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            submenus,
            [("Call", vec![ChatAction::VoiceCall, ChatAction::VideoCall])]
        );
        let at =
            |wanted: &dyn Fn(&MenuEntry<ChatAction>) -> bool| menu.iter().position(wanted).unwrap();
        let call = at(&|entry| matches!(entry, MenuEntry::Submenu { .. }));
        assert!(call > at(&|entry| *entry == MenuEntry::Item(ChatAction::MarkUnread)));
        assert!(call < at(&|entry| *entry == MenuEntry::Item(ChatAction::StartSecretChat)));
        // Separated on both sides, never doubled.
        assert_eq!(menu[call - 1], MenuEntry::Separator);
        assert_eq!(menu[call + 1], MenuEntry::Separator);
        assert!(!menu
            .windows(2)
            .any(|pair| pair[0] == MenuEntry::Separator && pair[1] == MenuEntry::Separator));

        context.calls = CallChoices {
            video_chat: true,
            ..CallChoices::default()
        };
        assert!(MenuEntry::actions(&chat_menu(&context)).contains(&ChatAction::VideoChat));
        context.calls = CallChoices::default();
        assert!(!chat_menu(&context)
            .iter()
            .any(|entry| matches!(entry, MenuEntry::Submenu { .. })));
        // An ordinary chat in the main list can be archived; the same chat
        // TDLib would refuse to archive is offered no such entry.
        assert!(MenuEntry::actions(&chat_menu(&context)).contains(&ChatAction::Archive));
        context.can_be_archived = false;
        assert!(!MenuEntry::actions(&chat_menu(&context)).contains(&ChatAction::Archive));
    }

    #[test]
    fn a_person_gets_one_block_entry_that_flips_with_the_block_list() {
        let mut context = ChatContext {
            list: ChatListKey::Main,
            is_pinned: false,
            is_muted: false,
            is_saved_messages: false,
            can_be_archived: true,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: true,
            can_block: true,
            is_blocked: false,
            peer_is_bot: false,
            can_report: false,
            calls: CallChoices::default(),
        };
        assert!(items(&chat_menu(&context)).contains(&ChatAction::Block { bot: false }));
        context.is_blocked = true;
        let unblock = ChatAction::Unblock { bot: false };
        let entries = items(&chat_menu(&context));
        assert!(entries.contains(&unblock));
        assert!(!entries.contains(&ChatAction::Block { bot: false }));
        // Blocking acts on the person, so it never sits in the group that
        // moves this chat around, and never after the delete.
        let position = entries.iter().position(|entry| *entry == unblock).unwrap();
        let delete = entries
            .iter()
            .position(|entry| *entry == ChatAction::Delete)
            .unwrap();
        assert!(position < delete);
        // A group offers nothing here at all.
        context.can_block = false;
        assert!(!items(&chat_menu(&context))
            .iter()
            .any(|entry| matches!(entry, ChatAction::Block { .. } | ChatAction::Unblock { .. })));
    }

    #[test]
    fn each_attach_entry_is_named_from_the_catalog() {
        for (action, key) in [
            (AttachAction::Photo, "core-attach-photo"),
            (AttachAction::File, "core-attach-file"),
            (AttachAction::Poll, "core-attach-poll"),
            (AttachAction::Contact, "core-attach-contact"),
            (AttachAction::Location, "core-attach-location"),
        ] {
            assert_eq!(action.label(), tg_i18n::message(key, None), "{action:?}");
            assert!(!action.label().is_empty());
        }
    }

    /// The GTK layer dispatches a menu entry on its id, so no two actions of
    /// one menu may share one; and only deleting is destructive.
    #[test]
    fn every_message_and_selection_action_has_its_own_id() {
        use crate::types::MediaKind;
        let message = [
            MessageAction::Reply,
            MessageAction::Edit,
            MessageAction::React,
            MessageAction::OpenComments,
            MessageAction::ShowOriginal,
            MessageAction::Pin,
            MessageAction::Unpin,
            MessageAction::Forward,
            MessageAction::Delete,
            MessageAction::Select,
            MessageAction::Copy,
            MessageAction::CopyLink,
            MessageAction::OpenMedia(MediaKind::Photo),
            MessageAction::OpenPoll,
            MessageAction::InstantView,
            MessageAction::SaveToSavedMessages,
            MessageAction::SendAgain,
            MessageAction::Details,
            MessageAction::SearchFromSender,
            MessageAction::SaveMedia,
            MessageAction::Retry,
            MessageAction::Report,
            MessageAction::OpenContactChat,
            MessageAction::AddContact,
            MessageAction::CopyPhoneNumber,
        ];
        let ids: std::collections::HashSet<_> = message.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), message.len());
        assert!(ids.iter().all(|id| !id.is_empty()));
        assert_eq!(MessageAction::Reply.id(), "reply");
        for action in message {
            assert_eq!(
                action.is_destructive(),
                action == MessageAction::Delete,
                "{action:?}"
            );
        }
        let selection = [
            SelectionAction::ForwardAll,
            SelectionAction::DeleteAll,
            SelectionAction::CopyAll,
            SelectionAction::ReportAll,
            SelectionAction::ClearSelection,
        ];
        let ids: std::collections::HashSet<_> = selection.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), selection.len());
        assert_eq!(SelectionAction::ForwardAll.id(), "forward-all");
        for action in selection {
            assert_eq!(
                action.is_destructive(),
                action == SelectionAction::DeleteAll,
                "{action:?}"
            );
        }
    }

    #[test]
    fn blocking_a_bot_keeps_one_action_id_and_changes_only_the_wording() {
        // The GTK layer dispatches on the id, so both wordings must reach the
        // same handler.
        assert_eq!(ChatAction::Block { bot: true }.id(), "block");
        assert_eq!(ChatAction::Block { bot: false }.id(), "block");
        assert_eq!(ChatAction::Unblock { bot: true }.id(), "unblock");
        assert_eq!(ChatAction::Block { bot: true }.label(), "Block bot");
        assert_eq!(ChatAction::Unblock { bot: true }.label(), "Unblock bot");
        assert!(!ChatAction::Block { bot: false }.is_destructive());
    }

    // -- Attach ----------------------------------------------------------

    #[test]
    fn the_attach_menu_lists_only_what_the_chat_allows() {
        let all = AttachRights {
            photo: true,
            document: true,
            poll: true,
            contact: true,
        };
        assert_eq!(
            attach_menu(all),
            vec![
                MenuEntry::Item(AttachAction::Photo),
                MenuEntry::Item(AttachAction::File),
                MenuEntry::Separator,
                MenuEntry::Item(AttachAction::Poll),
                MenuEntry::Item(AttachAction::Contact),
                MenuEntry::Item(AttachAction::Location),
            ]
        );

        let files_only = AttachRights {
            photo: false,
            document: true,
            poll: false,
            contact: false,
        };
        assert_eq!(
            attach_menu(files_only),
            vec![MenuEntry::Item(AttachAction::File)]
        );
    }

    /// A menu that would open with a separator on top has no separator: the
    /// rule is "separate two groups", not "always emit one".
    #[test]
    fn a_poll_only_menu_has_no_leading_separator() {
        let poll_only = AttachRights {
            photo: false,
            document: false,
            poll: true,
            contact: false,
        };
        assert_eq!(
            attach_menu(poll_only),
            vec![MenuEntry::Item(AttachAction::Poll)]
        );
    }

    /// Nothing allowed means no menu at all, which is what tells the shell
    /// not to show the button and not to make it a tab stop.
    #[test]
    fn no_rights_means_no_menu() {
        assert!(attach_menu(AttachRights::default()).is_empty());
        assert!(!AttachRights::default().any());
    }

    #[test]
    fn attach_action_ids_are_distinct() {
        let ids =
            [AttachAction::Photo, AttachAction::File, AttachAction::Poll].map(AttachAction::id);
        assert_eq!(ids.len(), std::collections::HashSet::from(ids).len());
    }

    #[test]
    fn counted_selection_labels_follow_each_languages_plural_rules() {
        assert_eq!(SelectionAction::CopyAll.label(1), "Copy 1 message");
        assert_eq!(SelectionAction::CopyAll.label(0), "Copy 0 messages");
        tg_i18n::with_language("tr", || {
            // Turkish never pluralises after a number.
            assert_eq!(SelectionAction::ForwardAll.label(3), "3 mesajı ilet…");
            assert_eq!(SelectionAction::DeleteAll.label(1), "1 mesajı sil");
            assert_eq!(
                ChatAction::Unblock { bot: true }.label(),
                "Botun engelini kaldır"
            );
            assert_eq!(MessageAction::Edit.label(), "Düzenle");
        });
    }
}
