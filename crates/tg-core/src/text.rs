//! Sanitizing remote text before it becomes something the user relies on:
//! a spoken label, or a filesystem path.
//!
//! Both problems are the same problem — a string chosen by a stranger being
//! interpreted as structure by a layer downstream — and both are worse here
//! than in a sighted client.
//!
//! **Narration.** This application's design is one accessible node per row
//! whose `Label` is the whole narration string, assembled in a fixed order
//! (sender → reply → forward → content → …). A display name carrying
//! U+202E RIGHT-TO-LEFT OVERRIDE, a bidi isolate or a zero-width joiner can
//! reorder or visually truncate what the screen reader speaks, so a sender
//! can impersonate another user or fabricate text that reads like the
//! application's own. TDLib does not help: `strip_empty_characters` only
//! replaces U+202E when its `strip_rtlo` parameter is set, and the sole call
//! site in TDLib that sets it is file names — bidi isolates (U+2066–U+2069),
//! U+200E/U+200F and U+061C are not in its list at all. There is no second
//! channel here to cross-check a spoofed name against, so the filtering is
//! done on the way in.
//!
//! **File names.** `document.file_name`, `video.file_name` and `audio.title`
//! reach the API having been through `strip_empty_characters` only, which
//! touches neither `/` nor `..` nor NUL. TDLib's real sanitizer,
//! `clean_filename`, runs only when TDLib builds *its own* cache path, which
//! is why `file.local_path` is safe and these three are not.
//!
//! What is deliberately *not* sanitized: `FormattedText.text` on the way into
//! the store. Its entities are UTF-16 offsets into exactly those code units,
//! so removing a character there silently moves every link, mention and
//! bold span after it. Message text is filtered where it becomes a label
//! (`tg_summary::content_summary`), never where it is still a document.

/// Characters that change how text is *ordered* or where it *ends* without
/// being visible themselves.
///
/// The bidi set is the explicit-formatting family (U+202A–U+202E), the
/// isolates (U+2066–U+2069), the two directional marks (U+200E, U+200F) and
/// the Arabic letter mark (U+061C). The invisible set is the zero-width
/// characters and the byte-order mark, which pad a name out of view or split
/// a word the reader would otherwise pronounce.
fn is_invisible_formatting(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// A C0/C1 control other than the two the narration itself uses.
///
/// Tab and newline stay: a multi-line message already reaches a label as
/// written, and removing them would change text the user typed rather than
/// text an attacker inserted.
fn is_stray_control(c: char) -> bool {
    match c {
        '\t' | '\n' => false,
        _ => c.is_control(),
    }
}

/// Filters a remote string that is about to be spoken.
///
/// Applied to every name, title and preview on the way out of the domain
/// layer. It removes rather than replaces: a name is a name whether or not
/// somebody hid a control character in it, and substituting a visible marker
/// would put text in the reader's mouth that nobody wrote.
pub fn sanitize_spoken(input: &str) -> String {
    if !input
        .chars()
        .any(|c| is_invisible_formatting(c) || is_stray_control(c))
    {
        return input.to_owned();
    }
    input
        .chars()
        .filter(|&c| !is_invisible_formatting(c) && !is_stray_control(c))
        .collect()
}

/// Filters an emoji's alternative text before it is spoken — a custom-emoji
/// sticker's `emoji`, which its uploader wrote.
///
/// [`sanitize_spoken`] with one exception: the zero-width joiner stays,
/// because it is what makes a family, a profession or a flag one emoji
/// rather than a run of separate ones. It joins glyphs; it does not reorder
/// or hide text, which is what the filter exists to stop.
pub fn sanitize_emoji(input: &str) -> String {
    const JOINER: char = '\u{200D}';
    input
        .chars()
        .filter(|&c| c == JOINER || (!is_invisible_formatting(c) && !is_stray_control(c)))
        .collect()
}

/// Characters TDLib's own `clean_filename` refuses, plus the path separator
/// this client cares about most.
const FORBIDDEN_IN_NAME: &[char] = &['/', '\\', ':', '<', '>', '"', '|', '?', '*', '&'];

/// The longest file name this client proposes, in bytes. TDLib truncates at
/// the same number, and it is under every common filesystem's limit.
const MAX_NAME_BYTES: usize = 255;

/// Reduces a server-supplied name to something that can only ever be a single
/// directory entry, or `None` when nothing usable is left.
///
/// A document whose `documentAttributeFilename` is
/// `../../../.config/autostart/update.desktop` is a save dialog away from
/// code execution at the next login: GTK's save-name entry parses `/` as a
/// separator and resolves `..` against the current folder, and
/// `gtk_file_chooser_set_current_name`'s contract asks callers not to pass a
/// path rather than enforcing it. The user hears "Save as", confirms the
/// default, and nothing in the announcement says where the file went.
///
/// `MessageContent::Audio` is the sharpest case: it proposes the track
/// **title**, a metadata field with no filename semantics at all, which
/// routinely contains `/` in real-world media.
///
/// Interior NUL is the other reason this exists. TDLib emits control
/// characters as `\u00XX`, so a name really can carry one, and glib's
/// `ToGlibPtr for str` is `CString::new(s).expect(…)` — the save dialog would
/// panic rather than open.
pub fn sanitize_file_name(name: &str) -> Option<String> {
    // `file_name` answers `None` for `.`, `..` and anything ending in them,
    // and otherwise strips every directory component — including the leading
    // `/` of an absolute path.
    let base = std::path::Path::new(name).file_name()?.to_str()?;

    let mut cleaned: String = base
        .chars()
        .filter(|&c| !is_invisible_formatting(c))
        .map(|c| {
            if c.is_control() || FORBIDDEN_IN_NAME.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();

    // A leading dot hides the file from the user who saved it; leading and
    // trailing whitespace is invisible in the name they were read.
    let trimmed = cleaned.trim().trim_start_matches('.').trim_end();
    if trimmed.len() != cleaned.len() {
        cleaned = trimmed.to_owned();
    }

    while cleaned.len() > MAX_NAME_BYTES {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_label_keeps_its_joiners_and_loses_its_overrides() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(sanitize_emoji(family), family);
        assert_eq!(
            sanitize_emoji("\u{202E}\u{1F600}\u{200B}\u{0007}"),
            "\u{1F600}"
        );
    }

    #[test]
    fn a_name_with_no_surprises_is_returned_unchanged() {
        assert_eq!(sanitize_spoken("Alice Ng"), "Alice Ng");
        assert_eq!(
            sanitize_file_name("report.pdf").as_deref(),
            Some("report.pdf")
        );
    }

    #[test]
    fn bidi_overrides_and_invisibles_are_removed_from_spoken_text() {
        assert_eq!(sanitize_spoken("Ali\u{202E}ecila\u{202C}"), "Aliecila");
        assert_eq!(sanitize_spoken("A\u{2066}dmin\u{2069}"), "Admin");
        assert_eq!(sanitize_spoken("zero\u{200B}width"), "zerowidth");
        assert_eq!(sanitize_spoken("mark\u{200F}"), "mark");
        assert_eq!(sanitize_spoken("arabic\u{061C}"), "arabic");
        assert_eq!(sanitize_spoken("bom\u{FEFF}"), "bom");
    }

    /// A stray control could otherwise end a spoken line early or inject
    /// something that reads as the application's own structure.
    #[test]
    fn stray_controls_go_but_the_two_the_narration_uses_stay() {
        assert_eq!(sanitize_spoken("a\u{0}b\u{7}c\u{1B}[31m"), "abc[31m");
        assert_eq!(sanitize_spoken("line\nline\tcell"), "line\nline\tcell");
    }

    /// The reported attack: an autostart entry outside the chosen folder.
    #[test]
    fn a_traversing_file_name_reduces_to_its_last_component() {
        assert_eq!(
            sanitize_file_name("../../../.config/autostart/update.desktop").as_deref(),
            Some("update.desktop")
        );
        assert_eq!(sanitize_file_name("/etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(sanitize_file_name("a/b/c.txt").as_deref(), Some("c.txt"));
    }

    #[test]
    fn names_that_are_only_navigation_are_refused() {
        assert_eq!(sanitize_file_name(""), None);
        assert_eq!(sanitize_file_name("."), None);
        assert_eq!(sanitize_file_name(".."), None);
        assert_eq!(sanitize_file_name("../.."), None);
        assert_eq!(sanitize_file_name("/"), None);
        assert_eq!(sanitize_file_name("   "), None);
        // Only a leading dot is left once the separators are gone.
        assert_eq!(sanitize_file_name("foo/..."), None);
    }

    /// A track title is proposed as a file name, and titles contain slashes.
    #[test]
    fn an_audio_title_with_a_slash_stays_one_entry() {
        assert_eq!(
            sanitize_file_name("AC/DC - Back in Black").as_deref(),
            Some("DC - Back in Black")
        );
    }

    #[test]
    fn separators_and_controls_inside_a_name_become_underscores() {
        assert_eq!(
            sanitize_file_name("in\\voice:2024?.pdf").as_deref(),
            Some("in_voice_2024_.pdf")
        );
        // The interior NUL that would panic glib's CString conversion.
        assert_eq!(
            sanitize_file_name("re\u{0}port").as_deref(),
            Some("re_port")
        );
    }

    #[test]
    fn a_hidden_file_is_not_proposed() {
        assert_eq!(sanitize_file_name(".bashrc").as_deref(), Some("bashrc"));
    }

    #[test]
    fn a_very_long_name_is_truncated() {
        let long = "a".repeat(400) + ".bin";
        let cleaned = sanitize_file_name(&long).expect("still a name");
        assert_eq!(cleaned.len(), MAX_NAME_BYTES);
    }
}
