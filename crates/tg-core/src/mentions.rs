//! Mention candidates and the composer's `@` completion state machine.
//!
//! TDLib decides who can be mentioned; this module keeps the text/caret
//! rules and completion result pure. GTK renders the candidates and the
//! session supplies them with `searchChatMembers`.

use crate::types::{User, UserId};

/// One user TDLib says may be mentioned in the current chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCandidate {
    pub user_id: UserId,
    pub first_name: String,
    pub last_name: String,
    /// Active usernames in TDLib priority order.
    pub usernames: Vec<String>,
    pub is_bot: bool,
}

impl From<&User> for MentionCandidate {
    fn from(user: &User) -> Self {
        Self {
            user_id: user.id,
            first_name: user.first_name.clone(),
            last_name: user.last_name.clone(),
            usernames: user.usernames.clone(),
            is_bot: user.kind == crate::types::UserKind::Bot,
        }
    }
}

impl MentionCandidate {
    pub fn full_name(&self) -> String {
        match (self.first_name.trim(), self.last_name.trim()) {
            ("", "") => "Deleted account".to_owned(),
            (first, "") => first.to_owned(),
            ("", last) => last.to_owned(),
            (first, last) => format!("{first} {last}"),
        }
    }

    /// Unigram inserts a username only when it matches what was typed. If
    /// the query matched the person's name instead, it creates a named
    /// mention so users without usernames remain mentionable.
    pub fn matching_username(&self, prefix: &str) -> Option<&str> {
        self.usernames
            .iter()
            .find(|username| username.to_lowercase().starts_with(&prefix.to_lowercase()))
            .map(String::as_str)
    }

    /// Local filtering for Unigram's recently used guest-bot section. The
    /// server filters chat members itself, but `getTopChats` needs the same
    /// username-or-name prefix rule applied by the client.
    pub fn matches_query(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let query = query.to_lowercase();
        self.usernames
            .iter()
            .any(|username| username.to_lowercase().starts_with(&query))
            || self
                .full_name()
                .split_whitespace()
                .any(|word| word.to_lowercase().starts_with(&query))
    }

    fn mention_name(&self) -> String {
        if !self.first_name.trim().is_empty() {
            self.first_name.trim().to_owned()
        } else if !self.last_name.trim().is_empty() {
            self.last_name.trim().to_owned()
        } else {
            "Deleted account".to_owned()
        }
    }
}

/// A completion in progress: `@` and the name/username prefix up to the
/// caret, expressed in Unicode character offsets like `GtkTextBuffer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionQuery {
    pub start: usize,
    pub prefix: String,
}

fn is_mention_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Finds a mention query only where Unigram permits an autocomplete entity:
/// at the start of the text or immediately after whitespace.
pub fn active_query(text: &str, caret: usize) -> Option<MentionQuery> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    let mut index = caret;
    while index > 0 && is_mention_char(chars[index - 1]) {
        index -= 1;
    }
    if index == 0 || chars[index - 1] != '@' {
        return None;
    }
    let at = index - 1;
    if at > 0 && !chars[at - 1].is_whitespace() {
        return None;
    }
    Some(MentionQuery {
        start: at,
        prefix: chars[index..caret].iter().collect(),
    })
}

/// Metadata for a username-less mention. Offsets and lengths use UTF-16,
/// which is TDLib's `textEntity` coordinate system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedMention {
    pub user_id: UserId,
    pub start: usize,
    pub length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCompletion {
    pub text: String,
    pub caret: usize,
    pub named_mention: Option<NamedMention>,
}

/// Applies the selected user and includes a trailing space. A matching
/// username becomes ordinary `@username`; otherwise the visible first name
/// carries a `textEntityTypeMentionName` span.
pub fn complete(
    text: &str,
    query: &MentionQuery,
    candidate: &MentionCandidate,
) -> MentionCompletion {
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars[..query.start].iter().collect();
    let consumed = query.start + 1 + query.prefix.chars().count();
    let tail: String = chars[consumed.min(chars.len())..].iter().collect();
    let tail = tail.strip_prefix(' ').unwrap_or(&tail);

    let (inserted, named_mention) = match candidate.matching_username(&query.prefix) {
        Some(username) => (format!("@{username}"), None),
        None => {
            let name = candidate.mention_name();
            let start = head.encode_utf16().count();
            let length = name.encode_utf16().count();
            (
                name,
                Some(NamedMention {
                    user_id: candidate.user_id,
                    start,
                    length,
                }),
            )
        }
    };
    let caret = query.start + inserted.chars().count() + 1;
    MentionCompletion {
        text: format!("{head}{inserted} {tail}"),
        caret,
        named_mention,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice(usernames: &[&str]) -> MentionCandidate {
        MentionCandidate {
            user_id: 42,
            first_name: "Alice".into(),
            last_name: "Ng".into(),
            usernames: usernames.iter().map(|value| (*value).to_owned()).collect(),
            is_bot: false,
        }
    }

    #[test]
    fn a_bare_at_opens_at_a_word_boundary() {
        assert_eq!(active_query("@", 1).unwrap().prefix, "");
        assert_eq!(active_query("hello @Al", 9).unwrap().prefix, "Al");
        assert_eq!(active_query("mail@example", 12), None);
    }

    #[test]
    fn unicode_names_are_valid_queries() {
        assert_eq!(active_query("@Çağ", 4).unwrap().prefix, "Çağ");
    }

    #[test]
    fn matching_username_is_inserted_as_plain_mention() {
        let query = active_query("hello @ali", 10).unwrap();
        let completed = complete("hello @ali", &query, &alice(&["alice", "a_ng"]));
        assert_eq!(completed.text, "hello @alice ");
        assert_eq!(completed.caret, 13);
        assert_eq!(completed.named_mention, None);
    }

    #[test]
    fn name_match_becomes_a_real_named_mention() {
        let query = active_query("@ng", 3).unwrap();
        let completed = complete("@ng", &query, &alice(&["alice"]));
        assert_eq!(completed.text, "Alice ");
        assert_eq!(completed.caret, 6);
        assert_eq!(
            completed.named_mention,
            Some(NamedMention {
                user_id: 42,
                start: 0,
                length: 5,
            })
        );
    }

    #[test]
    fn named_mention_offsets_are_utf16() {
        let mut candidate = alice(&[]);
        candidate.first_name = "😀Ada".into();
        let query = active_query("hi @a", 5).unwrap();
        let completed = complete("hi @a", &query, &candidate);
        let entity = completed.named_mention.unwrap();
        assert_eq!(entity.start, 3);
        assert_eq!(entity.length, 5);
    }
}
