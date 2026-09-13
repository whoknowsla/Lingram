//! The shared half of the composer's two completions.
//!
//! `/` commands ([`crate::commands`]) and `@` mentions ([`crate::mentions`])
//! ask the same two questions of the composer text: is the caret inside a
//! word started by the trigger character, and what does the text become when
//! one is accepted. Only the trigger and the set of characters a word may
//! hold differ, so both live here and neither can drift from the other.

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

/// The text before the trigger and the text after the query, ready for a
/// completion to be placed between them.
///
/// A space already sitting after the caret is dropped, because every
/// completion here inserts one of its own and two would be read out.
pub(crate) fn split_around(text: &str, start: usize, prefix: &str) -> (String, String) {
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars[..start].iter().collect();
    let consumed = start + 1 + prefix.chars().count();
    let tail: String = chars[consumed.min(chars.len())..].iter().collect();
    let tail = tail.strip_prefix(' ').unwrap_or(&tail).to_owned();
    (head, tail)
}
