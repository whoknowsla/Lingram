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
pub fn peer_color(peer_id: i64) -> usize {
    peer_id.rem_euclid(PEER_COLORS as i64) as usize
}

/// The colour of whoever a chat identifier names, unwrapping TDLib's chat
/// identifier encoding back to the peer's own identifier first.
///
/// A secret chat's identifier names no peer; with the `Chat` at hand,
/// [`chat_color`] gives it its person's colour. Without it, the secret chat's
/// own number is used, which is at least stable.
pub fn peer_color_of_chat_id(chat_id: ChatId) -> usize {
    let secret = chat_id - SECRET_CHAT_ID_ZERO;
    if (i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&secret) {
        return peer_color(secret);
    }
    let peer = if chat_id <= -CHANNEL_ID_OFFSET {
        -chat_id - CHANNEL_ID_OFFSET
    } else {
        chat_id.abs()
    };
    peer_color(peer)
}

/// The colour of a chat's avatar. A secret chat takes its peer's colour, so
/// the two chats with one person look like the same person.
pub fn chat_color(chat: &Chat) -> usize {
    if let Some(user_id) = chat.kind.peer_user_id() {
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
}
