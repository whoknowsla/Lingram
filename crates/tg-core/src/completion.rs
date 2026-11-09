//! The shared half of the composer's two completions.
//!
//! `/` commands ([`crate::commands`]) and `@` mentions ([`crate::mentions`])
//! ask the same two questions of the composer text: is the caret inside a
//! word started by the trigger character, and what does the text become when
//! one is accepted. Only the trigger and the set of characters a word may
//! hold differ, so both live here and neither can drift from the other.
//!
//! Every position here — a caret, a trigger's index, a replaced range — is
//! counted in `char`s (Unicode scalar values) from the start of the text,
//! which is what GTK's text iterators report as an offset. It is never a
//! byte offset into the `str`, nor a UTF-16 one: a caret given in bytes
//! after a non-ASCII character names the wrong word, and nothing here can
//! tell.

use std::ops::Range;

/// Whether a trigger preceded by `previous` (`None` at the start of the
/// text) may begin a completion: only at the start or straight after
/// whitespace, which is Unigram's rule for an autocomplete entity. It keeps
/// `http://x/y` and `name@example.com` out of the popup.
fn may_precede_trigger(previous: Option<char>) -> bool {
    previous.is_none_or(char::is_whitespace)
}

/// The trigger's char index and what has been typed after it, or `None`
/// when the caret is not inside such a word.
///
/// `caret` is a char index into `text` (see the module note); one past the
/// end is read as the end. The trigger only counts where
/// [`may_precede_trigger`] allows it.
///
/// This runs on every keystroke, so it scans back from the caret over the
/// text as it is rather than copying the whole message first.
pub(crate) fn trigger_query(
    text: &str,
    caret: usize,
    trigger: char,
    is_word_char: fn(char) -> bool,
) -> Option<(usize, String)> {
    let caret_byte = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(i, _)| i);
    let before = &text[..caret_byte];
    // Back over the word characters to the trigger.
    let word_byte = before.trim_end_matches(is_word_char).len();
    let mut back = before[..word_byte].chars().rev();
    if back.next() != Some(trigger) || !may_precede_trigger(back.next()) {
        return None;
    }
    let start = before[..word_byte].chars().count() - 1;
    Some((start, before[word_byte..].to_owned()))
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

/// Places a completion of `completed` over the word a query found at char
/// index `start`, or `None` when the text no longer holds that query there
/// — a query kept while the text changed under it must not cut the wrong
/// span, or index past the end of a buffer that shrank. "Holds" is the
/// whole of what [`trigger_query`] checked: the trigger at `start`, the
/// typed prefix after it, and a start where a trigger may begin a word, so
/// text typed straight before a held `@al` (`x@al`) is not completed into
/// `x@alice`.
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
    let previous = start.checked_sub(1).map(|index| chars[index]);
    if !may_precede_trigger(previous) {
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
        // Folded the way names are matched (`text::fold_case`), not with
        // `str::to_lowercase`: that turns a capital sigma ending the word
        // into the final `ς`, which no name continuing past it starts with,
        // and the word's tail was left behind the completed name.
        let fold = |text: &mut dyn Iterator<Item = char>| -> String {
            text.flat_map(crate::text::fold_case).collect()
        };
        let word = fold(&mut chars[typed_from..end + rest_len].iter().copied());
        if fold(&mut completed.chars()).starts_with(&word) {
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
///
/// Only ASCII letters are folded; any other character must match exactly.
/// That is the precondition: `text` is an identifier Telegram restricts to
/// ASCII (a username, a command), so a non-ASCII `prefix` cannot match one
/// in any case. A person's *name* is not such a text, and is matched with
/// Unicode lowercasing instead ([`crate::mentions::MentionCandidate::matches_query`]).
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

    /// A held query whose trigger is no longer where a word may start —
    /// text was typed straight in front of it — is refused, exactly as
    /// `trigger_query` would never have produced it.
    #[test]
    fn a_trigger_glued_to_a_word_is_not_completed() {
        assert_eq!(trigger_query("x@al", 4, '@', word), None);
        assert_eq!(splice("x@al", 1, "al", '@', word, "alice"), None);
        assert!(splice(" @al", 1, "al", '@', word, "alice").is_some());
        assert!(splice("\n@al", 1, "al", '@', word, "alice").is_some());
    }

    /// The caret moved back into a word ending in a capital sigma: the whole
    /// word is replaced, as it is for any other word the name continues.
    #[test]
    fn a_word_ending_in_a_capital_sigma_is_replaced_whole() {
        let placed = splice("@ΟΔΥΣ", 0, "ΟΔ", '@', word, "Οδυσσέας").expect("splices");
        assert_eq!(placed.replaced, 0..5);
        assert_eq!(placed.tail, "");
    }

    /// The caret is a char index, so a word after multi-byte text is still
    /// the one found, and a caret past the end reads as the end.
    #[test]
    fn the_caret_is_counted_in_characters() {
        assert_eq!(
            trigger_query("çağ @al", 7, '@', word),
            Some((4, "al".to_owned()))
        );
        assert_eq!(
            trigger_query("çağ @alice", 7, '@', word),
            Some((4, "al".to_owned()))
        );
        assert_eq!(
            trigger_query("@al", 99, '@', word),
            Some((0, "al".to_owned()))
        );
        assert_eq!(trigger_query("@", 1, '@', word), Some((0, String::new())));
        assert_eq!(trigger_query("", 0, '@', word), None);
        assert_eq!(trigger_query("al", 2, '@', word), None);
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
