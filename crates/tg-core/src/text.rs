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
/// characters, the rest of the U+2060 block (word joiner, invisible
/// operators, the deprecated format controls), the soft hyphen, the
/// Mongolian vowel separator, the interlinear annotation controls — which
/// hide the annotated text — the tag characters, which spell out text that is
/// never shown, and the byte-order mark. They pad a name out of view, split a
/// word the reader would otherwise pronounce, or carry text nobody can see.
/// The script-specific format controls that draw nothing of their own are in
/// it too: the Egyptian hieroglyph joiners and segment marks, the shorthand
/// format controls and the musical beam, tie, slur and phrase marks. Format
/// controls that *are* drawn — the Arabic number signs, the Syriac
/// abbreviation mark — are visible text and stay.
///
/// The Hangul fillers (U+115F, U+1160, U+3164, U+FFA0) are letters, not
/// formatting, and stay: a name made only of them would be left empty, and
/// an empty name is how a deleted account reads — a false statement about a
/// live one.
pub(crate) fn is_invisible_formatting(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// The line and paragraph separators: a line break, written differently.
fn is_line_separator(c: char) -> bool {
    matches!(c, '\u{2028}' | '\u{2029}')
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

const ZERO_WIDTH_JOINER: char = '\u{200D}';
const WAVING_BLACK_FLAG: char = '\u{1F3F4}';
const CANCEL_TAG: char = '\u{E007F}';

/// The blocks the components of emoji ZWJ sequences come from (people,
/// objects, arrows, symbols, dingbats, geometric shapes) — what a joiner
/// next to a character needs to know, rather than Unicode's
/// `Extended_Pictographic` itself.
///
/// It covers every component Unicode's recommended ZWJ sequences use: the
/// gender and profession signs, the heart, the snowflake, the black square
/// of the black cat, the arrows of a person facing right. The
/// `Extended_Pictographic` singletons outside these blocks — ©, ®, ™, ‼, ⁉,
/// 〰, ㊗, ㊙ — join nothing, so a joiner beside one is dropped. The blocks also
/// hold symbols no emoji sequence uses, and a joiner kept between two of
/// those is harmless: it neither hides text nor splits a pronounced word,
/// which is what the joiner rule is there to stop.
fn is_pictographic(c: char) -> bool {
    matches!(
        c,
        '\u{2190}'..='\u{21FF}'
            | '\u{2300}'..='\u{23FF}'
            | '\u{25A0}'..='\u{27BF}'
            | '\u{2B00}'..='\u{2BFF}'
            | '\u{1F000}'..='\u{1FAFF}'
    )
}

/// Whether a zero-width joiner between `before` (already kept) and `after`
/// joins two emoji into one — a family, a profession, a rainbow flag — which
/// is all it does there. `before` may be the presentation selector U+FE0F
/// that ends an emoji (`❤️‍🔥`).
fn joins_emoji(before: Option<char>, after: Option<char>) -> bool {
    before.is_some_and(|c| c == '\u{FE0F}' || is_pictographic(c))
        && after.is_some_and(is_pictographic)
}

/// The length of the emoji tag sequence starting at `chars[0]`, if there is
/// one: a waving black flag, tag characters spelling a region, and the
/// cancel tag (the Scotland, England and Wales flags). Only there do tag
/// characters belong in a name; anywhere else they are hidden text.
fn tag_sequence_len(chars: &[char]) -> Option<usize> {
    if chars.first() != Some(&WAVING_BLACK_FLAG) {
        return None;
    }
    let spec = chars[1..]
        .iter()
        .take_while(|&&c| ('\u{E0020}'..='\u{E007E}').contains(&c))
        .count();
    (spec > 0 && chars.get(1 + spec) == Some(&CANCEL_TAG)).then_some(spec + 2)
}

/// Filters a remote string that is about to be spoken.
///
/// Applied to every name, title and preview on the way out of the domain
/// layer. It removes rather than replaces: a name is a name whether or not
/// somebody hid a control character in it, and substituting a visible marker
/// would put text in the reader's mouth that nobody wrote. A line or
/// paragraph separator is the one exception: it is a line break already, and
/// becomes a newline so whatever handles the narration's own line breaks
/// handles it too.
///
/// What joins emoji stays where it joins emoji: a zero-width joiner between
/// two of them, and a subdivision flag's tags. Elsewhere both go — a joiner
/// inside a word splits what the reader pronounces.
pub fn sanitize_spoken(input: &str) -> String {
    filter_spoken(input, Some('\n'))
}

/// Filters an emoji's alternative text before it is spoken — a custom-emoji
/// sticker's `emoji`, which its uploader wrote.
///
/// [`sanitize_spoken`], except that a line or paragraph separator goes
/// rather than becoming a line break: one emoji has no lines. The joiner and
/// the tag characters are kept exactly where they make a family, a
/// profession or a flag one emoji, and nowhere else — the uploader chose
/// this text, and a run of tag characters is hidden text in an emoji's label
/// as much as in a name.
pub fn sanitize_emoji(input: &str) -> String {
    filter_spoken(input, None)
}

/// [`sanitize_spoken`]'s filter, with what a line or paragraph separator
/// becomes: `line_break`, or nothing.
fn filter_spoken(input: &str, line_break: Option<char>) -> String {
    if !input
        .chars()
        .any(|c| is_invisible_formatting(c) || is_stray_control(c) || is_line_separator(c))
    {
        return input.to_owned();
    }
    // Whether a character is dropped whatever surrounds it. The joiner is
    // the one invisible character that is decided by its neighbours.
    let dropped = |c: char| {
        c != ZERO_WIDTH_JOINER
            && (is_invisible_formatting(c)
                || is_stray_control(c)
                || (line_break.is_none() && is_line_separator(c)))
    };
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if let Some(len) = tag_sequence_len(&chars[at..]) {
            out.extend(&chars[at..at + len]);
            at += len;
            continue;
        }
        if c == ZERO_WIDTH_JOINER {
            // Judged by what it will sit between once the filter is done:
            // the last character kept, and the next one that will be — so a
            // control slipped in after the joiner neither breaks a real
            // sequence nor lets the joiner through where there is none.
            let after = chars[at + 1..].iter().copied().find(|&c| !dropped(c));
            if joins_emoji(out.chars().next_back(), after) {
                out.push(c);
            }
        } else if is_line_separator(c) {
            out.extend(line_break);
        } else if !dropped(c) {
            out.push(c);
        }
        at += 1;
    }
    out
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
    // `file_name` keeps the last component only, stripping every directory
    // before it — the leading `/` of an absolute path included — and answers
    // `None` for a path that is `.` or `/` or ends in `..`. A trailing `.`
    // component is normalized away first, so `foo/.` names `foo`. Safety does
    // not rest on those details: no `/` survives it, the forbidden set below
    // maps a `\`, and the trim after that empties a name made only of dots.
    let base = std::path::Path::new(name).file_name()?.to_str()?;

    let cleaned: String = base
        .chars()
        .filter(|&c| !is_invisible_formatting(c))
        .map(|c| {
            if c.is_control() || is_line_separator(c) || FORBIDDEN_IN_NAME.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();

    // A leading dot hides the file from the user who saved it; leading and
    // trailing whitespace is invisible in the name they were read. Dots and
    // whitespace go together, in any mix, so `. .bashrc` loses both.
    let trimmed = cleaned
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    if trimmed.is_empty() {
        return None;
    }
    Some(truncate_keeping_extension(trimmed, MAX_NAME_BYTES))
}

/// The longest extension kept through truncation, TDLib's own limit in
/// `clean_filename`.
const MAX_EXTENSION_CHARS: usize = 16;

/// Cuts `name` to at most `max` bytes, on a character boundary, from the end
/// of its stem: the extension stays, because a `.pdf` cut away leaves a file
/// nothing will open, and the cut never leaves the stem ending in the
/// whitespace the name's own end was trimmed of.
///
/// An extension that leaves no room for any stem is cut with the rest
/// instead: kept whole it would be the entire name — longer than `max`, or
/// a dot-leading, hidden file with no name at all.
fn truncate_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && name[dot + 1..].chars().count() <= MAX_EXTENSION_CHARS => {
            name.split_at(dot)
        }
        _ => (name, ""),
    };
    let kept = cut_at_most(stem, max.saturating_sub(extension.len()));
    if kept.is_empty() {
        return cut_at_most(name, max).to_owned();
    }
    format!("{kept}{extension}")
}

/// The longest start of `text` within `max` bytes that ends on a character,
/// without the whitespace the cut leaves at its end.
fn cut_at_most(text: &str, max: usize) -> &str {
    let mut cut = max.min(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].trim_end()
}

/// One character's lowercase form for comparing what was typed with a name,
/// with the Greek final sigma taken as the medial one, as Unicode case
/// folding does. `char::to_lowercase` has no context, so a capital sigma
/// always becomes `σ`, and a word's own final `ς` must compare equal to it.
pub(crate) fn fold_case(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
        .map(|lower| if lower == 'ς' { 'σ' } else { lower })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sigmas_fold_to_one() {
        let fold = |s: &str| s.chars().flat_map(fold_case).collect::<String>();
        assert_eq!(fold("ΝΊΚΟΣ"), fold("Νίκος"));
        assert_eq!(fold("Οδυσσέας"), "οδυσσέασ");
        assert_eq!(fold("ALICE"), "alice");
    }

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
        // A trailing `.` component is not the end of the path to `file_name`.
        assert_eq!(sanitize_file_name("a/b.txt/.").as_deref(), Some("b.txt"));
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
        assert_eq!(sanitize_file_name(". . ."), None);
    }

    /// To the sanitizer a slash is a separator wherever it comes from, so a
    /// title with one in it loses what is before it. The audio path keeps
    /// the band by replacing the slash before it gets here
    /// (`types::suggested_file_name`).
    #[test]
    fn a_slash_in_a_title_is_a_separator_to_the_sanitizer() {
        assert_eq!(
            sanitize_file_name("AC/DC - Back in Black").as_deref(),
            Some("DC - Back in Black")
        );
    }

    /// Whitespace and dots trimmed together, in any mix: trimming spaces
    /// first and dots second let the space behind a dot back in.
    #[test]
    fn leading_dots_and_spaces_are_trimmed_together() {
        assert_eq!(sanitize_file_name(". evil").as_deref(), Some("evil"));
        assert_eq!(sanitize_file_name(". . .x").as_deref(), Some("x"));
        assert_eq!(sanitize_file_name(" .hidden ").as_deref(), Some("hidden"));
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

    /// The extension is what makes the saved file open; the stem is what
    /// gives way. And a cut that lands among spaces does not leave them.
    #[test]
    fn truncation_keeps_the_extension_and_ends_on_a_character() {
        let long = "a".repeat(400) + ".pdf";
        let cleaned = sanitize_file_name(&long).expect("still a name");
        assert!(cleaned.ends_with("aaa.pdf"), "{cleaned}");
        assert_eq!(cleaned.len(), MAX_NAME_BYTES);

        let spaced = "a".repeat(250) + "        " + &"b".repeat(100) + ".pdf";
        let cleaned = sanitize_file_name(&spaced).expect("still a name");
        assert_eq!(cleaned, "a".repeat(250) + ".pdf");

        let unbroken = "a".repeat(254) + " " + &"b".repeat(10);
        let cleaned = sanitize_file_name(&unbroken).expect("still a name");
        assert_eq!(cleaned, "a".repeat(254));

        let wide = "é".repeat(200) + ".txt";
        let cleaned = sanitize_file_name(&wide).expect("still a name");
        assert!(cleaned.len() <= MAX_NAME_BYTES);
        assert!(cleaned.ends_with("é.txt"));
    }

    /// The cut holds to its limit whatever the limit is: an extension that
    /// would leave no stem is cut with the rest, never kept as the whole —
    /// too long, and hidden — name.
    #[test]
    fn an_extension_that_fills_the_limit_is_cut_with_the_rest() {
        assert_eq!(truncate_keeping_extension("abcdef.pdf", 4), "abcd");
        assert_eq!(
            truncate_keeping_extension("abcdef.verylongext", 8),
            "abcdef.v"
        );
        // Room for one character of stem is still room.
        assert_eq!(truncate_keeping_extension("abcdef.pdf", 5), "a.pdf");
        // Sixteen characters after the dot are an extension, as TDLib
        // counts one; seventeen are part of the name, and are cut with it.
        let sixteen = "b".repeat(16);
        assert_eq!(
            truncate_keeping_extension(&format!("{}.{sixteen}", "a".repeat(30)), 20),
            format!("aaa.{sixteen}")
        );
        let seventeen = "b".repeat(17);
        assert_eq!(
            truncate_keeping_extension(&format!("{}.{seventeen}", "a".repeat(30)), 20),
            "a".repeat(20)
        );
        // A stem cut inside its first wide character is no stem either.
        assert_eq!(truncate_keeping_extension("éé.pdf", 5), "éé.");
        assert_eq!(truncate_keeping_extension("éé.pdf", 4), "éé");
    }

    /// What can carry a name out of earshot: separators, fillers of the
    /// format-control kind, annotations, tag characters.
    #[test]
    fn the_wider_invisible_set_is_removed_from_spoken_text() {
        assert_eq!(sanitize_spoken("Pay\u{00AD}Pal"), "PayPal");
        assert_eq!(sanitize_spoken("a\u{180E}b\u{2065}c\u{206A}d"), "abcd");
        assert_eq!(
            sanitize_spoken("x\u{FFF9}hidden\u{FFFA}shown\u{FFFB}"),
            "xhiddenshown"
        );
        assert_eq!(sanitize_spoken("ok\u{E0041}\u{E0042}"), "ok");
        // A line or paragraph separator is a line break.
        assert_eq!(sanitize_spoken("one\u{2028}two\u{2029}"), "one\ntwo\n");
        // Hangul fillers are letters and stay.
        assert_eq!(sanitize_spoken("\u{3164}"), "\u{3164}");
    }

    /// A joiner between two emoji makes them one; inside a word it splits
    /// what the reader pronounces.
    #[test]
    fn a_joiner_survives_only_between_emoji() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(
            sanitize_spoken(&format!("{family} Smith")),
            format!("{family} Smith")
        );
        let rainbow = "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}";
        assert_eq!(sanitize_spoken(rainbow), rainbow);
        let doctor = "\u{1F9D1}\u{200D}\u{2695}\u{FE0F}";
        assert_eq!(sanitize_spoken(doctor), doctor);
        assert_eq!(sanitize_spoken("Ad\u{200D}min"), "Admin");
        assert_eq!(sanitize_spoken("\u{1F600}\u{200D}x"), "\u{1F600}x");
        assert_eq!(sanitize_spoken("\u{200D}\u{1F600}"), "\u{1F600}");
    }

    /// A subdivision flag is tag characters too, and stays a flag.
    #[test]
    fn a_subdivision_flag_keeps_its_tags() {
        let scotland = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}";
        assert_eq!(
            sanitize_spoken(&format!("Go {scotland}!")),
            format!("Go {scotland}!")
        );
        // Tags with no flag to spell, or a flag never closed, are hidden text.
        assert_eq!(sanitize_spoken("\u{1F3F4}\u{E0067}\u{E0062}"), "\u{1F3F4}");
        // So is a cancel tag that closes nothing, and tags before no flag.
        assert_eq!(sanitize_spoken("\u{1F3F4}\u{E007F}"), "\u{1F3F4}");
        assert_eq!(sanitize_spoken("a\u{E0067}\u{E0062}\u{E007F}"), "a");
        assert_eq!(sanitize_emoji(scotland), scotland);
    }

    /// A custom emoji's text is its uploader's: tag characters there spell
    /// out hidden text as surely as in a name, and a joiner between letters
    /// splits a word. Only the sequences that make one emoji keep them.
    #[test]
    fn an_emoji_label_keeps_joiners_and_tags_only_where_they_make_an_emoji() {
        assert_eq!(
            sanitize_emoji("\u{1F600}\u{E0069}\u{E0067}\u{E006E}"),
            "\u{1F600}"
        );
        assert_eq!(sanitize_emoji("no\u{200D}te"), "note");
        assert_eq!(sanitize_emoji("\u{1F3F4}\u{E0067}\u{E0062}"), "\u{1F3F4}");
        let doctor = "\u{1F9D1}\u{200D}\u{2695}\u{FE0F}";
        assert_eq!(sanitize_emoji(doctor), doctor);
        // One emoji has no lines.
        assert_eq!(sanitize_emoji("\u{1F600}\u{2028}"), "\u{1F600}");
    }

    /// A joiner is judged by what it ends up between: a removed control
    /// after it neither breaks the sequence nor lets the joiner into a word.
    #[test]
    fn a_joiner_is_judged_by_the_characters_kept_around_it() {
        let family = "\u{1F468}\u{200D}\u{1F469}";
        assert_eq!(
            sanitize_spoken("\u{1F468}\u{200D}\u{2066}\u{1F469}"),
            family
        );
        assert_eq!(
            sanitize_spoken("\u{1F468}\u{2066}\u{200D}\u{1F469}"),
            family
        );
        assert_eq!(sanitize_spoken("\u{1F468}\u{200D}\u{200B}x"), "\u{1F468}x");
    }

    /// Every component Unicode's recommended ZWJ sequences join, so none of
    /// those sequences loses its joiner: gender and profession signs, heart,
    /// snowflake, the black cat's square, a person facing right, a rainbow,
    /// fire, a speech bubble, a collision, a broken chain.
    #[test]
    fn no_emoji_sequence_loses_its_joiner() {
        for c in [
            '\u{2640}',
            '\u{2642}',
            '\u{2695}',
            '\u{2696}',
            '\u{2708}',
            '\u{2764}',
            '\u{2744}',
            '\u{26A7}',
            '\u{26D3}',
            '\u{2B1B}',
            '\u{2194}',
            '\u{2195}',
            '\u{27A1}',
            '\u{1F308}',
            '\u{1F525}',
            '\u{1F5E8}',
            '\u{1F4A5}',
            '\u{1F9B0}',
            '\u{1F3FB}',
            '\u{1FAF2}',
        ] {
            for sequence in [
                format!("\u{1F468}\u{200D}{c}"),
                format!("{c}\u{200D}\u{1F468}"),
            ] {
                assert_eq!(
                    sanitize_spoken(&sequence),
                    sequence,
                    "U+{:04X}",
                    u32::from(c)
                );
            }
        }
    }

    /// Format controls of particular scripts draw nothing either, and carry
    /// a name out of earshot the same way.
    #[test]
    fn script_format_controls_that_draw_nothing_are_removed() {
        assert_eq!(sanitize_spoken("a\u{1D173}b\u{1D17A}c"), "abc");
        assert_eq!(sanitize_spoken("a\u{13430}b\u{1343F}c"), "abc");
        assert_eq!(sanitize_spoken("a\u{1BCA0}b\u{1BCA3}c"), "abc");
        // The Arabic number sign is a format control that is drawn: it stays.
        assert_eq!(sanitize_spoken("\u{0600}12"), "\u{0600}12");
    }
}
