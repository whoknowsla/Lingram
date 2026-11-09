//! Visual identity of a chat or a sender: which of Telegram's seven colours
//! paints its avatar and its name.
//!
//! Purely visual — nothing here reaches the accessibility tree — but it is a
//! decision, so it lives here rather than in a GTK callback, and every client
//! agrees with it: TDLib gives a peer with no colour of its own the accent
//! colour `id % 7` (`AccentColorId(UserId)`, `AccentColorId(ChatId)`,
//! `AccentColorId(ChannelId)` in td/telegram/AccentColorId.cpp), counted from
//! the peer's own identifier rather than from the chat identifier that wraps
//! it. Following the same rule means a person's avatar here is the colour it
//! is on their phone.

use crate::types::{Chat, ChatId, ChatKind};

/// The number of built-in accent colours: red, orange, violet, green, cyan,
/// blue and pink, in TDLib's order.
pub const PEER_COLORS: usize = 7;

/// TDLib's chat identifier for a supergroup or channel is
/// `-1000000000000 - channel_id`.
const CHANNEL_ID_OFFSET: i64 = 1_000_000_000_000;

/// A secret chat's identifier is `-2000000000000 + secret_chat_id`, and says
/// nothing about the person in it.
const SECRET_CHAT_ID_ZERO: i64 = -2_000_000_000_000;

/// The colour of a peer, from its own identifier: a user's id, a basic
/// group's id or a channel's id.
///
/// Those are all positive, and on them `rem_euclid` and TDLib's C++ `%`
/// agree. A negative argument still gets a colour in range, but not one any
/// other client shows: it is a chat identifier passed by mistake, which
/// [`peer_color_of_chat_id`] unwraps first.
pub fn peer_color(peer_id: i64) -> usize {
    peer_id.rem_euclid(PEER_COLORS as i64) as usize
}

/// The colour of whoever a chat identifier names, unwrapping TDLib's chat
/// identifier encoding back to the peer's own identifier first.
///
/// A secret chat's identifier names no peer; with the `Chat` at hand,
/// [`chat_color`] gives it its person's colour. Without it, the secret chat's
/// own number is used, which is at least stable.
///
/// Any `i64` is accepted: the unwrapping is done in `i128`, so an identifier
/// outside TDLib's ranges gets a colour instead of an overflow.
pub fn peer_color_of_chat_id(chat_id: ChatId) -> usize {
    let chat_id = i128::from(chat_id);
    let secret = chat_id - i128::from(SECRET_CHAT_ID_ZERO);
    let peer = if (i128::from(i32::MIN)..=i128::from(i32::MAX)).contains(&secret) {
        secret
    } else if chat_id <= -i128::from(CHANNEL_ID_OFFSET) {
        -chat_id - i128::from(CHANNEL_ID_OFFSET)
    } else {
        chat_id.abs()
    };
    peer.rem_euclid(PEER_COLORS as i128) as usize
}

/// The colour of a chat's avatar. A secret chat takes its peer's colour, so
/// the two chats with one person look like the same person.
///
/// A peer id of 0 is one TDLib's answer did not carry: it falls back to the
/// chat identifier like the group ids below, rather than painting every such
/// chat the colour of user 0.
pub fn chat_color(chat: &Chat) -> usize {
    if let Some(user_id) = chat.kind.peer_user_id().filter(|id| *id != 0) {
        return peer_color(user_id);
    }
    match chat.kind {
        ChatKind::Supergroup { .. } if chat.supergroup_id != 0 => peer_color(chat.supergroup_id),
        ChatKind::BasicGroup if chat.basic_group_id != 0 => peer_color(chat.basic_group_id),
        _ => peer_color_of_chat_id(chat.id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_tdlib_default_accent_rule() {
        assert_eq!(peer_color(7), 0);
        assert_eq!(peer_color(12), 5);
        // Never negative, whatever the sign of the identifier.
        assert_eq!(peer_color(-1), 6);
    }

    #[test]
    fn chat_identifiers_unwrap_to_the_peer() {
        // A channel with id 1234567 is chat -1001234567.
        assert_eq!(
            peer_color_of_chat_id(-1_000_001_234_567),
            peer_color(1_234_567)
        );
        // A basic group with id 42 is chat -42.
        assert_eq!(peer_color_of_chat_id(-42), peer_color(42));
        // A user's private chat has the user's id.
        assert_eq!(peer_color_of_chat_id(99), peer_color(99));
        // A secret chat's identifier is not a channel's.
        // Secret chat 10 is chat -1999999999990.
        assert_eq!(peer_color_of_chat_id(-1_999_999_999_990), peer_color(10));
    }

    #[test]
    fn every_colour_is_in_range() {
        for id in -50..50 {
            assert!(peer_color(id) < PEER_COLORS);
            assert!(peer_color_of_chat_id(id) < PEER_COLORS);
        }
    }

    /// A secret chat whose answer carried no peer took user 0's colour, the
    /// same for every one of them, instead of its own number's.
    #[test]
    fn a_chat_with_no_peer_id_is_coloured_by_its_own_identifier() {
        let secret = |user_id: i64| {
            Chat::parse(&serde_json::json!({
                "id": -1_999_999_999_990_i64,
                "type": {"@type": "chatTypeSecret", "user_id": user_id, "secret_chat_id": 10},
            }))
        };
        assert_eq!(chat_color(&secret(12)), peer_color(12));
        assert_eq!(
            chat_color(&secret(0)),
            peer_color_of_chat_id(-1_999_999_999_990)
        );
        assert_ne!(chat_color(&secret(0)), peer_color(0));
    }

    #[test]
    fn identifiers_outside_tdlib_ranges_do_not_overflow() {
        for id in [i64::MIN, i64::MIN + 1, i64::MAX, i64::MAX - 1] {
            assert!(peer_color_of_chat_id(id) < PEER_COLORS);
        }
    }
}
