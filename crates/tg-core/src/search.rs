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
    /// At least one of the three searches failed. Its section is then empty
    /// for want of an answer, not of a match, and a short or empty result
    /// must not be reported as all there is.
    pub incomplete: bool,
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
        incomplete: _,
    } = results;
    let mut rows = Vec::new();
    let mut seen: HashSet<ChatId> = HashSet::new();
    push_section(
        &mut rows,
        &mut seen,
        SearchSection::Chats,
        local.into_iter().chain(on_server),
    );
    push_section(&mut rows, &mut seen, SearchSection::Global, public);
    rows
}

/// Appends one section — its header, then each of `chats` not already
/// listed — or nothing at all when every chat in it was.
fn push_section(
    rows: &mut Vec<SearchRow>,
    seen: &mut HashSet<ChatId>,
    section: SearchSection,
    chats: impl IntoIterator<Item = Chat>,
) {
    let section_rows: Vec<SearchRow> = chats
        .into_iter()
        .filter(|chat| seen.insert(chat.id))
        .map(SearchRow::Chat)
        .collect();
    if !section_rows.is_empty() {
        rows.push(SearchRow::Header(section));
        rows.extend(section_rows);
    }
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
/// number or a `?start=` after the name, a channel's `t.me/s/` preview, or
/// `tg://resolve?domain=`. A link that names no username — an invite, a
/// private channel's message, the bare host — leaves nothing, rather than
/// its first path segment searched as a name. Text that is not such a link
/// is left alone, `/` and all. An empty result means there is nothing to
/// look up, and the callers ask for nothing.
pub fn normalize_query(query: &str) -> String {
    let query = query.trim();
    let name = link_username(query).unwrap_or(query);
    name.trim().trim_start_matches('@').trim().to_owned()
}

/// The username a Telegram link names: `Some("")` for a Telegram link that
/// names none, `None` for text that is not a Telegram link.
fn link_username(query: &str) -> Option<&str> {
    // `tg:` only when a link follows, so "tg: news" stays a search.
    if let Some(rest) = ["tg://", "tg:"]
        .into_iter()
        .find_map(|scheme| strip_prefix_ignore_ascii_case(query, scheme))
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        return Some(resolve_domain(rest));
    }
    let address = ["https://", "http://"]
        .into_iter()
        .find_map(|scheme| strip_prefix_ignore_ascii_case(query, scheme))
        .unwrap_or(query);
    let path = [
        "www.t.me",
        "t.me",
        "www.telegram.me",
        "telegram.me",
        "telegram.dog",
    ]
    .into_iter()
    .find_map(|host| {
        // The host ends the address or is followed by its path, query or
        // fragment: `t.meow` is a word, not a link.
        strip_prefix_ignore_ascii_case(address, host)
            .filter(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
    })?;
    // The username is the first path segment; what follows it names a
    // message, a parameter or nothing at all.
    let mut segments = path.trim_start_matches('/').split(['/', '?', '#']);
    let first = segments.next().unwrap_or_default();
    Some(if first.eq_ignore_ascii_case("s") {
        // A public channel's web preview: the name comes next.
        segments.next().unwrap_or_default()
    } else if first.eq_ignore_ascii_case("joinchat")
        || first.eq_ignore_ascii_case("c")
        || first.starts_with('+')
    {
        // An invite, or a message in a private channel: no username.
        ""
    } else {
        first
    })
}

/// The `domain` of a `tg://resolve` link, the native form of `t.me/name`;
/// nothing for any other `tg:` link.
fn resolve_domain(link: &str) -> &str {
    let Some((action, parameters)) = link.split_once('?') else {
        return "";
    };
    if !action.trim_end_matches('/').eq_ignore_ascii_case("resolve") {
        return "";
    }
    parameters
        .split(['&', '#'])
        .find_map(|pair| pair.strip_prefix("domain="))
        .unwrap_or_default()
}

fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    // `split_at_checked` refuses an index inside a character, so a prefix
    // longer than a multi-byte start of `text` is simply no match.
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ChatKind;

    fn chat(id: ChatId, title: &str) -> Chat {
        Chat {
            action_bar: None,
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
            ..Default::default()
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

    /// The other link shapes: a channel's preview names the channel in its
    /// second segment, the native link names it in a parameter, and a link
    /// that names nobody leaves nothing — never a path word searched as if
    /// it were a username.
    #[test]
    fn a_link_without_a_username_leaves_nothing_to_search() {
        for link in [
            "https://t.me/s/durov",
            "t.me/s/durov/123",
            "tg://resolve?domain=durov",
            "tg:resolve?domain=durov&start=x",
            "TG://RESOLVE?domain=durov",
        ] {
            assert_eq!(normalize_query(link), "durov", "{link}");
        }
        for link in [
            "https://t.me/joinchat/AAAAAEHbEkejzxUjAUCzYg",
            "t.me/+AbCdEf",
            "https://t.me/c/1234567/45",
            "https://t.me",
            "t.me",
            "t.me/",
            "https://t.me/s",
            "tg://join?invite=AbCdEf",
            "tg://resolve",
        ] {
            assert_eq!(normalize_query(link), "", "{link}");
        }
        // Words that only start like a link or a scheme stay searches.
        assert_eq!(normalize_query("t.meow"), "t.meow");
        assert_eq!(normalize_query("tg: news"), "tg: news");
        // A multi-byte start shorter than a prefix is no match, not a panic.
        assert_eq!(normalize_query("çay"), "çay");
    }
}
