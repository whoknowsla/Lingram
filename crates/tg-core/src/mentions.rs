//! Mention candidates and the composer's `@` completion state machine.
//!
//! TDLib decides who can be mentioned; this module keeps the text/caret
//! rules and completion result pure. GTK renders the candidates and the
//! session supplies them with `searchChatMembers`.

use std::ops::Range;

use crate::types::{User, UserId};
use tg_i18n::t;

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
            ("", "") => t!("core-deleted-account"),
            (first, "") => first.to_owned(),
            ("", last) => last.to_owned(),
            (first, last) => format!("{first} {last}"),
        }
    }

    /// Unigram inserts a username only when it matches what was typed. If
    /// the query matched the person's name instead, it creates a named
    /// mention so users without usernames remain mentionable.
    pub fn matching_username(&self, prefix: &str) -> Option<&str> {
        // Usernames are ASCII, so an ASCII comparison is the whole rule. An
        // empty one is no username — every prefix of a bare `@` would match
        // it and insert `@ ` — and is skipped here as everywhere else.
        self.usernames
            .iter()
            .filter(|username| !username.is_empty())
            .find(|username| crate::completion::starts_with_ignore_ascii_case(username, prefix))
            .map(String::as_str)
    }

    /// Local filtering for Unigram's recently used guest-bot section. The
    /// server filters chat members itself, but `getTopChats` needs the same
    /// username-or-name prefix rule applied by the client.
    ///
    /// The name is the person's own, never the "Deleted Account" stand-in
    /// a nameless user is displayed with: that is interface text, and typing
    /// "del" must not match everyone who has no name.
    pub fn matches_query(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        if self
            .usernames
            .iter()
            .any(|username| crate::completion::starts_with_ignore_ascii_case(username, query))
        {
            return true;
        }
        // Names are not ASCII, so their case is folded — character by
        // character on both sides, which allocates nothing per word. A
        // capital sigma typed last lowercases to the medial `σ`, while the
        // name may end in the final `ς`, so both forms fold to one, as
        // Unicode case folding does: "ΝΊΚΟΣ" finds "Νίκος", and "ΟΔΥΣ"
        // still finds "Οδυσσέας".
        let query: Vec<char> = query.chars().flat_map(crate::text::fold_case).collect();
        self.first_name
            .split_whitespace()
            .chain(self.last_name.split_whitespace())
            .any(|word| {
                let mut word = word.chars().flat_map(crate::text::fold_case);
                query.iter().all(|&expected| word.next() == Some(expected))
            })
    }

    /// Whether completing this person can put a real mention in a message:
    /// a username, or a name to carry a `textEntityTypeMentionName`. Someone
    /// with neither — a deleted account — has nothing that could be written,
    /// so the popup does not offer them.
    pub fn can_be_mentioned(&self) -> bool {
        self.mention_name().is_some() || self.usernames.iter().any(|u| !u.is_empty())
    }

    /// The visible text of a named mention: the first name, else the last.
    /// Never the localized "Deleted Account" display fallback — that would
    /// put interface text in the message as though the user had typed it,
    /// in the sender's language, under a mention entity.
    fn mention_name(&self) -> Option<&str> {
        [self.first_name.trim(), self.last_name.trim()]
            .into_iter()
            .find(|name| !name.is_empty())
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
    let (start, prefix) = crate::completion::trigger_query(text, caret, '@', is_mention_char)?;
    Some(MentionQuery { start, prefix })
}

/// Metadata for a username-less mention. Offsets and lengths use UTF-16,
/// which is TDLib's `textEntity` coordinate system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedMention {
    pub user_id: UserId,
    pub start: usize,
    pub length: usize,
}

/// An accepted mention, both as the whole new composer text and as the one
/// edit that turns the old text into it — the widget applies the edit, so
/// mentions already elsewhere in the text keep their spans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCompletion {
    pub text: String,
    /// Character offset of the caret in `text`.
    pub caret: usize,
    /// Character range of the old text that `inserted` replaces.
    pub replaced: Range<usize>,
    /// The mention and the space after it.
    pub inserted: String,
    pub named_mention: Option<NamedMention>,
    /// Character range of `text` the name of a named mention covers,
    /// measured from the name itself when it was inserted rather than
    /// recovered from `inserted` by knowing what follows it.
    named_range: Option<Range<usize>>,
}

impl MentionCompletion {
    /// Character range of the new text a named mention covers — the name
    /// alone, without the space after it — for the widget's own span.
    pub fn named_range(&self) -> Option<Range<usize>> {
        self.named_range.clone()
    }
}

/// Applies the selected user and includes a trailing space, or `None` when
/// `query` no longer describes `text` or the person has nothing that can be
/// written as a mention ([`MentionCandidate::can_be_mentioned`]).
///
/// A matching username becomes ordinary `@username`; otherwise the visible
/// name carries a `textEntityTypeMentionName` span. Someone without a name
/// is mentioned by their first username instead. A caret inside the word
/// finishes the whole word (see [`crate::completion::splice`]).
pub fn complete(
    text: &str,
    query: &MentionQuery,
    candidate: &MentionCandidate,
) -> Option<MentionCompletion> {
    let (word, named) = match candidate.matching_username(&query.prefix) {
        Some(username) => (username, false),
        None => match candidate.mention_name() {
            Some(name) => (name, true),
            None => (
                candidate
                    .usernames
                    .iter()
                    .find(|username| !username.is_empty())?
                    .as_str(),
                false,
            ),
        },
    };
    let splice =
        crate::completion::splice(text, query.start, &query.prefix, '@', is_mention_char, word)?;
    let named_mention = named.then(|| NamedMention {
        user_id: candidate.user_id,
        start: splice.head.encode_utf16().count(),
        length: word.encode_utf16().count(),
    });
    let inserted = if named {
        format!("{word} ")
    } else {
        format!("@{word} ")
    };
    // Both measured from where the splice put the insertion, not from where
    // the query began: they agree today, and this keeps them agreeing.
    let at = splice.replaced.start;
    let caret = at + inserted.chars().count();
    let named_range = named.then(|| at..at + word.chars().count());
    Some(MentionCompletion {
        text: format!("{}{inserted}{}", splice.head, splice.tail),
        caret,
        replaced: splice.replaced,
        inserted,
        named_mention,
        named_range,
    })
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

    /// Accepts `candidate` with the caret at `caret`, checking that the edit
    /// the widget applies produces the same text as the whole new text.
    fn accept(text: &str, caret: usize, candidate: &MentionCandidate) -> MentionCompletion {
        let query = active_query(text, caret).unwrap();
        let completed = complete(text, &query, candidate).expect("completion");
        let mut edited: Vec<char> = text.chars().collect();
        edited.splice(completed.replaced.clone(), completed.inserted.chars());
        assert_eq!(edited.into_iter().collect::<String>(), completed.text);
        completed
    }

    fn nameless(usernames: &[&str]) -> MentionCandidate {
        MentionCandidate {
            first_name: String::new(),
            last_name: " ".into(),
            ..alice(usernames)
        }
    }

    #[test]
    fn matching_username_is_inserted_as_plain_mention() {
        let completed = accept("hello @ali", 10, &alice(&["alice", "a_ng"]));
        assert_eq!(completed.text, "hello @alice ");
        assert_eq!(completed.caret, 13);
        assert_eq!(completed.named_mention, None);
        assert_eq!(completed.named_range(), None);
    }

    #[test]
    fn name_match_becomes_a_real_named_mention() {
        let completed = accept("@ng", 3, &alice(&["alice"]));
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
        assert_eq!(completed.named_range(), Some(0..5));
    }

    #[test]
    fn named_mention_offsets_are_utf16() {
        let mut candidate = alice(&[]);
        candidate.first_name = "😀Ada".into();
        let completed = accept("hi @a", 5, &candidate);
        assert_eq!(completed.named_range(), Some(3..7));
        let entity = completed.named_mention.unwrap();
        assert_eq!(entity.start, 3);
        assert_eq!(entity.length, 5);
    }

    /// The caret moved back into a word: accepting finishes it rather than
    /// leaving its tail behind as `@alice ice`.
    #[test]
    fn completing_inside_a_word_replaces_the_whole_word() {
        let completed = accept("hey @alice there", 7, &alice(&["alice"]));
        assert_eq!(completed.text, "hey @alice there");
        assert_eq!(completed.caret, 11);
        // A mention typed straight in front of existing text keeps that text.
        let completed = accept("@alThanks", 3, &alice(&["alice"]));
        assert_eq!(completed.text, "@alice Thanks");
    }

    #[test]
    fn a_query_that_no_longer_matches_the_text_completes_nothing() {
        let query = active_query("hello @ali", 10).unwrap();
        assert_eq!(complete("hello", &query, &alice(&["alice"])), None);
        assert_eq!(complete("hello @bob", &query, &alice(&["alice"])), None);
    }

    /// A person with no name is mentioned by username, and one with neither
    /// is not offered: the "Deleted Account" stand-in is interface text in
    /// the reader's language, not something to send under a mention entity.
    #[test]
    fn a_nameless_person_is_never_mentioned_by_the_display_fallback() {
        let completed = accept("@x", 2, &nameless(&["ghost"]));
        assert_eq!(completed.text, "@ghost ");
        assert_eq!(completed.named_mention, None);

        let deleted = nameless(&[]);
        assert!(!deleted.can_be_mentioned());
        let query = active_query("@x", 2).unwrap();
        assert_eq!(complete("@x", &query, &deleted), None);
        assert!(nameless(&["ghost"]).can_be_mentioned());
        assert!(alice(&[]).can_be_mentioned());
    }

    /// An empty username matches every prefix, a bare `@` included, and
    /// would put a mention of nobody in the message.
    #[test]
    fn an_empty_username_is_never_the_one_inserted() {
        let candidate = alice(&["", "alice"]);
        assert_eq!(candidate.matching_username(""), Some("alice"));
        let completed = accept("@", 1, &alice(&[""]));
        assert_eq!(completed.text, "Alice ");
        assert!(completed.named_mention.is_some());
    }

    /// A name is matched with its case folded in full, the same way on both
    /// sides: a capital sigma typed last folds as it does inside the name.
    #[test]
    fn names_match_with_their_case_folded() {
        let mut candidate = alice(&[]);
        candidate.first_name = "Οδυσσέας".into();
        assert!(candidate.matches_query("ΟΔΥΣ"));
        assert!(candidate.matches_query("οδυσσ"));
        // A name ending in the final sigma, typed in capitals or as written.
        candidate.first_name = "Νίκος".into();
        assert!(candidate.matches_query("ΝΊΚΟΣ"));
        assert!(candidate.matches_query("νίκος"));
        assert!(candidate.matches_query("ΝΊΚΟ"));
        assert!(!candidate.matches_query("ΝΊΚΟΣΑ"));
        assert!(alice(&[]).matches_query("ALI"));
        assert!(!alice(&[]).matches_query("Alicea"));
    }

    #[test]
    fn the_display_fallback_is_not_matched_as_a_name() {
        let deleted = nameless(&[]);
        let fallback = deleted.full_name().to_lowercase();
        let first_word = fallback.split_whitespace().next().unwrap();
        assert!(!deleted.matches_query(first_word));
        assert!(alice(&[]).matches_query("ng"));
        assert!(alice(&["a_ng"]).matches_query("A_N"));
        assert!(!alice(&["a_ng"]).matches_query("bob"));
    }
}
