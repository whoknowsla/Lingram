//! Message actions: what a context menu may offer for a message or for a
//! multi-message selection.
//!
//! This is a pure decision layer, deliberately separated from the widget that
//! renders it — the same list drives the popup menu, the keyboard shortcuts,
//! and (later) AT-SPI actions on the row. The order and the gating mirror
//! Unigram's flyout (`ChatView.xaml.cs:3209-3475`,
//! `subsystem-message-operations.md`); the entries Unigram derives from
//! `messageProperties` are derived from `messageProperties` here too, never
//! hardcoded.

use crate::permissions::AttachRights;
use crate::types::{ChatListKey, MediaKind, MessageProperties, SendingState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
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
}

/// What the Attach menu offers. Named for what the user is doing, not for
/// the TDLib content type: "File" rather than "Document", because the file
/// manager the entry opens says "file" too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachAction {
    Photo,
    File,
    Poll,
}

/// Opens the Attach menu from anywhere in an open conversation. Declared
/// here, beside the menu it opens, for the same reason the message
/// accelerators are: a shortcut that drifts from its menu entry teaches the
/// user something untrue.
pub const ATTACH_ACCELERATOR: &str = "<Control><Shift>a";

impl AttachAction {
    /// Stable name used as the `GAction` name and in tests.
    pub fn id(self) -> &'static str {
        match self {
            AttachAction::Photo => "attach-photo",
            AttachAction::File => "attach-file",
            AttachAction::Poll => "attach-poll",
        }
    }

    /// The ellipsis is load-bearing: every one of these opens something else
    /// before anything is sent.
    pub fn label(self) -> &'static str {
        match self {
            AttachAction::Photo => "Photo\u{2026}",
            AttachAction::File => "File\u{2026}",
            AttachAction::Poll => "Create a poll\u{2026}",
        }
    }
}

/// The Attach menu for a chat, in Unigram's order (photo, then file, then
/// poll — `ChatView.xaml.cs:2027-2051`).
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
    if rights.poll {
        if !items.is_empty() {
            items.push(MenuEntry::Separator);
        }
        items.push(MenuEntry::Item(AttachAction::Poll));
    }
    items
}

/// Selection-mode actions ("delete all", "forward all").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    ForwardAll,
    DeleteAll,
    CopyAll,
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
    /// Opens a new end-to-end encrypted chat with the same person. Offered
    /// only on a private chat row (`secret::can_start_secret_chat`).
    StartSecretChat,
    Delete,
}

/// One line of a rendered menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEntry<T> {
    Item(T),
    Separator,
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
            MessageAction::SaveMedia => "save-media",
            MessageAction::Retry => "retry",
        }
    }

    pub fn label(self) -> String {
        match self {
            MessageAction::Reply => "Reply".to_owned(),
            MessageAction::Edit => "Edit".to_owned(),
            MessageAction::React => "React".to_owned(),
            MessageAction::OpenComments => "Open comments".to_owned(),
            MessageAction::ShowOriginal => "Go to the original message".to_owned(),
            MessageAction::Pin => "Pin".to_owned(),
            MessageAction::Unpin => "Unpin".to_owned(),
            MessageAction::Forward => "Forward…".to_owned(),
            MessageAction::Delete => "Delete".to_owned(),
            MessageAction::Select => "Select".to_owned(),
            MessageAction::Copy => "Copy text".to_owned(),
            MessageAction::CopyLink => "Copy link".to_owned(),
            MessageAction::OpenMedia(kind) => kind.open_label().to_owned(),
            MessageAction::OpenPoll => "Open poll".to_owned(),
            MessageAction::SaveMedia => "Save as…".to_owned(),
            MessageAction::Retry => "Try sending again".to_owned(),
        }
    }

    /// Shortcut shown next to the item, matching the history key map so the
    /// menu also teaches the keyboard.
    pub fn accelerator(self) -> Option<&'static str> {
        match self {
            MessageAction::Reply => Some("r"),
            MessageAction::Edit => Some("e"),
            MessageAction::Delete => Some("Delete"),
            MessageAction::Copy => Some("<Control>c"),
            MessageAction::Forward => Some("f"),
            MessageAction::OpenComments => Some("c"),
            MessageAction::Select => Some("space"),
            MessageAction::OpenMedia(_) | MessageAction::OpenPoll => Some("Return"),
            MessageAction::SaveMedia => Some("<Control>s"),
            MessageAction::Retry => Some("F5"),
            _ => None,
        }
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
            ChatAction::StartSecretChat => "start-secret-chat",
            ChatAction::Delete => "delete",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ChatAction::Archive => "Archive",
            ChatAction::Unarchive => "Unarchive",
            ChatAction::Pin => "Pin to top",
            ChatAction::Unpin => "Unpin from top",
            ChatAction::Mute => "Mute notifications",
            ChatAction::Unmute => "Unmute notifications",
            ChatAction::MarkRead => "Mark as read",
            ChatAction::MarkUnread => "Mark as unread",
            ChatAction::StartSecretChat => "Start secret chat",
            ChatAction::Delete => "Delete chat",
        }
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
            SelectionAction::ClearSelection => "clear-selection",
        }
    }

    /// Counted label ("Forward 3 messages"), the way Unigram's manage panel
    /// counts its buttons.
    pub fn label(self, count: usize) -> String {
        let plural = if count == 1 { "message" } else { "messages" };
        match self {
            SelectionAction::ForwardAll => format!("Forward {count} {plural}…"),
            SelectionAction::DeleteAll => format!("Delete {count} {plural}"),
            SelectionAction::CopyAll => format!("Copy {count} {plural}"),
            SelectionAction::ClearSelection => "Clear selection".to_owned(),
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
}

#[derive(Debug, Clone, Copy)]
pub struct ChatContext {
    pub list: ChatListKey,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_unread: bool,
    pub can_delete: bool,
    /// `secret::can_start_secret_chat` for this row's peer.
    pub can_start_secret_chat: bool,
}

/// What the selection as a whole allows.
#[derive(Debug, Clone, Copy, Default)]
pub struct SelectionContext {
    pub count: usize,
    pub can_forward_all: bool,
    pub can_delete_all: bool,
    pub can_copy_any: bool,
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
    if let Some(kind) = context.media {
        media.push(MessageAction::OpenMedia(kind));
        if context.properties.can_be_saved {
            media.push(MessageAction::SaveMedia);
        }
    }
    groups.push(media);

    // Manage group.
    let mut manage = Vec::new();
    if context.properties.can_be_forwarded {
        manage.push(MessageAction::Forward);
    }
    if context.properties.can_be_pinned {
        manage.push(if context.is_pinned {
            MessageAction::Unpin
        } else {
            MessageAction::Pin
        });
    }
    if matches!(context.sending_state, Some(SendingState::Failed { .. })) {
        manage.push(MessageAction::Retry);
    }
    if context.properties.can_be_deleted() {
        manage.push(MessageAction::Delete);
    }
    manage.push(MessageAction::Select);
    groups.push(manage);

    // Copy group.
    let mut copy = Vec::new();
    if context.has_text || context.has_caption {
        copy.push(MessageAction::Copy);
    }
    if context.properties.can_get_link {
        copy.push(MessageAction::CopyLink);
    }
    groups.push(copy);

    flatten(groups)
}

/// Context menu for a focused chat row. The current list decides whether
/// the move action says Archive or Unarchive; all remaining state comes from
/// TDLib's chat snapshot.
pub fn chat_menu(context: &ChatContext) -> Vec<MenuEntry<ChatAction>> {
    let move_and_pin = match context.list {
        ChatListKey::Main => vec![
            ChatAction::Archive,
            if context.is_pinned {
                ChatAction::Unpin
            } else {
                ChatAction::Pin
            },
        ],
        ChatListKey::Archive => vec![
            ChatAction::Unarchive,
            if context.is_pinned {
                ChatAction::Unpin
            } else {
                ChatAction::Pin
            },
        ],
        ChatListKey::Folder(_) => vec![if context.is_pinned {
            ChatAction::Unpin
        } else {
            ChatAction::Pin
        }],
    };
    let state = vec![
        if context.is_muted {
            ChatAction::Unmute
        } else {
            ChatAction::Mute
        },
        if context.is_unread {
            ChatAction::MarkRead
        } else {
            ChatAction::MarkUnread
        },
    ];
    // Its own group: starting a secret chat opens a *different* conversation,
    // so it must not sit next to the items that act on this one.
    let secret = context
        .can_start_secret_chat
        .then_some(ChatAction::StartSecretChat);
    let delete = context.can_delete.then_some(ChatAction::Delete);
    flatten(vec![
        move_and_pin,
        state,
        secret.into_iter().collect(),
        delete.into_iter().collect(),
    ])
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
    flatten(vec![bulk, vec![SelectionAction::ClearSelection]])
}

/// Joins non-empty groups with one separator between them.
fn flatten<T: Copy>(groups: Vec<Vec<T>>) -> Vec<MenuEntry<T>> {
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

    fn items<T: Copy>(entries: &[MenuEntry<T>]) -> Vec<T> {
        entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Item(a) => Some(*a),
                MenuEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn incoming_text_message_offers_reply_not_edit() {
        let context = MessageContext {
            properties: MessageProperties {
                can_be_replied: true,
                can_be_forwarded: true,
                can_be_deleted_only_for_self: true,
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
                MessageAction::Delete,
                MessageAction::Select,
                MessageAction::Copy,
            ]
        );
    }

    #[test]
    fn properties_gate_every_action() {
        // Nothing permitted: only "Select" survives, because selecting is a
        // client-side state and never a server permission.
        let actions = items(&message_menu(&MessageContext::default()));
        assert_eq!(actions, vec![MessageAction::Select]);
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
                MessageAction::Select,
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
        assert_eq!(menu.last(), Some(&MenuEntry::Item(MessageAction::CopyLink)));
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
            vec![MessageAction::OpenComments, MessageAction::Select]
        );
        context.comment_count = None;
        assert!(!items(&message_menu(&context)).contains(&MessageAction::OpenComments));
    }

    #[test]
    fn chat_menu_reflects_list_and_server_state() {
        let menu = chat_menu(&ChatContext {
            list: ChatListKey::Archive,
            is_pinned: true,
            is_muted: true,
            is_unread: false,
            can_delete: true,
            can_start_secret_chat: false,
        });
        assert_eq!(
            items(&menu),
            vec![
                ChatAction::Unarchive,
                ChatAction::Unpin,
                ChatAction::Unmute,
                ChatAction::MarkUnread,
                ChatAction::Delete,
            ]
        );
        assert!(ChatAction::Delete.is_destructive());
    }

    // -- Attach ----------------------------------------------------------

    #[test]
    fn the_attach_menu_lists_only_what_the_chat_allows() {
        let all = AttachRights {
            photo: true,
            document: true,
            poll: true,
        };
        assert_eq!(
            attach_menu(all),
            vec![
                MenuEntry::Item(AttachAction::Photo),
                MenuEntry::Item(AttachAction::File),
                MenuEntry::Separator,
                MenuEntry::Item(AttachAction::Poll),
            ]
        );

        let files_only = AttachRights {
            photo: false,
            document: true,
            poll: false,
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
}
