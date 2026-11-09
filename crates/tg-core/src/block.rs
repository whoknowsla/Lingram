//! Blocking someone, kept out of the widget layer.
//!
//! Telegram's block is per *sender*, not per chat: TDLib takes a
//! `MessageSender` in `setMessageSenderBlockList` and reports the answer back
//! on the chat as `chat.block_list` (and again on `updateChatBlockList`).
//! Unigram asks the same three questions this module answers — may this peer
//! be blocked at all, is the entry point a block or an unblock, and what does
//! it say — in `ProfileHeader.ChatFlyout` and `DialogViewModel.Unblock`.
//!
//! Two rules are ported rather than invented:
//!
//! - **Only a person can be blocked from here.** Unigram offers the item on a
//!   private or secret chat, never on a group or channel row, and never on
//!   oneself (`userId != ClientService.Options.MyId`). Blocking a group's
//!   sender is a different surface Telegram reaches from a message, and
//!   offering it on a chat row would send TDLib a `messageSenderChat` the
//!   user never asked for.
//! - **A bot is blocked in the bot's words.** Unigram's same item reads
//!   "Block Bot" / "Restart Bot" (`Strings.BotStop` / `Strings.BotRestart`)
//!   rather than "Block user", because stopping a bot is how Telegram
//!   describes it everywhere else.

use crate::types::{BlockList, ChatKind, UserId};

/// Whether this chat's peer can be blocked from this client's chat and
/// profile surfaces.
///
/// A group, a channel and Saved Messages answer `false`, so the menu item is
/// absent rather than present and refused. Every kind of person answers
/// `true` — a bot, and a deleted account too: TDLib accepts both, and
/// Unigram's flyout excludes neither. Bot-ness changes only the wording,
/// which is [`crate::actions::ChatAction`]'s job.
///
/// Until the `my_id` option has arrived (`0`), nobody is offered: Saved
/// Messages cannot yet be told apart from another person's chat, and a block
/// sent for one's own account is worse than an entry that appears a moment
/// later.
///
/// A peer id of `0` is refused too. It is not a state that settles: TDLib
/// always names the user of a private or secret chat, so a 0 there is an
/// answer `ChatKind::parse` could not read, and blocking it would send
/// `messageSenderUser { user_id: 0 }` — nobody the user chose.
pub fn can_block(kind: &ChatKind, my_id: UserId) -> bool {
    let user_id = match kind {
        ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => *user_id,
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => return false,
    };
    my_id != 0 && user_id != 0 && user_id != my_id
}

/// Whether the peer's block list stops messages and calls. A stories-only
/// block leaves the conversation alone, which is why this is not a boolean
/// on the wire.
///
/// Every list is named, so a new one cannot answer "messages flow" by
/// default: whether it stops them has to be decided where it is added.
pub fn blocks_messaging(list: Option<BlockList>) -> bool {
    match list {
        Some(BlockList::Main) => true,
        Some(BlockList::Stories) | None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: UserId = 1;

    #[test]
    fn a_person_can_be_blocked_in_a_private_or_secret_chat() {
        assert!(can_block(&ChatKind::Private { user_id: 7 }, ME));
        assert!(can_block(
            &ChatKind::Secret {
                user_id: 7,
                secret_chat_id: 3,
            },
            ME
        ));
    }

    #[test]
    fn oneself_and_groups_are_never_offered() {
        assert!(!can_block(&ChatKind::Private { user_id: ME }, ME));
        assert!(!can_block(&ChatKind::Private { user_id: 0 }, ME));
        assert!(!can_block(&ChatKind::BasicGroup, ME));
        assert!(!can_block(&ChatKind::Supergroup { is_channel: true }, ME));
        assert!(!can_block(&ChatKind::Supergroup { is_channel: false }, ME));
    }

    #[test]
    fn nobody_is_offered_before_the_own_id_is_known() {
        // Saved Messages is `Private { user_id: my_id }`; with `my_id` still
        // unknown it would otherwise look like anyone else's chat.
        assert!(!can_block(&ChatKind::Private { user_id: 7 }, 0));
        assert!(!can_block(
            &ChatKind::Secret {
                user_id: 7,
                secret_chat_id: 3,
            },
            0
        ));
    }

    #[test]
    fn only_the_main_list_stops_messaging() {
        assert!(blocks_messaging(Some(BlockList::Main)));
        assert!(!blocks_messaging(Some(BlockList::Stories)));
        assert!(!blocks_messaging(None));
    }
}
