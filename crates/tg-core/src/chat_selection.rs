//! Choosing several chats in the chat list and acting on all of them at once.
//!
//! The mode itself is [`crate::selection::Selection`], the same set the
//! message history keeps; this module decides what the chosen chats can have
//! done to them. Every entry of the menu says how many chats it will change
//! ("Mute 3 chats"), and acts only on the chats it would change: muting a
//! selection that is partly muted already mutes the rest, and leaves the muted
//! ones as they were. A mixed selection therefore offers both directions —
//! Mute *and* Unmute — instead of guessing which one the user meant.

use crate::actions::{flatten_groups, MenuEntry};
use crate::types::{ChatId, ChatKind, ChatListKey};
use tg_i18n::t;

/// What the chat-selection menu needs to know about one chosen chat, read
/// from the store when the menu is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedChat {
    pub id: ChatId,
    pub kind: ChatKind,
    /// Pinned in the list the selection was made in.
    pub is_pinned: bool,
    pub is_muted: bool,
    /// Has unread messages, mentions or reactions, or is marked as unread:
    /// what the single-chat menu's Mark as read acts on.
    pub is_unread: bool,
    /// `chat.can_be_deleted_only_for_self || chat.can_be_deleted_for_all_users`.
    pub can_be_deleted: bool,
    pub is_saved_messages: bool,
    /// Not Saved Messages nor Telegram's service notifications, which TDLib
    /// refuses to move to the archive.
    pub can_be_archived: bool,
}

/// One entry of the menu shown while chats are selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatSelectionAction {
    Archive,
    Unarchive,
    Pin,
    Unpin,
    Mute,
    Unmute,
    MarkRead,
    MarkUnread,
    /// Removes the messages and keeps the chat in the list.
    ClearHistory,
    /// Deletes private chats for this account only, and leaves groups and
    /// channels, as the single-chat Delete does without its "also for them"
    /// box: one question cannot fairly ask that about several people.
    Delete,
    ClearSelection,
}

impl ChatSelectionAction {
    pub const ALL: [ChatSelectionAction; 11] = [
        ChatSelectionAction::Archive,
        ChatSelectionAction::Unarchive,
        ChatSelectionAction::Pin,
        ChatSelectionAction::Unpin,
        ChatSelectionAction::Mute,
        ChatSelectionAction::Unmute,
        ChatSelectionAction::MarkRead,
        ChatSelectionAction::MarkUnread,
        ChatSelectionAction::ClearHistory,
        ChatSelectionAction::Delete,
        ChatSelectionAction::ClearSelection,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ChatSelectionAction::Archive => "archive-selected",
            ChatSelectionAction::Unarchive => "unarchive-selected",
            ChatSelectionAction::Pin => "pin-selected",
            ChatSelectionAction::Unpin => "unpin-selected",
            ChatSelectionAction::Mute => "mute-selected",
            ChatSelectionAction::Unmute => "unmute-selected",
            ChatSelectionAction::MarkRead => "mark-read-selected",
            ChatSelectionAction::MarkUnread => "mark-unread-selected",
            ChatSelectionAction::ClearHistory => "clear-history-selected",
            ChatSelectionAction::Delete => "delete-selected",
            ChatSelectionAction::ClearSelection => "clear-chat-selection",
        }
    }

    pub fn from_id(id: &str) -> Option<ChatSelectionAction> {
        ChatSelectionAction::ALL
            .into_iter()
            .find(|action| action.id() == id)
    }

    /// The entry's label, counting the chats it changes.
    pub fn label(self, count: usize) -> String {
        match self {
            ChatSelectionAction::Archive => t!("core-chats-archive", count = count),
            ChatSelectionAction::Unarchive => t!("core-chats-unarchive", count = count),
            ChatSelectionAction::Pin => t!("core-chats-pin", count = count),
            ChatSelectionAction::Unpin => t!("core-chats-unpin", count = count),
            ChatSelectionAction::Mute => t!("core-chats-mute", count = count),
            ChatSelectionAction::Unmute => t!("core-chats-unmute", count = count),
            ChatSelectionAction::MarkRead => t!("core-chats-mark-read", count = count),
            ChatSelectionAction::MarkUnread => t!("core-chats-mark-unread", count = count),
            ChatSelectionAction::ClearHistory => t!("core-chats-clear-history", count = count),
            ChatSelectionAction::Delete => t!("core-chats-delete", count = count),
            ChatSelectionAction::ClearSelection => t!("core-chats-clear-selection"),
        }
    }

    /// Asks before it is carried out: these cannot be undone.
    pub fn needs_confirmation(self) -> bool {
        matches!(
            self,
            ChatSelectionAction::ClearHistory | ChatSelectionAction::Delete
        )
    }

    pub fn is_destructive(self) -> bool {
        self.needs_confirmation()
    }
}

/// The chosen chats `action` would change, in the order given.
///
/// * Archive and Unarchive move every chat, and exist only in the list they
///   move out of: the main list archives, the archive brings back, and a
///   folder — which holds chats from both — offers neither, as the
///   single-chat menu does.
/// * Pin, Mute and Mark as read act on the chats not yet in that state, and
///   their opposites on the chats that are. Saved Messages has no
///   notifications to mute.
/// * Mark as unread acts on chats with nothing unread: a chat with unread
///   messages is unread already, and its counter cannot be raised.
/// * Clear history and Delete act on what TDLib says may be deleted. History
///   is cleared only in private chats, secret chats and basic groups: a
///   supergroup's or channel's messages are not this account's to remove,
///   and Delete leaves those instead.
pub fn targets(
    action: ChatSelectionAction,
    list: ChatListKey,
    chats: &[SelectedChat],
) -> Vec<ChatId> {
    let pick = |keep: &dyn Fn(&SelectedChat) -> bool| -> Vec<ChatId> {
        chats
            .iter()
            .filter(|chat| keep(chat))
            .map(|chat| chat.id)
            .collect()
    };
    match action {
        ChatSelectionAction::Archive if list == ChatListKey::Main => {
            pick(&|chat| chat.can_be_archived)
        }
        ChatSelectionAction::Unarchive if list == ChatListKey::Archive => pick(&|_| true),
        ChatSelectionAction::Archive | ChatSelectionAction::Unarchive => Vec::new(),
        ChatSelectionAction::Pin => pick(&|chat| !chat.is_pinned),
        ChatSelectionAction::Unpin => pick(&|chat| chat.is_pinned),
        ChatSelectionAction::Mute => pick(&|chat| !chat.is_muted && !chat.is_saved_messages),
        ChatSelectionAction::Unmute => pick(&|chat| chat.is_muted),
        ChatSelectionAction::MarkRead => pick(&|chat| chat.is_unread),
        ChatSelectionAction::MarkUnread => pick(&|chat| !chat.is_unread),
        ChatSelectionAction::ClearHistory => pick(&|chat| {
            chat.can_be_deleted
                && matches!(
                    chat.kind,
                    ChatKind::Private { .. } | ChatKind::Secret { .. } | ChatKind::BasicGroup
                )
        }),
        ChatSelectionAction::Delete => pick(&|chat| chat.can_be_deleted),
        ChatSelectionAction::ClearSelection => Vec::new(),
    }
}

/// The menu shown while chats are selected: every action that would change at
/// least one of them, then Clear selection. Empty when nothing is selected.
pub fn chat_selection_menu(
    list: ChatListKey,
    chats: &[SelectedChat],
) -> Vec<MenuEntry<ChatSelectionAction>> {
    if chats.is_empty() {
        return Vec::new();
    }
    let offered = |actions: &[ChatSelectionAction]| -> Vec<ChatSelectionAction> {
        actions
            .iter()
            .copied()
            .filter(|action| !targets(*action, list, chats).is_empty())
            .collect()
    };
    use ChatSelectionAction as A;
    flatten_groups(vec![
        offered(&[A::Archive, A::Unarchive, A::Pin, A::Unpin]),
        offered(&[A::Mute, A::Unmute, A::MarkRead, A::MarkUnread]),
        offered(&[A::ClearHistory, A::Delete]),
        vec![A::ClearSelection],
    ])
}

/// How a bulk action went, for the one sentence that reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkOutcome {
    pub done: usize,
    pub failed: usize,
    /// The first refusal's reason, when there was one.
    pub first_error: Option<String>,
}

impl BulkOutcome {
    pub fn new() -> BulkOutcome {
        BulkOutcome {
            done: 0,
            failed: 0,
            first_error: None,
        }
    }

    pub fn record<E: std::fmt::Display>(&mut self, result: Result<(), E>) {
        match result {
            Ok(()) => self.done += 1,
            Err(error) => {
                self.failed += 1;
                if self.first_error.is_none() {
                    self.first_error = Some(error.to_string());
                }
            }
        }
    }

    /// Whether anything was refused: then the report is urgent, because the
    /// rows alone do not show which chats were left as they were.
    pub fn has_failures(&self) -> bool {
        self.failed > 0
    }

    /// The sentence said once the action is over: what was done, and what
    /// was refused with the first reason given.
    pub fn sentence(&self, action: ChatSelectionAction) -> String {
        let done = match action {
            ChatSelectionAction::Archive => t!("core-chats-archived", count = self.done),
            ChatSelectionAction::Unarchive => t!("core-chats-unarchived", count = self.done),
            ChatSelectionAction::Pin => t!("core-chats-pinned", count = self.done),
            ChatSelectionAction::Unpin => t!("core-chats-unpinned", count = self.done),
            ChatSelectionAction::Mute => t!("core-chats-muted", count = self.done),
            ChatSelectionAction::Unmute => t!("core-chats-unmuted", count = self.done),
            ChatSelectionAction::MarkRead => t!("core-chats-marked-read", count = self.done),
            ChatSelectionAction::MarkUnread => t!("core-chats-marked-unread", count = self.done),
            ChatSelectionAction::ClearHistory => t!("core-chats-cleared", count = self.done),
            ChatSelectionAction::Delete => t!("core-chats-deleted", count = self.done),
            ChatSelectionAction::ClearSelection => String::new(),
        };
        match &self.first_error {
            None => done,
            Some(error) => {
                let failed = t!(
                    "core-chats-failed",
                    count = self.failed,
                    error = error.as_str()
                );
                if self.done == 0 {
                    failed
                } else {
                    format!("{done}. {failed}")
                }
            }
        }
    }
}

impl Default for BulkOutcome {
    fn default() -> Self {
        BulkOutcome::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: ChatId) -> SelectedChat {
        SelectedChat {
            id,
            kind: ChatKind::Private { user_id: id },
            is_pinned: false,
            is_muted: false,
            is_unread: false,
            can_be_deleted: true,
            is_saved_messages: false,
            can_be_archived: true,
        }
    }

    fn actions(entries: &[MenuEntry<ChatSelectionAction>]) -> Vec<ChatSelectionAction> {
        MenuEntry::actions(entries)
    }

    #[test]
    fn nothing_selected_offers_nothing() {
        assert!(chat_selection_menu(ChatListKey::Main, &[]).is_empty());
    }

    #[test]
    fn a_mixed_selection_offers_both_directions_each_counting_its_own_chats() {
        let muted = SelectedChat {
            is_muted: true,
            is_pinned: true,
            ..chat(1)
        };
        let loud = chat(2);
        let chats = [muted, loud];
        let offered = actions(&chat_selection_menu(ChatListKey::Main, &chats));
        for action in [
            ChatSelectionAction::Pin,
            ChatSelectionAction::Unpin,
            ChatSelectionAction::Mute,
            ChatSelectionAction::Unmute,
        ] {
            assert!(offered.contains(&action), "{action:?} offered");
        }
        assert_eq!(
            targets(ChatSelectionAction::Mute, ChatListKey::Main, &chats),
            vec![2]
        );
        assert_eq!(
            targets(ChatSelectionAction::Unmute, ChatListKey::Main, &chats),
            vec![1]
        );
    }

    #[test]
    fn archiving_belongs_to_the_list_it_moves_out_of() {
        let chats = [chat(1), chat(2)];
        let main = actions(&chat_selection_menu(ChatListKey::Main, &chats));
        assert!(main.contains(&ChatSelectionAction::Archive));
        assert!(!main.contains(&ChatSelectionAction::Unarchive));
        let archive = actions(&chat_selection_menu(ChatListKey::Archive, &chats));
        assert!(archive.contains(&ChatSelectionAction::Unarchive));
        assert!(!archive.contains(&ChatSelectionAction::Archive));
        let folder = actions(&chat_selection_menu(ChatListKey::Folder(3), &chats));
        assert!(!folder.contains(&ChatSelectionAction::Archive));
        assert!(!folder.contains(&ChatSelectionAction::Unarchive));
    }

    #[test]
    fn chats_telegram_will_not_archive_are_left_out() {
        let saved = SelectedChat {
            can_be_archived: false,
            ..chat(1)
        };
        assert_eq!(
            targets(
                ChatSelectionAction::Archive,
                ChatListKey::Main,
                &[saved, chat(2)]
            ),
            vec![2]
        );
    }

    #[test]
    fn saved_messages_is_never_muted() {
        let saved = SelectedChat {
            is_saved_messages: true,
            ..chat(1)
        };
        assert!(targets(
            ChatSelectionAction::Mute,
            ChatListKey::Main,
            std::slice::from_ref(&saved)
        )
        .is_empty());
        assert!(!actions(&chat_selection_menu(ChatListKey::Main, &[saved]))
            .contains(&ChatSelectionAction::Mute));
    }

    #[test]
    fn history_is_cleared_only_where_it_is_this_accounts_to_clear() {
        let channel = SelectedChat {
            kind: ChatKind::Supergroup { is_channel: true },
            ..chat(1)
        };
        let group = SelectedChat {
            kind: ChatKind::BasicGroup,
            ..chat(2)
        };
        let protected = SelectedChat {
            can_be_deleted: false,
            ..chat(3)
        };
        let chats = [channel, group, protected];
        assert_eq!(
            targets(ChatSelectionAction::ClearHistory, ChatListKey::Main, &chats),
            vec![2]
        );
        assert_eq!(
            targets(ChatSelectionAction::Delete, ChatListKey::Main, &chats),
            vec![1, 2]
        );
    }

    #[test]
    fn read_state_is_offered_by_what_each_chat_shows() {
        let unread = SelectedChat {
            is_unread: true,
            ..chat(1)
        };
        let read = chat(2);
        let chats = [unread, read];
        assert_eq!(
            targets(ChatSelectionAction::MarkRead, ChatListKey::Main, &chats),
            vec![1]
        );
        assert_eq!(
            targets(ChatSelectionAction::MarkUnread, ChatListKey::Main, &chats),
            vec![2]
        );
    }

    #[test]
    fn clear_selection_closes_every_menu_and_ids_round_trip() {
        let menu = chat_selection_menu(ChatListKey::Main, &[chat(1)]);
        assert_eq!(
            actions(&menu).last(),
            Some(&ChatSelectionAction::ClearSelection)
        );
        for action in ChatSelectionAction::ALL {
            assert_eq!(ChatSelectionAction::from_id(action.id()), Some(action));
        }
    }

    #[test]
    fn an_outcome_says_what_was_done_and_what_was_refused() {
        let mut outcome = BulkOutcome::new();
        outcome.record::<String>(Ok(()));
        outcome.record::<String>(Ok(()));
        assert!(!outcome.has_failures());
        assert_eq!(
            outcome.sentence(ChatSelectionAction::Archive),
            "Archived 2 chats"
        );
        outcome.record(Err("CHAT_INVALID"));
        assert!(outcome.has_failures());
        assert_eq!(
            outcome.sentence(ChatSelectionAction::Archive),
            "Archived 2 chats. 1 chat could not be changed: CHAT_INVALID"
        );
        let mut refused = BulkOutcome::new();
        refused.record(Err("PINNED_DIALOGS_TOO_MUCH"));
        assert_eq!(
            refused.sentence(ChatSelectionAction::Pin),
            "1 chat could not be changed: PINNED_DIALOGS_TOO_MUCH"
        );
    }
}
