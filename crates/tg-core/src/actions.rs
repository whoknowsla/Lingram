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

use crate::types::{MediaKind, MessageProperties, SendingState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
    Reply,
    Edit,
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
    SaveMedia,
    /// Retry a failed send.
    Retry,
}

/// Selection-mode actions ("delete all", "forward all").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    ForwardAll,
    DeleteAll,
    CopyAll,
    ClearSelection,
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
            MessageAction::ShowOriginal => "show-original",
            MessageAction::Pin => "pin",
            MessageAction::Unpin => "unpin",
            MessageAction::Forward => "forward",
            MessageAction::Delete => "delete",
            MessageAction::Select => "select",
            MessageAction::Copy => "copy",
            MessageAction::CopyLink => "copy-link",
            MessageAction::OpenMedia(_) => "open-media",
            MessageAction::SaveMedia => "save-media",
            MessageAction::Retry => "retry",
        }
    }

    pub fn label(self) -> String {
        match self {
            MessageAction::Reply => "Reply".to_owned(),
            MessageAction::Edit => "Edit".to_owned(),
            MessageAction::ShowOriginal => "Go to the original message".to_owned(),
            MessageAction::Pin => "Pin".to_owned(),
            MessageAction::Unpin => "Unpin".to_owned(),
            MessageAction::Forward => "Forward…".to_owned(),
            MessageAction::Delete => "Delete".to_owned(),
            MessageAction::Select => "Select".to_owned(),
            MessageAction::Copy => "Copy text".to_owned(),
            MessageAction::CopyLink => "Copy link".to_owned(),
            MessageAction::OpenMedia(kind) => kind.open_label().to_owned(),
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
            MessageAction::Select => Some("space"),
            MessageAction::OpenMedia(_) => Some("Return"),
            MessageAction::SaveMedia => Some("<Control>s"),
            MessageAction::Retry => Some("F5"),
            _ => None,
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, MessageAction::Delete)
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
    pub has_reply_target: bool,
    pub sending_state: Option<SendingState>,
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
    if context.has_reply_target {
        compose.push(MessageAction::ShowOriginal);
    }
    groups.push(compose);

    // Media group, first among the "do something with it" actions because
    // opening is what the user came for on a photo or a voice message.
    let mut media = Vec::new();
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
}
