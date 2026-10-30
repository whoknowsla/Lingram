//! Chat search (`subsystem-search.md`).
//!
//! Mirrors Unigram's section layout (`SearchChatsViewModel`): locally known
//! chats first, then chats the server matches by title, then public chats
//! matched by username — the last section is what lets you reach someone you
//! have never talked to and message them.
//!
//! Result assembly is a pure function so the ordering and de-duplication
//! rules are testable without a network.

use std::collections::HashSet;

use crate::types::{Chat, ChatId};
use tg_i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSection {
    /// Chats already in the local list, plus server title matches.
    Chats,
    /// Public chats found by username — may be complete strangers.
    Global,
}

impl SearchSection {
    pub fn title(self) -> String {
        match self {
            SearchSection::Chats => t!("core-search-chats"),
            SearchSection::Global => t!("core-search-global"),
        }
    }
}

// A result list is tens of rows, not thousands; boxing the chat would buy
// nothing and complicate every consumer.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum SearchRow {
    Header(SearchSection),
    Chat(Chat),
}

/// Raw per-call results, in the order Unigram issues the calls.
#[derive(Debug, Default, Clone)]
pub struct RawResults {
    /// `searchChats` — locally known chats.
    pub local: Vec<Chat>,
    /// `searchChatsOnServer` — server-side title matches.
    pub on_server: Vec<Chat>,
    /// `searchPublicChats` — username matches, including strangers.
    pub public: Vec<Chat>,
}

/// Flattens the sections into the displayed row list: a chat is listed once,
/// in the first section that produced it, and empty sections contribute no
/// header. Takes the results by value: it runs on every search update, and
/// the chats move into the rows rather than being copied.
pub fn build_rows(results: RawResults) -> Vec<SearchRow> {
    let RawResults {
        local,
        on_server,
        public,
    } = results;
    let mut rows = Vec::new();
    let mut seen: HashSet<ChatId> = HashSet::new();

    let mut push_section = |section: SearchSection, groups: [Vec<Chat>; 2]| {
        let section_rows: Vec<SearchRow> = groups
            .into_iter()
            .flatten()
            .filter(|chat| seen.insert(chat.id))
            .map(SearchRow::Chat)
            .collect();
        if !section_rows.is_empty() {
            rows.push(SearchRow::Header(section));
            rows.extend(section_rows);
        }
    };

    push_section(SearchSection::Chats, [local, on_server]);
    push_section(SearchSection::Global, [public, Vec::new()]);
    rows
}

/// Number of selectable results (headers excluded).
pub fn result_count(rows: &[SearchRow]) -> usize {
    rows.iter()
        .filter(|r| matches!(r, SearchRow::Chat(_)))
        .count()
}

/// Strips a leading `@` and a Telegram link's address so the query works
/// whether the user types `@durov`, `durov`, or pastes a link — any of
/// Telegram's link hosts, any letter case, with a trailing slash, a message
/// number or a `?start=` after the name. Text that is not such a link is
/// left alone, `/` and all. An empty result means there is nothing to look
/// up, and the callers ask for nothing.
pub fn normalize_query(query: &str) -> String {
    let query = query.trim();
    let address = ["https://", "http://"]
        .into_iter()
        .find_map(|scheme| strip_prefix_ignore_ascii_case(query, scheme))
        .unwrap_or(query);
    let rest_of_link = [
        "www.t.me/",
        "t.me/",
        "www.telegram.me/",
        "telegram.me/",
        "telegram.dog/",
    ]
    .into_iter()
    .find_map(|host| strip_prefix_ignore_ascii_case(address, host));
    let name = match rest_of_link {
        // The username is the first path segment; what follows it names a
        // message, a parameter or nothing at all.
        Some(path) => path.split(['/', '?', '#']).next().unwrap_or_default(),
        None => query,
    };
    name.trim().trim_start_matches('@').trim().to_owned()
}

fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ChatKind;

    fn chat(id: ChatId, title: &str) -> Chat {
        Chat {
            id,
            kind: ChatKind::Private { user_id: id },
            supergroup_id: 0,
            basic_group_id: 0,
            title: title.into(),
            photo: None,
            permissions: Default::default(),
            positions: Vec::new(),
            last_message: None,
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

    #[test]
    fn sections_carry_headers_only_when_populated() {
        let results = RawResults {
            local: vec![chat(1, "Alice")],
            ..Default::default()
        };
        let rows = build_rows(results);
        assert_eq!(rows[0], SearchRow::Header(SearchSection::Chats));
        assert_eq!(rows.len(), 2);
        assert!(!rows.contains(&SearchRow::Header(SearchSection::Global)));

        assert!(build_rows(RawResults::default()).is_empty());
    }

    #[test]
    fn a_chat_appears_once_in_its_first_section() {
        let results = RawResults {
            local: vec![chat(1, "Alice")],
            on_server: vec![chat(1, "Alice"), chat(2, "Alice Cooper")],
            public: vec![chat(1, "Alice"), chat(3, "@alice_news")],
        };
        let rows = build_rows(results);
        assert_eq!(result_count(&rows), 3);
        assert_eq!(
            rows,
            vec![
                SearchRow::Header(SearchSection::Chats),
                SearchRow::Chat(chat(1, "Alice")),
                SearchRow::Chat(chat(2, "Alice Cooper")),
                SearchRow::Header(SearchSection::Global),
                SearchRow::Chat(chat(3, "@alice_news")),
            ]
        );
    }

    #[test]
    fn strangers_are_reachable_through_the_global_section() {
        let results = RawResults {
            public: vec![chat(9, "Durov")],
            ..Default::default()
        };
        let rows = build_rows(results);
        assert_eq!(rows[0], SearchRow::Header(SearchSection::Global));
        assert_eq!(result_count(&rows), 1);
    }

    #[test]
    fn queries_are_normalized() {
        assert_eq!(normalize_query("  @durov "), "durov");
        assert_eq!(normalize_query("https://t.me/durov"), "durov");
        assert_eq!(normalize_query("t.me/durov"), "durov");
        assert_eq!(normalize_query("durov"), "durov");
        assert_eq!(normalize_query("hello world"), "hello world");
    }

    /// The link forms people actually paste, each down to the username.
    #[test]
    fn every_common_link_form_reduces_to_the_username() {
        for link in [
            "https://t.me/durov/",
            "https://t.me/durov/123",
            "https://t.me/durov?start=x",
            "t.me/@durov",
            "HTTPS://T.ME/durov",
            "https://www.t.me/durov",
            "telegram.me/durov",
            "http://telegram.dog/durov#top",
        ] {
            assert_eq!(normalize_query(link), "durov", "{link}");
        }
        // Text that is not a Telegram link is left as it was.
        assert_eq!(normalize_query("AC/DC"), "AC/DC");
        assert_eq!(
            normalize_query("https://example.com/a"),
            "https://example.com/a"
        );
        // A lone `@` leaves nothing to search for.
        assert_eq!(normalize_query(" @ "), "");
    }
}
