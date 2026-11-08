//! Secret-chat decisions, kept out of the widget layer.
//!
//! Three questions live here: whether a secret chat may be started with a
//! given peer, whether the one on screen can carry a message yet, and which
//! self-destruct timers the user is offered. All three are Unigram's rules;
//! the port cites where.

use crate::types::{ChatKind, SecretChatState, UserId, UserKind};

/// The self-destruct timers Telegram offers inside a secret chat, in seconds,
/// with 0 meaning off. Ported verbatim from Unigram's
/// `ChatTtlPopup(ChatTtlType.Secret)` (`Views/Popups/ChatTtlPopup.xaml.cs`):
/// every second up to fifteen, then 30 s, a minute, an hour, a day, a week.
/// The fine-grained end is the point — a secret chat is where "burn this in
/// two seconds" is a real request.
///
/// Strictly ascending, like [`CHAT_AUTO_DELETE_OPTIONS`]: that is what lets
/// [`self_destruct_options_for`] put a timer set elsewhere in its place, and
/// a list out of order does not compile.
pub const SECRET_SELF_DESTRUCT_OPTIONS: [i64; 21] = [
    0,
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
    10,
    11,
    12,
    13,
    14,
    15,
    30,
    60,
    60 * 60,
    60 * 60 * 24,
    60 * 60 * 24 * 7,
];

/// The auto-delete timers an ordinary chat offers (`ChatTtlType.Normal`):
/// off, a day, a week. Telegram has no sub-minute timer outside a secret
/// chat, so offering one would promise something the server will not do.
/// Strictly ascending, as [`SECRET_SELF_DESTRUCT_OPTIONS`] is.
pub const CHAT_AUTO_DELETE_OPTIONS: [i64; 3] = [0, 60 * 60 * 24, 60 * 60 * 24 * 7];

/// Whether `options` only ever goes up.
const fn strictly_ascending(options: &[i64]) -> bool {
    let mut i = 1;
    while i < options.len() {
        if options[i - 1] >= options[i] {
            return false;
        }
        i += 1;
    }
    true
}

// The in-order insert in `self_destruct_options_for` depends on these: an
// edit that breaks the order breaks the build instead of putting a timer
// set elsewhere in the wrong place on the drop-down.
const _: () = assert!(strictly_ascending(&SECRET_SELF_DESTRUCT_OPTIONS));
const _: () = assert!(strictly_ascending(&CHAT_AUTO_DELETE_OPTIONS));

/// The timers to offer for a chat of this kind.
pub fn self_destruct_options(kind: &ChatKind) -> &'static [i64] {
    match kind {
        ChatKind::Secret { .. } => &SECRET_SELF_DESTRUCT_OPTIONS,
        _ => &CHAT_AUTO_DELETE_OPTIONS,
    }
}

/// The timers to offer, given the one the chat already has.
///
/// Another client — an Android phone, a different desktop — can set a timer
/// this list does not contain, and Telegram's own auto-delete settings offer
/// values (a month, a year) that Unigram's per-chat popup does not. Such a
/// value is inserted in order rather than dropped: a drop-down that shows
/// "Off" while messages are quietly being deleted is the one outcome worth
/// designing against, and the user must be able to see the timer that is
/// running before deciding to turn it off.
pub fn self_destruct_options_for(kind: &ChatKind, current_seconds: i64) -> Vec<i64> {
    let mut options = self_destruct_options(kind).to_vec();
    // Both lists are strictly ascending (asserted beside them), which is
    // what the search for the unlisted value's place relies on.
    if let Err(at) = options.binary_search(&current_seconds) {
        if current_seconds > 0 {
            options.insert(at, current_seconds);
        }
    }
    options
}

/// The index of the entry a timer of `seconds` selects. `None` when
/// `options` does not hold `seconds` — a list not built by
/// [`self_destruct_options_for`], or built for a different timer; the caller
/// then has no honest entry to select and must not pick a neighbour. A
/// negative value is no timer at all, which is "Off".
pub fn self_destruct_index(options: &[i64], seconds: i64) -> Option<usize> {
    let seconds = seconds.max(0);
    options.iter().position(|option| *option == seconds)
}

/// Whether a secret chat can be started with this peer. Unigram offers the
/// entry only on a private chat (`ProfileViewModel.CreateSecretChat` matches
/// `ChatTypePrivate`); a secret chat with oneself, with a bot, or with a
/// deleted account is not something Telegram supports, so the item is not
/// shown rather than shown and refused. Until the peer's user record and the
/// account's own id have arrived, neither can be ruled out, so the entry
/// waits for them rather than appearing and being refused.
pub fn can_start_secret_chat(kind: &ChatKind, peer: Option<UserKind>, my_id: UserId) -> bool {
    let ChatKind::Private { user_id } = kind else {
        return false;
    };
    if *user_id == 0 || my_id == 0 || *user_id == my_id {
        return false;
    }
    matches!(peer, Some(UserKind::Regular))
}

/// Whether messages can be sent into a secret chat in this state. Only a
/// ready chat has a key; `Pending` is still waiting for the other device and
/// `Closed` is over. The conversation builds no message box when this is
/// false — a tab stop on a box whose send would fail is worse than no box.
pub fn can_send_in_secret_chat(state: Option<SecretChatState>) -> bool {
    // A secret chat whose `updateSecretChat` has not arrived is treated as
    // not ready: the pessimistic answer costs a redraw, the optimistic one
    // costs a message the user believes was sent.
    matches!(state, Some(SecretChatState::Ready))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: ChatKind = ChatKind::Secret {
        user_id: 7,
        secret_chat_id: 1,
    };
    const PRIVATE: ChatKind = ChatKind::Private { user_id: 7 };

    #[test]
    fn secret_chats_offer_the_second_by_second_timers() {
        let options = self_destruct_options(&SECRET);
        assert_eq!(options.first(), Some(&0));
        assert!(options.contains(&1), "a one-second burn must be offered");
        assert!(options.contains(&15));
        assert_eq!(options.last(), Some(&(60 * 60 * 24 * 7)));
    }

    #[test]
    fn ordinary_chats_offer_only_what_telegram_supports() {
        let options = self_destruct_options(&PRIVATE);
        assert_eq!(options, &[0, 60 * 60 * 24, 60 * 60 * 24 * 7]);
        assert!(!options.contains(&1));
    }

    #[test]
    fn an_unknown_timer_selects_nothing_rather_than_a_neighbour() {
        let options = self_destruct_options(&SECRET);
        assert_eq!(self_destruct_index(options, 0), Some(0));
        assert_eq!(self_destruct_index(options, 30), Some(16));
        assert_eq!(self_destruct_index(options, 45), None);
        // A negative value from upstream is "Off", not nothing.
        let built = self_destruct_options_for(&PRIVATE, -5);
        assert_eq!(self_destruct_index(&built, -5), Some(0));
    }

    /// The in-order insert relies on the lists being ascending; the lists
    /// are checked when the crate compiles, and this checks the check.
    #[test]
    fn the_order_check_refuses_a_list_out_of_order() {
        assert!(strictly_ascending(&SECRET_SELF_DESTRUCT_OPTIONS));
        assert!(strictly_ascending(&CHAT_AUTO_DELETE_OPTIONS));
        assert!(strictly_ascending(&[]));
        assert!(!strictly_ascending(&[0, 30, 15]));
        // A repeated entry is two drop-down rows for one timer.
        assert!(!strictly_ascending(&[0, 60, 60]));
    }

    /// A timer another client set must be visible, in order, and selectable —
    /// otherwise the drop-down reads "Off" while messages are being deleted.
    #[test]
    fn a_timer_set_elsewhere_is_added_to_the_list_in_order() {
        let options = self_destruct_options_for(&PRIVATE, 60 * 60 * 24 * 31);
        assert_eq!(
            options,
            vec![0, 60 * 60 * 24, 60 * 60 * 24 * 7, 60 * 60 * 24 * 31]
        );
        assert_eq!(self_destruct_index(&options, 60 * 60 * 24 * 31), Some(3));

        // Between two existing entries, not appended.
        let options = self_destruct_options_for(&PRIVATE, 60 * 60 * 24 * 3);
        assert_eq!(
            options,
            vec![0, 60 * 60 * 24, 60 * 60 * 24 * 3, 60 * 60 * 24 * 7]
        );

        // A value already on the list is not duplicated, and "off" is not
        // an extra entry.
        assert_eq!(
            self_destruct_options_for(&PRIVATE, 60 * 60 * 24),
            self_destruct_options(&PRIVATE)
        );
        assert_eq!(
            self_destruct_options_for(&PRIVATE, 0),
            self_destruct_options(&PRIVATE)
        );
    }

    #[test]
    fn secret_chats_start_only_from_a_private_chat_with_another_person() {
        assert!(can_start_secret_chat(&PRIVATE, Some(UserKind::Regular), 1));
        // Not until the person is known to be a person, and the account
        // knows who it is.
        assert!(!can_start_secret_chat(&PRIVATE, None, 1));
        assert!(!can_start_secret_chat(&PRIVATE, Some(UserKind::Regular), 0));
        // Oneself, a bot, a deleted account, and any non-private chat.
        assert!(!can_start_secret_chat(&PRIVATE, Some(UserKind::Regular), 7));
        assert!(!can_start_secret_chat(&PRIVATE, Some(UserKind::Bot), 1));
        assert!(!can_start_secret_chat(&PRIVATE, Some(UserKind::Deleted), 1));
        assert!(!can_start_secret_chat(&SECRET, None, 1));
        assert!(!can_start_secret_chat(&ChatKind::BasicGroup, None, 1));
        assert!(!can_start_secret_chat(
            &ChatKind::Private { user_id: 0 },
            None,
            1
        ));
    }

    #[test]
    fn only_a_ready_secret_chat_takes_messages() {
        assert!(can_send_in_secret_chat(Some(SecretChatState::Ready)));
        assert!(!can_send_in_secret_chat(Some(SecretChatState::Pending)));
        assert!(!can_send_in_secret_chat(Some(SecretChatState::Closed)));
        assert!(!can_send_in_secret_chat(None));
    }
}
