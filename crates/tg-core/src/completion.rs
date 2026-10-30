//! The shared half of the composer's two completions.
//!
//! `/` commands ([`crate::commands`]) and `@` mentions ([`crate::mentions`])
//! ask the same two questions of the composer text: is the caret inside a
//! word started by the trigger character, and what does the text become when
//! one is accepted. Only the trigger and the set of characters a word may
//! hold differ, so both live here and neither can drift from the other.

use std::ops::Range;

/// The trigger's index and what has been typed after it, or `None` when the
/// caret is not inside such a word.
///
/// The trigger only counts at the start of the text or straight after
/// whitespace, which is Unigram's rule for an autocomplete entity: it keeps
/// `http://x/y` and `name@example.com` out of the popup.
pub(crate) fn trigger_query(
    text: &str,
    caret: usize,
    trigger: char,
    is_word_char: fn(char) -> bool,
) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    // Walk back over the word characters to find the trigger.
    let mut index = caret;
    while index > 0 && is_word_char(chars[index - 1]) {
        index -= 1;
    }
    if index == 0 || chars[index - 1] != trigger {
        return None;
    }
    let start = index - 1;
    if start > 0 && !chars[start - 1].is_whitespace() {
        return None;
    }
    Some((start, chars[index..caret].iter().collect()))
}

/// Where an accepted completion goes in the composer text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Splice {
    /// Character range of the old text that the completion replaces.
    pub replaced: Range<usize>,
    /// The text before the trigger.
    pub head: String,
    /// The text after the replaced range.
    pub tail: String,
}

/// Places a completion of `completed` over the word a query found at
/// `start`, or `None` when the text no longer holds that query there — a
/// query kept while the text changed under it must not cut the wrong span,
/// or index past the end of a buffer that shrank.
///
/// The replaced range runs from the trigger through what was typed after it.
/// When the caret sat inside a word (`/ki|ck`), the rest of the word after
/// the caret goes too, but only when the completion already contains it:
/// the word is then being finished, and leaving its tail would read
/// `/kick ck`. A completion typed straight in front of other text
/// (`@al|Thanks`) does not contain that text, which therefore stays. One
/// space after the word is replaced as well, because every completion here
/// inserts one of its own and two would be read out.
pub(crate) fn splice(
    text: &str,
    start: usize,
    prefix: &str,
    trigger: char,
    is_word_char: fn(char) -> bool,
    completed: &str,
) -> Option<Splice> {
    let chars: Vec<char> = text.chars().collect();
    if chars.get(start) != Some(&trigger) {
        return None;
    }
    let typed_from = start + 1;
    let mut end = typed_from;
    for expected in prefix.chars() {
        if chars.get(end) != Some(&expected) {
            return None;
        }
        end += 1;
    }
    let rest_len = chars[end..]
        .iter()
        .take_while(|&&c| is_word_char(c))
        .count();
    if rest_len > 0 {
        let word: String = chars[typed_from..end + rest_len].iter().collect();
        if completed.to_lowercase().starts_with(&word.to_lowercase()) {
            end += rest_len;
        }
    }
    if chars.get(end) == Some(&' ') {
        end += 1;
    }
    Some(Splice {
        replaced: start..end,
        head: chars[..start].iter().collect(),
        tail: chars[end..].iter().collect(),
    })
}

/// Whether `text` begins with `prefix`, ignoring ASCII case. Usernames and
/// bot commands are ASCII, so this answers the popup's matching question
/// without lowercasing a copy of every candidate on every keystroke.
pub(crate) fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    /// A query held while the text changed under it — the buffer shrank, or
    /// the word at its index is no longer the one it found — places nothing.
    #[test]
    fn a_stale_query_is_refused_rather_than_spliced_or_panicking() {
        assert_eq!(splice("@a", 5, "al", '@', word, "alice"), None);
        assert_eq!(splice("hello", 0, "", '@', word, "alice"), None);
        assert_eq!(splice("@bo", 0, "al", '@', word, "alice"), None);
        assert_eq!(splice("@a", 0, "al", '@', word, "alice"), None);
    }

    #[test]
    fn the_rest_of_a_word_goes_only_when_the_completion_contains_it() {
        let finished = splice("@al ice", 0, "al", '@', word, "alice").unwrap();
        assert_eq!(finished.replaced, 0..4);
        let finished = splice("@alice x", 0, "al", '@', word, "alice").unwrap();
        assert_eq!(finished.replaced, 0..7);
        assert_eq!(finished.tail, "x");
        let kept = splice("@alThanks", 0, "al", '@', word, "alice").unwrap();
        assert_eq!(kept.replaced, 0..3);
        assert_eq!(kept.tail, "Thanks");
    }

    #[test]
    fn ascii_prefix_matching_ignores_case_without_allocating() {
        assert!(starts_with_ignore_ascii_case("Alice", "al"));
        assert!(starts_with_ignore_ascii_case("alice", ""));
        assert!(!starts_with_ignore_ascii_case("al", "alice"));
        assert!(!starts_with_ignore_ascii_case("alice", "Çağ"));
    }
}
