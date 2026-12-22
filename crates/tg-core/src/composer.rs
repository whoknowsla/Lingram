//! Composer state per open chat: text, reply/edit header, draft snapshots.
//! Pure state —
//! the GTK layer owns the actual text widget and mirrors it here on change;
//! debounce timing lives with the widget, snapshot/merge rules live here.

use std::ops::Range;

use crate::types::{Draft, FormattedText, MessageId};

#[derive(Debug, Clone, PartialEq, Default)]
pub enum ComposerHeader {
    #[default]
    None,
    Reply {
        message_id: MessageId,
        /// Sender display name for "Replying to {name}".
        sender: String,
        /// Trimmed target preview (a11y improvement §8.3).
        preview: String,
    },
    Edit {
        message_id: MessageId,
        /// The message as sent and what the message box holds for it.
        text: EditText,
    },
}

/// Entity types TDLib finds in a text by itself. They are never sent — the
/// server and TDLib detect them again in whatever text an edit leaves — so
/// they are no part of what an edit has to keep.
const DETECTED_ENTITY_TYPES: [&str; 9] = [
    "textEntityTypeMention",
    "textEntityTypeHashtag",
    "textEntityTypeCashtag",
    "textEntityTypeBotCommand",
    "textEntityTypeUrl",
    "textEntityTypeEmailAddress",
    "textEntityTypePhoneNumber",
    "textEntityTypeBankCardNumber",
    "textEntityTypeMediaTimestamp",
];

/// The one kind of entity the message box holds: a person named without a
/// username, which Markdown cannot write.
const MENTION_NAME: &str = "textEntityTypeMentionName";

/// Entity types whose text is code: Markdown markers inside it are text.
const CODE_ENTITY_TYPES: [&str; 3] = [
    "textEntityTypeCode",
    "textEntityTypePre",
    "textEntityTypePreCode",
];

/// A message being edited: its text as it was sent, and what the message box
/// holds for it.
///
/// The message box is Markdown, as when a message is written. When the
/// message's formatting can be written as Markdown the box holds — TDLib's
/// `getMarkdownText` — and that reads back as exactly the message
/// (`parseMarkdown`), the box holds those markers and the edit is the box
/// parsed again, so the formatting can be changed by its markers.
///
/// Otherwise the box holds the text as it reads, named mentions included,
/// and an edit keeps the formatting of everything the user left as it was:
/// only the stretch they changed is read as Markdown. That covers a message
/// whose text has marker characters that are not formatting (`__init__`,
/// `**`), which TDLib's Markdown cannot escape, and formatting the box cannot
/// hold (underline, custom emoji, quotes).
#[derive(Debug, Clone, PartialEq)]
pub struct EditText {
    /// The message's text with the entities a send carries.
    original: FormattedText,
    /// What the message box is loaded with: text and named mentions only.
    in_box: FormattedText,
    /// Whether `in_box` is Markdown that parses back to `original`.
    markdown: bool,
}

impl EditText {
    /// `markdown` is `original` written as Markdown (`getMarkdownText`);
    /// `parse` is TDLib's `parseMarkdown`.
    pub fn new(
        original: &FormattedText,
        markdown: &FormattedText,
        parse: impl Fn(&FormattedText) -> FormattedText,
    ) -> Self {
        let original = FormattedText {
            text: original.text.clone(),
            entities: serde_json::Value::Array(
                entity_list(&original.entities)
                    .filter(|entity| !DETECTED_ENTITY_TYPES.contains(&entity_type(entity)))
                    .cloned()
                    .collect(),
            ),
        };
        let source = box_form(markdown);
        if same_formatted_text(&parse(&source), &original) {
            return Self {
                original,
                in_box: source,
                markdown: true,
            };
        }
        Self {
            in_box: box_form(&original),
            original,
            markdown: false,
        }
    }

    /// What the message box shows while the edit is written.
    pub fn in_box(&self) -> &FormattedText {
        &self.in_box
    }

    /// Whether the box holds the message as Markdown markers rather than as
    /// the text reads.
    pub fn is_markdown(&self) -> bool {
        self.markdown
    }

    /// The message's new text for what the box now holds, or `None` when the
    /// box still holds what it was loaded with — an edit that changes
    /// nothing is not sent (`MESSAGE_NOT_MODIFIED`).
    pub fn edited(
        &self,
        now: &FormattedText,
        parse: impl Fn(&FormattedText) -> FormattedText,
    ) -> Option<FormattedText> {
        if same_formatted_text(now, &self.in_box) {
            return None;
        }
        Some(if self.markdown {
            parse(now)
        } else {
            splice_edit(&self.original, now, parse)
        })
    }
}

fn entity_list(entities: &serde_json::Value) -> impl Iterator<Item = &serde_json::Value> {
    entities.as_array().into_iter().flatten()
}

fn entity_type(entity: &serde_json::Value) -> &str {
    entity["type"]["@type"].as_str().unwrap_or("")
}

/// An entity's `[start, end)` in UTF-16 units, or `None` for a malformed one.
fn entity_span(entity: &serde_json::Value) -> Option<(usize, usize)> {
    let offset = usize::try_from(entity["offset"].as_i64()?).ok()?;
    let length = usize::try_from(entity["length"].as_i64()?).ok()?;
    (length > 0).then_some((offset, offset.checked_add(length)?))
}

fn with_span(entity: &serde_json::Value, start: usize, end: usize) -> serde_json::Value {
    let mut out = entity.clone();
    out["offset"] = serde_json::Value::from(start);
    out["length"] = serde_json::Value::from(end - start);
    out
}

/// `text` as the message box holds it: its named mentions and no other
/// entity, in order, a run of one person's mention as one span — the form
/// the box's own text is read back in.
fn box_form(text: &FormattedText) -> FormattedText {
    let mut mentions: Vec<(usize, usize, &serde_json::Value)> = entity_list(&text.entities)
        .filter(|entity| entity_type(entity) == MENTION_NAME)
        .filter_map(|entity| entity_span(entity).map(|(start, end)| (start, end, entity)))
        .collect();
    mentions.sort_by_key(|&(start, end, _)| (start, end));
    let mut merged: Vec<(usize, usize, &serde_json::Value)> = Vec::new();
    for (start, end, entity) in mentions {
        match merged.last_mut() {
            Some(last) if last.1 == start && last.2["type"] == entity["type"] => last.1 = end,
            _ => merged.push((start, end, entity)),
        }
    }
    FormattedText {
        text: text.text.clone(),
        entities: serde_json::Value::Array(
            merged
                .into_iter()
                .map(|(start, end, entity)| {
                    serde_json::json!({
                        "@type": "textEntity",
                        "offset": start,
                        "length": end - start,
                        "type": entity["type"].clone(),
                    })
                })
                .collect(),
        ),
    }
}

/// Equal text with equal entities, whatever order the entities are listed in.
fn same_formatted_text(a: &FormattedText, b: &FormattedText) -> bool {
    fn spans(text: &FormattedText) -> Vec<(i64, i64, String)> {
        let mut spans: Vec<_> = entity_list(&text.entities)
            .map(|entity| {
                (
                    entity["offset"].as_i64().unwrap_or(-1),
                    entity["length"].as_i64().unwrap_or(-1),
                    entity["type"].to_string(),
                )
            })
            .collect();
        spans.sort();
        spans
    }
    a.text == b.text && spans(a) == spans(b)
}

/// TDLib's Markdown marker characters. An unchanged stretch holding one is
/// never joined to a change around it, so it is never read as Markdown.
const MARKDOWN_MARKERS: [char; 9] = ['_', '*', '~', '|', '`', '[', ']', '(', ')'];

/// One stretch the user changed, in UTF-16 units: `old` in the message, `new`
/// in the box. Between two of them, and around them, the texts are equal.
#[derive(Debug, Clone, PartialEq)]
struct Stretch {
    old: Range<usize>,
    new: Range<usize>,
}

impl Stretch {
    fn size(&self) -> usize {
        self.old.len().max(self.new.len())
    }

    /// Whether `[start, end)` of the message holds this change inside it,
    /// so its formatting stretches over what replaced it: a replacement
    /// wholly within, or an insertion strictly within, as typing inside bold
    /// text stays bold.
    fn inside(&self, start: usize, end: usize) -> bool {
        if self.old.is_empty() {
            start < self.old.start && self.old.start < end
        } else {
            start <= self.old.start && self.old.end <= end
        }
    }

    /// Whether this change altered any of `[start, end)` of the message.
    fn touches(&self, start: usize, end: usize) -> bool {
        if self.old.is_empty() {
            start < self.old.start && self.old.start < end
        } else {
            self.old.start < end && start < self.old.end
        }
    }
}

/// The stretches `now` differs from `original` in, by a character diff
/// ([`crate::diff`]), so none starts or ends inside a surrogate pair. Each
/// is widened to take whole any of the box's named mentions (`mentions`) it
/// cuts; changes that then touch are one. A short equal stretch between two
/// changes — no longer than either, as a letter Myers kept equal inside a
/// rewritten word — joins them, unless it holds a Markdown marker or the
/// whole of one of the message's spans (`formatted`): typed over "run",
/// `**use**` is one change and reads as bold, and nothing the user left
/// alone is read as Markdown or loses its formatting.
fn changed_stretches(
    original: &str,
    now: &str,
    mentions: &[(usize, usize)],
    formatted: &[(usize, usize)],
) -> Vec<Stretch> {
    fn utf16_offsets(chars: &[char]) -> Vec<usize> {
        let mut offsets = Vec::with_capacity(chars.len() + 1);
        let mut at = 0;
        offsets.push(at);
        for c in chars {
            at += c.len_utf16();
            offsets.push(at);
        }
        offsets
    }
    let old: Vec<char> = original.chars().collect();
    let new: Vec<char> = now.chars().collect();
    let (old_at, new_at) = (utf16_offsets(&old), utf16_offsets(&new));
    let after: Vec<u16> = now.encode_utf16().collect();
    let mut stretches: Vec<Stretch> = crate::diff::changes(&old, &new)
        .into_iter()
        .map(|change| Stretch {
            old: old_at[change.old.start]..old_at[change.old.end],
            new: new_at[change.new.start]..new_at[change.new.end],
        })
        .collect();
    loop {
        let mut changed = false;
        // A mention a change cuts goes into it whole, no further than the
        // equal text before or after it (beyond that is the next change).
        for i in 0..stretches.len() {
            let floor = if i == 0 { 0 } else { stretches[i - 1].new.end };
            let ceiling = stretches
                .get(i + 1)
                .map_or(after.len(), |next| next.new.start);
            let stretch = &mut stretches[i];
            for &(start, end) in mentions {
                if start < stretch.new.start && stretch.new.start < end {
                    let by = (stretch.new.start - start).min(stretch.new.start - floor);
                    if by > 0 {
                        stretch.new.start -= by;
                        stretch.old.start -= by;
                        changed = true;
                    }
                }
                if start < stretch.new.end && stretch.new.end < end {
                    let by = (end - stretch.new.end).min(ceiling - stretch.new.end);
                    if by > 0 {
                        stretch.new.end += by;
                        stretch.old.end += by;
                        changed = true;
                    }
                }
            }
        }
        let mut joined: Vec<Stretch> = Vec::with_capacity(stretches.len());
        for stretch in stretches {
            if let Some(last) = joined.last_mut() {
                let gap = last.new.end..stretch.new.start;
                let old_gap = last.old.end..stretch.old.start;
                let touching = gap.is_empty();
                let short = gap.len() <= last.size() && gap.len() <= stretch.size();
                let join = touching
                    || (short
                        && !String::from_utf16_lossy(&after[gap.clone()])
                            .contains(&MARKDOWN_MARKERS[..])
                        && !formatted
                            .iter()
                            .any(|&(start, end)| old_gap.start <= start && end <= old_gap.end));
                if join {
                    last.old.end = stretch.old.end;
                    last.new.end = stretch.new.end;
                    changed = true;
                    continue;
                }
            }
            joined.push(stretch);
        }
        stretches = joined;
        if !changed {
            return stretches;
        }
    }
}

/// What the user typed in one change, read as Markdown: the markup taken out
/// and made formatting, every other character kept exactly.
///
/// TDLib's `parseMarkdown` runs `fix_formatted_text`, which empties a text of
/// nothing but spaces and newlines (`remove_invalid_entities` finds no other
/// character) and cleans what it keeps (`clean_input_string`: a tab or other
/// control character becomes a space, a carriage return goes). It does not
/// trim here (`skip_trim`). So the whitespace around a change is kept as
/// typed and never given to the parser, a change of only whitespace is not
/// parsed at all, and a change the parser altered in any way but taking
/// markup out stays as typed: a newline put for a space, or a space typed
/// between two words, is never lost.
fn read_as_markdown(
    typed: FormattedText,
    parse: &impl Fn(&FormattedText) -> FormattedText,
) -> FormattedText {
    let text = typed.text.as_str();
    let core_start = text.len() - text.trim_start().len();
    let core_end = text.trim_end().len();
    if core_start >= core_end {
        return typed;
    }
    let lead = text[..core_start].encode_utf16().count();
    let core_units = text[core_start..core_end].encode_utf16().count();
    // A mention reaching into the whitespace: keep it all as typed.
    if entity_list(&typed.entities)
        .filter_map(entity_span)
        .any(|(s, e)| s < lead || e > lead + core_units)
    {
        return typed;
    }
    let core = FormattedText {
        text: text[core_start..core_end].to_owned(),
        entities: serde_json::Value::Array(
            entity_list(&typed.entities)
                .filter_map(|entity| {
                    let (s, e) = entity_span(entity)?;
                    Some(with_span(entity, s - lead, e - lead))
                })
                .collect(),
        ),
    };
    let parsed = parse(&core);
    if !only_markup_removed(&core.text, &parsed) {
        return typed;
    }
    let entities = entity_list(&parsed.entities)
        .filter_map(|entity| {
            let (s, e) = entity_span(entity)?;
            Some(with_span(entity, lead + s, lead + e))
        })
        .collect();
    FormattedText {
        text: format!(
            "{}{}{}",
            &text[..core_start],
            parsed.text,
            &text[core_end..]
        ),
        entities: serde_json::Value::Array(entities),
    }
}

/// How a code span was written, as TDLib's `parse_pre_entities_v3` reads it.
enum Fence {
    /// `` `code` ``.
    Code,
    /// ```` ```code``` ````, or with a newline right after the opening fence,
    /// which TDLib drops when code follows it.
    Pre,
    /// ```` ```language\ncode``` ````: the language is the entity's own.
    PreCode(Vec<char>),
}

impl Fence {
    /// Where `typed` past this span ends, when the span is written there
    /// exactly: fence, opening line, `code` character for character, fence.
    fn written_at(&self, typed: &[char], code: &[char]) -> Option<usize> {
        let fence: &[char] = match self {
            Fence::Code => &['`'],
            Fence::Pre | Fence::PreCode(_) => &['`', '`', '`'],
        };
        let after_fence = typed.strip_prefix(fence)?;
        let openings: Vec<Vec<char>> = match self {
            Fence::Code => vec![Vec::new()],
            Fence::Pre => vec![vec!['\n'], Vec::new()],
            Fence::PreCode(language) => vec![language.iter().copied().chain(['\n']).collect()],
        };
        openings.iter().find_map(|opening| {
            let rest = after_fence.strip_prefix(opening.as_slice())?;
            let rest = rest.strip_prefix(code)?;
            rest.starts_with(fence)
                .then(|| typed.len() - rest.len() + fence.len())
        })
    }
}

/// Whether `parsed` is `typed` with only Markdown markup taken out, and
/// nothing else dropped or changed; otherwise the caller keeps the text as
/// typed.
///
/// The markup TDLib's parser took out is read off what it made of it, not
/// guessed from matching characters: where a code entity starts, the typed
/// text must hold its fence, opening line (an entity's language) and code
/// exactly; where a link's text ends, `](` and the address up to the first
/// `)`, as `find_text_url_entities_v3` reads it (the entity's URL is TDLib's
/// cleaned copy, not what was typed); where it starts, its `[`. Everywhere
/// else only the characters of a bold, italic, strikethrough or spoiler
/// marker may be skipped. One pass over the typed text, each code span and
/// address read once: linear in the fragment.
fn only_markup_removed(typed: &str, parsed: &FormattedText) -> bool {
    let typed: Vec<char> = typed.chars().collect();
    let kept: Vec<char> = parsed.text.chars().collect();
    // The character each UTF-16 offset of the parsed text begins.
    let mut char_at = vec![None; parsed.text.encode_utf16().count() + 1];
    let mut unit = 0;
    for (index, c) in kept.iter().enumerate() {
        char_at[unit] = Some(index);
        unit += c.len_utf16();
    }
    char_at[unit] = Some(kept.len());

    let mut fences: Vec<(usize, usize, Fence)> = Vec::new();
    let mut link_starts: Vec<usize> = Vec::new();
    let mut link_ends: Vec<usize> = Vec::new();
    for entity in entity_list(&parsed.entities) {
        let Some((start, end)) = entity_span(entity) else {
            continue;
        };
        let (Some(Some(start)), Some(Some(end))) = (char_at.get(start), char_at.get(end)) else {
            return false;
        };
        let (start, end) = (*start, *end);
        match entity_type(entity) {
            "textEntityTypeCode" => fences.push((start, end, Fence::Code)),
            "textEntityTypePre" => fences.push((start, end, Fence::Pre)),
            "textEntityTypePreCode" => {
                let language = entity["type"]["language"].as_str().unwrap_or("");
                fences.push((start, end, Fence::PreCode(language.chars().collect())));
            }
            "textEntityTypeTextUrl" => {
                link_starts.push(start);
                link_ends.push(end);
            }
            _ => {}
        }
    }
    fences.sort_by_key(|&(start, _, _)| start);
    link_starts.sort_unstable();
    link_ends.sort_unstable();

    let (mut t, mut p) = (0, 0);
    let (mut fence, mut link_start, mut link_end) = (0, 0, 0);
    while t < typed.len() {
        let c = typed[t];
        if c == '`' {
            if let Some((start, end, written)) = fences.get(fence) {
                if *start == p {
                    if let Some(after) = written.written_at(&typed[t..], &kept[*start..*end]) {
                        t += after;
                        p = *end;
                        fence += 1;
                        continue;
                    }
                }
            }
        }
        if c == ']' && link_ends.get(link_end) == Some(&p) && typed.get(t + 1) == Some(&'(') {
            let Some(close) = typed[t + 2..].iter().position(|&c| c == ')') else {
                return false;
            };
            t += 2 + close + 1;
            link_end += 1;
            continue;
        }
        if c == '[' && link_starts.get(link_start) == Some(&p) {
            t += 1;
            link_start += 1;
            continue;
        }
        if kept.get(p) == Some(&c) {
            t += 1;
            p += 1;
            continue;
        }
        if matches!(c, '*' | '_' | '~' | '|') {
            t += 1;
            continue;
        }
        return false;
    }
    p == kept.len()
        && fence == fences.len()
        && link_start == link_starts.len()
        && link_end == link_ends.len()
}

/// The edit of a message the box holds as plain text: what the user left
/// alone keeps the message's own formatting, moved with the text, and only
/// what they typed is read as Markdown — each change on its own, and not
/// inside code — so formatting typed into a change still applies.
///
/// The changes are the stretches of [`changed_stretches`]. Formatting around
/// a change stretches over what replaced it; formatting a change cuts keeps
/// only its untouched part; formatting wholly inside a change went with the
/// text. A custom emoji whose character was touched is dropped, since it no
/// longer names its emoji. Named mentions are taken from the box.
fn splice_edit(
    original: &FormattedText,
    now: &FormattedText,
    parse: impl Fn(&FormattedText) -> FormattedText,
) -> FormattedText {
    let before: Vec<u16> = original.text.encode_utf16().collect();
    let after: Vec<u16> = now.text.encode_utf16().collect();
    let mentions: Vec<(usize, usize, &serde_json::Value)> = entity_list(&now.entities)
        .filter(|entity| entity_type(entity) == MENTION_NAME)
        .filter_map(|entity| entity_span(entity).map(|(s, e)| (s, e, entity)))
        .filter(|&(_, end, _)| end <= after.len())
        .collect();
    let originals: Vec<(usize, usize, &serde_json::Value)> = entity_list(&original.entities)
        .filter(|entity| entity_type(entity) != MENTION_NAME)
        .filter_map(|entity| entity_span(entity).map(|(s, e)| (s, e, entity)))
        .filter(|&(_, end, _)| end <= before.len())
        .collect();
    let stretches = changed_stretches(
        &original.text,
        &now.text,
        &mentions.iter().map(|&(s, e, _)| (s, e)).collect::<Vec<_>>(),
        &originals
            .iter()
            .map(|&(s, e, _)| (s, e))
            .collect::<Vec<_>>(),
    );
    let within = |stretch: &Stretch, start: usize, end: usize| {
        stretch.new.start <= start && end <= stretch.new.end
    };

    let mut text: Vec<u16> = Vec::with_capacity(after.len());
    let mut entities: Vec<serde_json::Value> = Vec::new();
    // Where each change's text ended up in the edited text.
    let mut results: Vec<Range<usize>> = Vec::with_capacity(stretches.len());
    let mut copied = 0;
    for stretch in &stretches {
        text.extend_from_slice(&before[copied..stretch.old.start]);
        let typed = FormattedText {
            text: String::from_utf16_lossy(&after[stretch.new.clone()]),
            entities: serde_json::Value::Array(
                mentions
                    .iter()
                    .filter(|&&(s, e, _)| within(stretch, s, e))
                    .map(|&(s, e, entity)| {
                        with_span(entity, s - stretch.new.start, e - stretch.new.start)
                    })
                    .collect(),
            ),
        };
        let in_code = originals.iter().any(|&(s, e, entity)| {
            CODE_ENTITY_TYPES.contains(&entity_type(entity)) && stretch.inside(s, e)
        });
        let read = if in_code {
            typed
        } else {
            read_as_markdown(typed, &parse)
        };
        let start = text.len();
        for entity in entity_list(&read.entities) {
            if let Some((s, e)) = entity_span(entity) {
                entities.push(with_span(entity, start + s, start + e));
            }
        }
        text.extend(read.text.encode_utf16());
        results.push(start..text.len());
        copied = stretch.old.end;
    }
    text.extend_from_slice(&before[copied..]);

    // Where a span of the message starts and ends in the edited text.
    let changes = || stretches.iter().zip(&results);
    let map_start = |s: usize| {
        let mut shift = (0, 0);
        for (stretch, result) in changes() {
            if s < stretch.old.start {
                break;
            }
            if s == stretch.old.start {
                // An insertion at the start of a span is before it.
                return if stretch.old.is_empty() {
                    result.end
                } else {
                    result.start
                };
            }
            if s < stretch.old.end {
                return result.end;
            }
            shift = (stretch.old.end, result.end);
        }
        s - shift.0 + shift.1
    };
    let map_end = |e: usize| {
        let mut shift = (0, 0);
        for (stretch, result) in changes() {
            if e <= stretch.old.start {
                break;
            }
            if e < stretch.old.end {
                return result.start;
            }
            if e == stretch.old.end {
                return result.end;
            }
            shift = (stretch.old.end, result.end);
        }
        e - shift.0 + shift.1
    };
    for &(s, e, entity) in &originals {
        let custom_emoji = entity_type(entity) == "textEntityTypeCustomEmoji";
        if custom_emoji && stretches.iter().any(|stretch| stretch.touches(s, e)) {
            // Its character was changed: it no longer names that emoji.
            continue;
        }
        let (start, end) = (map_start(s), map_end(e));
        if end > start {
            entities.push(with_span(entity, start, end));
        }
    }
    // The box's mentions outside every change, moved as the text before
    // them moved; those inside one came back with it.
    for &(s, e, entity) in &mentions {
        if stretches.iter().any(|stretch| within(stretch, s, e)) {
            continue;
        }
        let shift = changes()
            .take_while(|(stretch, _)| stretch.new.end <= s)
            .last()
            .map_or((0, 0), |(stretch, result)| (stretch.new.end, result.end));
        entities.push(with_span(
            entity,
            s - shift.0 + shift.1,
            e - shift.0 + shift.1,
        ));
    }
    entities.sort_by_key(|entity| entity_span(entity).map(|(s, _)| s));
    FormattedText {
        text: String::from_utf16_lossy(&text),
        entities: serde_json::Value::Array(entities),
    }
}

#[derive(Debug)]
pub struct Composer {
    pub text: String,
    /// Entities mirrored from rich spans in the GTK buffer. Named mentions
    /// must survive draft round-trips and edits even though the visible text
    /// is just the person's name.
    ///
    /// Raw TDLib entities, as [`FormattedText`] carries them everywhere.
    /// Private, so they only ever arrive with the text they belong to — a
    /// whole `FormattedText` from the widget, a draft or an edit — and are
    /// read the same way, through [`Composer::formatted_text`].
    entities: serde_json::Value,
    pub header: ComposerHeader,
    /// True once the user typed since the last draft application/flush;
    /// remote drafts are ignored while dirty (last-writer-wins with local
    /// priority).
    dirty: bool,
    /// Last draft state pushed to TDLib, to skip redundant round-trips.
    last_saved: Option<Draft>,
    /// What the composer held when an edit began, put back when it ends.
    before_edit: Option<BeforeEdit>,
    /// Edits begun in this composer, so each has its own [`EditTicket`].
    edits_begun: u64,
}

/// Names one edit for as long as the box holds it. An edit's answer comes
/// back after the user may have cancelled it, or cancelled and begun
/// another edit of the same message; the ticket taken when it was sent ends
/// that edit and no other ([`Composer::finish_edit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditTicket {
    message_id: MessageId,
    serial: u64,
}

/// The header a deletion took away ([`Composer::drop_deleted_target`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DroppedHeader {
    /// The reply's target went; what was being written stays.
    Reply,
    /// The message being edited went; the edit ended as a cancel ends it.
    Edit,
}

/// The draft an edit displaced. It is saved before an edit and shown again
/// afterwards; keeping it here does that without a round-trip, and keeps the
/// edit's text out of it.
#[derive(Debug)]
struct BeforeEdit {
    text: String,
    entities: serde_json::Value,
    header: ComposerHeader,
    dirty: bool,
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            text: String::new(),
            entities: serde_json::Value::Array(Vec::new()),
            header: ComposerHeader::None,
            dirty: false,
            last_saved: None,
            before_edit: None,
            edits_begun: 0,
        }
    }
}

impl Composer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The message a send should reply to, if the header says so. An edit
    /// header names a message too, but replacing one is not replying to it.
    pub fn reply_to(&self) -> Option<MessageId> {
        match self.header {
            ComposerHeader::Reply { message_id, .. } => Some(message_id),
            _ => None,
        }
    }

    pub fn is_editing(&self) -> bool {
        matches!(self.header, ComposerHeader::Edit { .. })
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Mirrors a text change from the widget.
    pub fn set_text_from_user(&mut self, text: String) {
        self.set_formatted_text_from_user(FormattedText::plain(text));
    }

    pub fn set_formatted_text_from_user(&mut self, text: FormattedText) {
        if self.text != text.text || self.entities != text.entities {
            self.text = text.text;
            self.entities = text.entities;
            self.dirty = true;
        }
    }

    pub fn formatted_text(&self) -> FormattedText {
        FormattedText {
            text: self.text.clone(),
            entities: self.entities.clone(),
        }
    }

    /// Starts replying to `message_id`, and says whether it did.
    ///
    /// A reply replaces an existing reply header; edit state is exclusive
    /// and must be cancelled explicitly first, so while editing nothing
    /// changes and this returns false — the caller must not then announce a
    /// reply the composer never took.
    ///
    /// Naming the message already replied to changes only what the header
    /// says, not the draft — which is how the reply header of an applied
    /// draft is filled in — so it leaves the composer as clean as it was.
    pub fn begin_reply(&mut self, message_id: MessageId, sender: String, preview: String) -> bool {
        if self.is_editing() {
            return false;
        }
        let retargeted = self.reply_to() != Some(message_id);
        self.header = ComposerHeader::Reply {
            message_id,
            sender,
            preview,
        };
        self.dirty |= retargeted;
        true
    }

    /// Enters edit mode, the box holding [`EditText::in_box`]. The draft
    /// being written is set aside, not saved or lost: while editing, drafts
    /// are not saved, and the draft comes back when the edit ends either
    /// way. Moving from one edit straight to another keeps the draft from
    /// before the first.
    ///
    /// The draft comes back as it was when the edit began. Another device may
    /// have changed it meanwhile, and [`apply_draft`](Self::apply_draft)
    /// ignores drafts while an edit holds the box, so whoever ends the edit
    /// applies the scope's current draft as a remote one afterwards: it
    /// replaces the put-back draft only when that held nothing unsaved.
    pub fn begin_edit(&mut self, message_id: MessageId, text: EditText) {
        if self.before_edit.is_none() {
            self.before_edit = Some(BeforeEdit {
                text: std::mem::take(&mut self.text),
                entities: std::mem::replace(
                    &mut self.entities,
                    serde_json::Value::Array(Vec::new()),
                ),
                header: std::mem::take(&mut self.header),
                dirty: self.dirty,
            });
        }
        self.text = text.in_box.text.clone();
        self.entities = text.in_box.entities.clone();
        self.header = ComposerHeader::Edit { message_id, text };
        self.edits_begun += 1;
    }

    /// The edit the box holds now, to be ended by its answer.
    pub fn edit_ticket(&self) -> Option<EditTicket> {
        match self.header {
            ComposerHeader::Edit { message_id, .. } => Some(EditTicket {
                message_id,
                serial: self.edits_begun,
            }),
            _ => None,
        }
    }

    /// A confirmed edit ends the edit it was sent from, putting back the
    /// draft it displaced, and says whether it did. An edit cancelled
    /// meanwhile, or replaced by another, is not this one: the composer is
    /// left alone, since ending it as a send would clear the draft that came
    /// back, and the next flush would delete it on the server.
    pub fn finish_edit(&mut self, ticket: EditTicket) -> bool {
        if self.edit_ticket() != Some(ticket) {
            return false;
        }
        self.end_edit();
        true
    }

    /// Takes away a header whose message is among `deleted`. A reply loses
    /// its target and keeps what was written; an edit ends exactly as a
    /// cancel ends it, its draft put back — the edit's own text is of no
    /// use once there is no message to replace.
    ///
    /// The reply of a draft an edit set aside loses a deleted target too, as
    /// it would have in the box: otherwise "Replying to" a message that is
    /// gone comes back when the edit ends. That changes nothing on screen
    /// now, so it is not reported.
    pub fn drop_deleted_target(&mut self, deleted: &[MessageId]) -> Option<DroppedHeader> {
        if let Some(before) = self.before_edit.as_mut() {
            if let ComposerHeader::Reply { message_id, .. } = before.header {
                if deleted.contains(&message_id) {
                    before.header = ComposerHeader::None;
                    before.dirty = true;
                }
            }
        }
        let (target, dropped) = match &self.header {
            ComposerHeader::None => return None,
            ComposerHeader::Reply { message_id, .. } => (*message_id, DroppedHeader::Reply),
            ComposerHeader::Edit { message_id, .. } => (*message_id, DroppedHeader::Edit),
        };
        if !deleted.contains(&target) {
            return None;
        }
        self.cancel_header();
        Some(dropped)
    }

    /// What the box holds, as the draft it would save: `None` when blank.
    pub fn draft(&self) -> Option<Draft> {
        self.snapshot()
    }

    /// Escape: cancel header. Returns true when something was cancelled.
    /// Cancelling an edit puts back the draft it displaced.
    pub fn cancel_header(&mut self) -> bool {
        match &self.header {
            ComposerHeader::None => false,
            ComposerHeader::Edit { .. } => {
                self.end_edit();
                true
            }
            ComposerHeader::Reply { .. } => {
                self.header = ComposerHeader::None;
                self.dirty = true;
                true
            }
        }
    }

    /// Clears text + header after a successful send. A submitted edit
    /// instead puts back the draft it displaced, which was never sent.
    pub fn clear_after_send(&mut self) {
        if self.is_editing() {
            self.end_edit();
            return;
        }
        self.text.clear();
        self.entities = serde_json::Value::Array(Vec::new());
        self.header = ComposerHeader::None;
        self.dirty = true;
    }

    /// Leaves edit mode with the composer exactly as it was before it,
    /// `dirty` included: a draft that had been typed but not yet flushed is
    /// still unflushed, and one that matched the server still matches it.
    fn end_edit(&mut self) {
        let before = self.before_edit.take().unwrap_or(BeforeEdit {
            text: String::new(),
            entities: serde_json::Value::Array(Vec::new()),
            header: ComposerHeader::None,
            dirty: self.dirty,
        });
        self.text = before.text;
        self.entities = before.entities;
        self.header = before.header;
        self.dirty = before.dirty;
    }

    /// Applies a draft (chat open or remote update). Remote drafts apply
    /// only when the composer is not dirty; equal content is a no-op. While
    /// an edit holds the box no draft applies; the one current when the edit
    /// ends is applied then ([`begin_edit`](Self::begin_edit)).
    /// Returns true when the composer content changed (caller re-renders +
    /// announces "Draft restored").
    pub fn apply_draft(&mut self, draft: Option<&Draft>, remote: bool) -> bool {
        if self.is_editing() || (remote && self.dirty) {
            return false;
        }
        let (new_text, new_entities, new_reply) = match draft {
            Some(d) => (
                d.text.text.clone(),
                d.text.entities.clone(),
                d.reply_to_message_id,
            ),
            None => (String::new(), serde_json::Value::Array(Vec::new()), None),
        };
        let current_reply = self.reply_to();
        if self.text == new_text && self.entities == new_entities && current_reply == new_reply {
            // Nothing to show, but the composer now holds what the server
            // holds: it is clean, and the next flush has nothing to send.
            self.dirty = false;
            self.last_saved = self.snapshot();
            return false;
        }
        self.text = new_text;
        self.entities = new_entities;
        // A draft whose text changed under the same reply keeps the header
        // already resolved for it; only a different target starts blank.
        if current_reply != new_reply {
            self.header = match new_reply {
                // Sender/preview resolved by the controller afterwards.
                Some(id) => ComposerHeader::Reply {
                    message_id: id,
                    sender: String::new(),
                    preview: String::new(),
                },
                None => ComposerHeader::None,
            };
        }
        self.dirty = false;
        // In the composer's own normal form, which `draft_to_flush` compares
        // against: a blank draft is "no draft", and recording it as one
        // would have the next flush clear it on the server for nothing.
        self.last_saved = self.snapshot();
        true
    }

    /// Draft snapshot for `setChatDraftMessage`. `None` = draft unchanged
    /// since last flush (skip the round-trip); `Some(None)` = clear the
    /// draft; `Some(Some(d))` = save `d`. Editing suppresses saving.
    pub fn draft_to_flush(&mut self) -> Option<Option<Draft>> {
        if self.is_editing() {
            return None;
        }
        let snapshot = self.snapshot();
        if snapshot == self.last_saved {
            return None;
        }
        self.last_saved = snapshot.clone();
        self.dirty = false;
        Some(snapshot)
    }

    fn snapshot(&self) -> Option<Draft> {
        let reply = self.reply_to();
        let draft = Draft {
            reply_to_message_id: reply,
            text: self.formatted_text(),
        };
        (!draft.is_empty()).then_some(draft)
    }
}

/// Splits formatted text into chunks of at most `limit` UTF-16 code units,
/// preserving entities per chunk (entities crossing a boundary are clipped;
/// TDLib entity offsets are UTF-16).
///
/// Every chunk holds at least one whole code point, so a `limit` too small
/// for a surrogate pair (or zero) still makes progress: such a chunk is the
/// one pair, over the limit, rather than a loop that never ends.
pub fn split_formatted_text(text: &FormattedText, limit: usize) -> Vec<FormattedText> {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    if units.len() <= limit {
        return vec![text.clone()];
    }
    let limit = limit.max(1);
    let mut parts = Vec::new();
    let mut start = 0usize;
    while start < units.len() {
        let mut end = (start + limit).min(units.len());
        // Never split a surrogate pair.
        if end < units.len() && (0xDC00..0xE000).contains(&units[end]) {
            end -= 1;
            if end == start {
                end = (start + 2).min(units.len());
            }
        }
        // Prefer breaking at the last newline/space inside the chunk.
        if end < units.len() {
            let window = &units[start..end];
            if let Some(pos) = window
                .iter()
                .rposition(|&u| u == u16::from(b'\n') || u == u16::from(b' '))
            {
                if pos > limit / 2 {
                    end = start + pos + 1;
                }
            }
            end = character_boundary_at_or_before(&units, start, end);
        }
        let chunk = String::from_utf16_lossy(&units[start..end]);
        let entities = clip_entities(&text.entities, start as i64, end as i64);
        parts.push(FormattedText {
            text: chunk,
            entities,
        });
        start = end;
    }
    parts
}

/// The last place at or before `end`, and after `start`, where a part may
/// end without cutting a character apart: not before a combining mark or a
/// spacing vowel sign, not inside an emoji joined with zero-width joiners or
/// a flag's pair of regional indicators, not inside a Hangul syllable (the
/// extended grapheme cluster rules of Unicode's UAX #29, without the Indic
/// conjunct rule). A part that began with such a fragment is drawn as a
/// dotted circle or half a flag, and read aloud as a symbol of its own.
///
/// When no such place exists — one character longer than the whole part —
/// `end` is kept, so the text is still sent.
fn character_boundary_at_or_before(units: &[u16], start: usize, end: usize) -> usize {
    let mut cut = end;
    while cut > start {
        if is_character_boundary(units, cut) {
            return cut;
        }
        // Back over one code point.
        cut -= 1;
        if cut > start && is_low_surrogate(units[cut]) && is_high_surrogate(units[cut - 1]) {
            cut -= 1;
        }
    }
    end
}

fn is_high_surrogate(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

fn is_low_surrogate(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

/// The code point starting at `at`.
fn code_point_at(units: &[u16], at: usize) -> char {
    char::decode_utf16(units[at..].iter().copied().take(2))
        .next()
        .and_then(Result::ok)
        .unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The start of the code point that ends just before `at`.
fn previous_code_point_start(units: &[u16], at: usize) -> usize {
    if at >= 2 && is_low_surrogate(units[at - 1]) && is_high_surrogate(units[at - 2]) {
        at - 2
    } else {
        at - 1
    }
}

/// Whether a part may end at `at` (strictly inside `units`).
fn is_character_boundary(units: &[u16], at: usize) -> bool {
    use icu_properties::props::{ExtendedPictographic, GraphemeClusterBreak as Gcb};
    use icu_properties::{CodePointMapData, CodePointSetData};

    if at == 0 || at >= units.len() {
        return true;
    }
    // Never between the two halves of a surrogate pair.
    if is_low_surrogate(units[at]) && is_high_surrogate(units[at - 1]) {
        return false;
    }
    let breaks = CodePointMapData::<Gcb>::new();
    let before_at = previous_code_point_start(units, at);
    let before = breaks.get(code_point_at(units, before_at));
    let after = breaks.get(code_point_at(units, at));
    match (before, after) {
        (Gcb::CR, Gcb::LF) => false,
        (Gcb::Control | Gcb::CR | Gcb::LF, _) | (_, Gcb::Control | Gcb::CR | Gcb::LF) => true,
        (Gcb::L, Gcb::L | Gcb::V | Gcb::LV | Gcb::LVT)
        | (Gcb::LV | Gcb::V, Gcb::V | Gcb::T)
        | (Gcb::LVT | Gcb::T, Gcb::T) => false,
        (_, Gcb::Extend | Gcb::ZWJ | Gcb::SpacingMark) | (Gcb::Prepend, _) => false,
        // An emoji joined to the one before it by a zero-width joiner.
        (Gcb::ZWJ, _) => {
            !CodePointSetData::new::<ExtendedPictographic>().contains(code_point_at(units, at))
        }
        // Regional indicators pair up from the start of their run.
        (Gcb::RegionalIndicator, Gcb::RegionalIndicator) => {
            let mut run = 0usize;
            let mut cursor = at;
            while cursor > 0 {
                let previous = previous_code_point_start(units, cursor);
                if breaks.get(code_point_at(units, previous)) != Gcb::RegionalIndicator {
                    break;
                }
                run += 1;
                cursor = previous;
            }
            run.is_multiple_of(2)
        }
        _ => true,
    }
}

/// `text` from UTF-16 offset `start` to its end, entities clipped and moved
/// with it: what is left of a message once its first `start` units are sent.
pub fn formatted_text_from(text: &FormattedText, start: usize) -> FormattedText {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    let start = start.min(units.len());
    FormattedText {
        text: String::from_utf16_lossy(&units[start..]),
        entities: clip_entities(&text.entities, start as i64, units.len() as i64),
    }
}

fn clip_entities(entities: &serde_json::Value, start: i64, end: i64) -> serde_json::Value {
    let Some(list) = entities.as_array() else {
        return serde_json::Value::Array(vec![]);
    };
    let clipped: Vec<serde_json::Value> = list
        .iter()
        .filter_map(|e| {
            let offset = e["offset"].as_i64()?;
            let length = e["length"].as_i64()?;
            // Malformed spans are dropped rather than overflowed or clipped
            // into something that was never there.
            if offset < 0 || length <= 0 {
                return None;
            }
            let (s, t) = (offset.max(start), offset.checked_add(length)?.min(end));
            if s >= t {
                return None;
            }
            let mut out = e.clone();
            out["offset"] = serde_json::Value::from(s - start);
            out["length"] = serde_json::Value::from(t - s);
            Some(out)
        })
        .collect();
    serde_json::Value::Array(clipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{markdown_text, parse_markdown};
    use serde_json::{json, Value};

    /// An edit of a plain message with no formatting to keep.
    fn edit_of(text: &str) -> EditText {
        let text = FormattedText::plain(text);
        EditText::new(&text, &text, |t| t.clone())
    }

    /// What the edit path builds, with TDLib's own Markdown both ways.
    fn tdlib_edit(original: &FormattedText) -> EditText {
        EditText::new(original, &markdown_text(original), parse_markdown)
    }

    fn entity(offset: usize, length: usize, kind: &str) -> Value {
        json!({"@type": "textEntity", "offset": offset, "length": length,
               "type": {"@type": kind}})
    }

    fn mention(offset: usize, length: usize, user_id: i64) -> Value {
        json!({"@type": "textEntity", "offset": offset, "length": length,
               "type": {"@type": "textEntityTypeMentionName", "user_id": user_id}})
    }

    use crate::links::formatted;

    /// A custom emoji on the two UTF-16 units at `offset`.
    fn custom_emoji(offset: usize) -> Value {
        json!({"@type": "textEntity", "offset": offset, "length": 2,
               "type": {"@type": "textEntityTypeCustomEmoji",
                        "custom_emoji_id": "5368324170671202286"}})
    }

    /// `**bold**` and nothing else: enough Markdown to tell what an edit
    /// reads as Markdown from what it leaves alone. Spans already there move
    /// with the text, as TDLib's do.
    fn bold_only(text: &FormattedText) -> FormattedText {
        let units: Vec<u16> = text.text.encode_utf16().collect();
        let star = u16::from(b'*');
        let mut markers = Vec::new();
        let mut i = 0;
        while i + 1 < units.len() {
            if units[i] == star && units[i + 1] == star {
                markers.push(i);
                i += 2;
            } else {
                i += 1;
            }
        }
        markers.truncate(markers.len() / 2 * 2);
        let removed_before =
            |position: usize| 2 * markers.iter().filter(|&&m| m < position).count();
        let kept: Vec<u16> = units
            .iter()
            .enumerate()
            .filter(|(index, _)| !markers.iter().any(|&m| *index == m || *index == m + 1))
            .map(|(_, unit)| *unit)
            .collect();
        let mut entities: Vec<Value> = entity_list(&text.entities)
            .filter_map(|e| {
                let (s, end) = entity_span(e)?;
                Some(with_span(
                    e,
                    s - removed_before(s),
                    end - removed_before(end),
                ))
            })
            .collect();
        for pair in markers.chunks(2) {
            let (open, close) = (pair[0], pair[1]);
            let start = open - removed_before(open);
            let end = close - removed_before(close);
            if end > start {
                entities.push(entity(start, end - start, "textEntityTypeBold"));
            }
        }
        FormattedText {
            text: String::from_utf16_lossy(&kept),
            entities: Value::Array(entities),
        }
    }

    /// Bold "hello", underlined "world": the box cannot hold an underline,
    /// so it holds the text as it reads.
    fn underlined() -> FormattedText {
        formatted(
            "hello world",
            vec![
                entity(0, 5, "textEntityTypeBold"),
                entity(6, 5, "textEntityTypeUnderline"),
            ],
        )
    }

    fn plain_edit(original: &FormattedText) -> EditText {
        let edit = EditText::new(original, original, bold_only);
        assert!(!edit.is_markdown(), "{edit:?}");
        edit
    }

    /// The hard requirement of an edit: one that changes nothing reads back
    /// as exactly the message — sent or not — whether the box held Markdown
    /// or the text as it reads, and literal marker characters stay literal.
    #[test]
    fn an_unchanged_edit_reads_back_as_exactly_the_message() {
        let messages = [
            formatted("plain words", vec![]),
            formatted(
                "Hello world and code",
                vec![
                    entity(6, 5, "textEntityTypeBold"),
                    entity(16, 4, "textEntityTypeCode"),
                ],
            ),
            formatted(
                "italic gone hidden link",
                vec![
                    entity(0, 6, "textEntityTypeItalic"),
                    entity(7, 4, "textEntityTypeStrikethrough"),
                    entity(12, 6, "textEntityTypeSpoiler"),
                    json!({"@type": "textEntity", "offset": 19, "length": 4,
                           "type": {"@type": "textEntityTypeTextUrl",
                                    "url": "https://example.com/"}}),
                ],
            ),
            formatted("Alice, **look**", vec![mention(0, 5, 42)]),
            formatted("def __init__(self): ** ~~ || `x`", vec![]),
            formatted(
                "Note: call __init__",
                vec![entity(0, 4, "textEntityTypeBold")],
            ),
            formatted(
                "in a **code** span",
                vec![entity(5, 8, "textEntityTypeCode")],
            ),
            underlined(),
            formatted("😀 between 😀", vec![entity(3, 7, "textEntityTypeItalic")]),
            formatted(
                "see https://example.com now",
                vec![entity(4, 19, "textEntityTypeUrl")],
            ),
        ];
        for message in messages {
            let edit = tdlib_edit(&message);
            let sent = FormattedText {
                text: message.text.clone(),
                entities: Value::Array(
                    entity_list(&message.entities)
                        .filter(|e| entity_type(e) != "textEntityTypeUrl")
                        .cloned()
                        .collect(),
                ),
            };
            let in_box = edit.in_box().clone();
            assert_eq!(edit.edited(&in_box, parse_markdown), None, "{message:?}");
            // And were it sent, it would say exactly what the message says.
            let resent = if edit.is_markdown() {
                parse_markdown(&in_box)
            } else {
                splice_edit(&sent, &in_box, parse_markdown)
            };
            assert!(
                same_formatted_text(&resent, &sent),
                "{message:?} came back as {resent:?} from {edit:?}"
            );
        }
    }

    /// The box holds Markdown where the message's formatting reads back
    /// from it, and the text as it reads where it does not.
    #[test]
    fn the_box_holds_markdown_only_when_it_reads_back() {
        let bold = tdlib_edit(&formatted(
            "Hello world",
            vec![entity(6, 5, "textEntityTypeBold")],
        ));
        assert!(bold.is_markdown());
        assert_eq!(bold.in_box().text, "Hello **world**");

        let mentioned = tdlib_edit(&formatted("Alice, hi", vec![mention(0, 5, 42)]));
        assert!(mentioned.is_markdown());
        assert_eq!(mentioned.in_box().entities, json!([mention(0, 5, 42)]));

        for literal in [
            formatted("def __init__(self)", vec![]),
            formatted(
                "Note: call __init__",
                vec![entity(0, 4, "textEntityTypeBold")],
            ),
            underlined(),
        ] {
            let edit = tdlib_edit(&literal);
            assert!(!edit.is_markdown(), "{literal:?}");
            assert_eq!(edit.in_box().text, literal.text);
        }

        // A link TDLib found by itself is not formatting to keep.
        let link = tdlib_edit(&formatted(
            "see https://example.com",
            vec![entity(4, 19, "textEntityTypeUrl")],
        ));
        assert!(link.is_markdown());
        assert_eq!(link.in_box().text, "see https://example.com");
    }

    /// The reported loss: one word changed in a formatted message dropped
    /// its formatting, and literal markers in it became formatting.
    #[test]
    fn changing_one_word_keeps_the_rest_of_the_message() {
        let message = formatted(
            "Hello world and code",
            vec![
                entity(6, 5, "textEntityTypeBold"),
                entity(16, 4, "textEntityTypeCode"),
            ],
        );
        let edit = tdlib_edit(&message);
        let typed = FormattedText::plain(edit.in_box().text.replacen("Hello", "Hi", 1));
        let sent = edit.edited(&typed, parse_markdown).expect("changed");
        assert!(same_formatted_text(
            &sent,
            &formatted(
                "Hi world and code",
                vec![
                    entity(3, 5, "textEntityTypeBold"),
                    entity(13, 4, "textEntityTypeCode"),
                ],
            )
        ));

        let literal = formatted(
            "Note: call __init__",
            vec![entity(0, 4, "textEntityTypeBold")],
        );
        let edit = tdlib_edit(&literal);
        let typed = FormattedText::plain("Note: invoke __init__");
        let sent = edit.edited(&typed, parse_markdown).expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Note: invoke __init__",
                    vec![entity(0, 4, "textEntityTypeBold")]
                )
            ),
            "{sent:?}"
        );

        // Markdown typed into the change still formats.
        let typed = FormattedText::plain("Note: call __init__ **now**");
        let sent = edit.edited(&typed, parse_markdown).expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Note: call __init__ now",
                    vec![
                        entity(0, 4, "textEntityTypeBold"),
                        entity(20, 3, "textEntityTypeBold"),
                    ],
                )
            ),
            "{sent:?}"
        );
    }

    /// Formatting around the change stretches over it, formatting beside it
    /// moves with its text, and what was wholly replaced goes.
    #[test]
    fn formatting_follows_the_text_it_was_on() {
        let edit = plain_edit(&underlined());
        let cases = [
            // Typing inside the bold word.
            (
                "hel-lo world",
                vec![
                    entity(0, 6, "textEntityTypeBold"),
                    entity(7, 5, "textEntityTypeUnderline"),
                ],
            ),
            // Replacing the underlined word keeps it underlined.
            (
                "hello earth",
                vec![
                    entity(0, 5, "textEntityTypeBold"),
                    entity(6, 5, "textEntityTypeUnderline"),
                ],
            ),
            // Typing between the two: neither grows.
            (
                "hello, world",
                vec![
                    entity(0, 5, "textEntityTypeBold"),
                    entity(7, 5, "textEntityTypeUnderline"),
                ],
            ),
            // Deleting the underlined word deletes its underline.
            ("hello ", vec![entity(0, 5, "textEntityTypeBold")]),
            // Replacing across both keeps only what is untouched.
            (
                "help orld",
                vec![
                    entity(0, 3, "textEntityTypeBold"),
                    entity(5, 4, "textEntityTypeUnderline"),
                ],
            ),
            // Markdown typed into the change formats what it marks.
            (
                "hello **big** world",
                vec![
                    entity(0, 5, "textEntityTypeBold"),
                    entity(6, 3, "textEntityTypeBold"),
                    entity(10, 5, "textEntityTypeUnderline"),
                ],
            ),
        ];
        for (typed, entities) in cases {
            let sent = edit
                .edited(&FormattedText::plain(typed), bold_only)
                .expect("changed");
            let text = bold_only(&FormattedText::plain(typed)).text;
            assert!(
                same_formatted_text(&sent, &formatted(&text, entities)),
                "{typed}: {sent:?}"
            );
        }
    }

    /// In code, marker characters are text: typed into a code span of a
    /// message the box holds as it reads, they are not parsed.
    #[test]
    fn markers_typed_inside_code_stay_text() {
        let message = formatted(
            "run xz then __init__",
            vec![entity(4, 2, "textEntityTypeCode")],
        );
        // `bold_only` cannot see underscores, so mark this one plain by hand.
        let edit = EditText::new(&message, &message, |_| FormattedText::plain(""));
        assert!(!edit.is_markdown());
        let sent = edit
            .edited(
                &FormattedText::plain("run x**y**z then __init__"),
                bold_only,
            )
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "run x**y**z then __init__",
                    vec![entity(4, 7, "textEntityTypeCode")],
                )
            ),
            "{sent:?}"
        );
        // Beside the code span, typed text formats as anywhere else.
        let sent = edit
            .edited(
                &FormattedText::plain("run xz **now** then __init__"),
                bold_only,
            )
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "run xz now then __init__",
                    vec![
                        entity(4, 2, "textEntityTypeCode"),
                        entity(7, 3, "textEntityTypeBold"),
                    ],
                )
            ),
            "{sent:?}"
        );
        // Markers typed around a word left as it was are two changes, each
        // read alone: the word is not made bold (the price of never reading
        // unchanged text as Markdown in this mode).
        let sent = edit
            .edited(&FormattedText::plain("run xz **then** __init__"), bold_only)
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "run xz **then** __init__",
                    vec![entity(4, 2, "textEntityTypeCode")],
                )
            ),
            "{sent:?}"
        );
    }

    /// Two changes apart are two changes: the text between them is never
    /// read as Markdown, so marker characters there stay text.
    #[test]
    fn literal_markers_between_two_changes_stay_text() {
        let message = formatted("Call __init__ first, then run.", vec![]);
        let edit = tdlib_edit(&message);
        assert!(!edit.is_markdown());
        let sent = edit
            .edited(
                &FormattedText::plain("Invoke __init__ first, then execute."),
                parse_markdown,
            )
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted("Invoke __init__ first, then execute.", vec![])
            ),
            "{sent:?}"
        );
    }

    /// Capitalising the first word and adding a full stop are two changes;
    /// every span between them is untouched and stays.
    #[test]
    fn formatting_between_two_changes_stays() {
        let emoji = custom_emoji(6);
        let message = formatted(
            "hello 😀 world",
            vec![
                entity(0, 14, "textEntityTypeBlockQuote"),
                emoji.clone(),
                entity(9, 5, "textEntityTypeUnderline"),
            ],
        );
        let edit = tdlib_edit(&message);
        assert!(!edit.is_markdown());
        assert_eq!(edit.in_box().text, "hello 😀 world");
        let sent = edit
            .edited(&FormattedText::plain("Hello 😀 world."), parse_markdown)
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Hello 😀 world.",
                    vec![
                        // The full stop typed after the quote is outside it.
                        entity(0, 14, "textEntityTypeBlockQuote"),
                        emoji,
                        entity(9, 5, "textEntityTypeUnderline"),
                    ],
                )
            ),
            "{sent:?}"
        );
    }

    /// A span left alone between two changes moves with its text; a word
    /// replaced inside a span keeps it.
    #[test]
    fn an_unchanged_span_between_two_changes_survives() {
        let message = formatted(
            "one two three",
            vec![
                entity(4, 3, "textEntityTypeBold"),
                entity(8, 5, "textEntityTypeUnderline"),
            ],
        );
        let edit = plain_edit(&message);
        let sent = edit
            .edited(&FormattedText::plain("1 two 3"), bold_only)
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "1 two 3",
                    vec![
                        entity(2, 3, "textEntityTypeBold"),
                        entity(6, 1, "textEntityTypeUnderline"),
                    ],
                )
            ),
            "{sent:?}"
        );
    }

    /// Changes next to an emoji never cut its surrogate pair, and the emoji's
    /// own span moves whole with it.
    #[test]
    fn a_surrogate_pair_beside_a_change_stays_whole() {
        let emoji = custom_emoji;
        let message = formatted("a😀b", vec![emoji(1)]);
        let edit = plain_edit(&message);
        for (typed, at) in [
            ("x😀y", 1),
            ("ab😀b", 2),
            ("a😀", 1),
            ("😀b", 0),
            ("a😀😀b", 1),
        ] {
            let sent = edit
                .edited(&FormattedText::plain(typed), bold_only)
                .expect("changed");
            assert_eq!(sent.text, typed);
            assert!(
                same_formatted_text(&sent, &formatted(typed, vec![emoji(at)])),
                "{typed}: {sent:?}"
            );
        }
    }

    /// Whitespace typed into a message the box holds as it reads is kept
    /// exactly: TDLib's parser empties a text of only spaces and newlines,
    /// and a newline put for a space used to send "helloworld".
    #[test]
    fn whitespace_typed_into_a_change_is_kept() {
        let message = formatted("hello world", vec![entity(6, 5, "textEntityTypeUnderline")]);
        let edit = tdlib_edit(&message);
        assert!(!edit.is_markdown());
        // Why: TDLib's parser gives nothing back for these.
        for blank in ["\n", " ", "\n\n"] {
            assert_eq!(parse_markdown(&FormattedText::plain(blank)).text, "");
        }
        let cases = [
            // A newline for the space.
            (
                "hello\nworld",
                vec![entity(6, 5, "textEntityTypeUnderline")],
            ),
            // A second space.
            (
                "hello  world",
                vec![entity(7, 5, "textEntityTypeUnderline")],
            ),
            // A paragraph break before the space.
            (
                "hello\n\n world",
                vec![entity(8, 5, "textEntityTypeUnderline")],
            ),
            // A paragraph after the text: the break and the words both stay.
            (
                "hello world\n\nagain",
                vec![entity(6, 5, "textEntityTypeUnderline")],
            ),
        ];
        for (typed, entities) in cases {
            let sent = edit
                .edited(&FormattedText::plain(typed), parse_markdown)
                .expect("changed");
            assert!(
                same_formatted_text(&sent, &formatted(typed, entities)),
                "{typed:?}: {sent:?}"
            );
        }
    }

    /// Spaces around Markdown typed in a change stay as typed, and the
    /// markup in between still formats.
    #[test]
    fn spaces_around_typed_markdown_are_kept() {
        let message = formatted("hello world", vec![entity(6, 5, "textEntityTypeUnderline")]);
        let edit = tdlib_edit(&message);
        let sent = edit
            .edited(
                &FormattedText::plain("hello  **big**  world"),
                parse_markdown,
            )
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "hello  big  world",
                    vec![
                        entity(7, 3, "textEntityTypeBold"),
                        entity(12, 5, "textEntityTypeUnderline"),
                    ],
                )
            ),
            "{sent:?}"
        );
        // Text TDLib would change other than by taking markup out (it turns
        // a tab into a space) is kept as typed, markers and all.
        let sent = edit
            .edited(
                &FormattedText::plain("hello a\tb **c** world"),
                parse_markdown,
            )
            .expect("changed");
        assert_eq!(sent.text, "hello a\tb **c** world");
    }

    /// Only markup may go: marker characters, a link's `[`, `](` and
    /// address, a code span's fences and opening line — read off what TDLib
    /// made of them, so letters they share with the text around them cannot
    /// mislead the check.
    #[test]
    fn only_markup_may_be_removed_by_the_parser() {
        let markup_only =
            |typed: &str| only_markup_removed(typed, &parse_markdown(&FormattedText::plain(typed)));
        for typed in [
            "**big**",
            "plain",
            "[site](https://example.com)",
            "[**a**](https://e.com)",
            // An address sharing letters with the text after the link.
            "[a](https://a.com)a",
            "```rust\nfn x```",
            // The language shares letters with the code.
            "```python\nprint(1)\n```",
            "```print\nprint(1)```",
            // No language: the newline after the fence goes, or there is none.
            "```\nx = 1\n```",
            "```\n\nx```",
            "```code```",
            "`code` and __it__",
            // Not markup to TDLib at all: kept as it is.
            "[a](b)b",
            "**`x`**",
        ] {
            assert!(markup_only(typed), "{typed:?}");
        }
        // TDLib empties text of only spaces and newlines, turns a tab into a
        // space and drops a carriage return, inside code as well.
        for typed in ["\n", "a\tb", "a\rb", "```\na\tb```", "`a\tb`"] {
            assert!(!markup_only(typed), "{typed:?}");
        }
    }

    /// Code blocks and links typed into a message the box holds as it reads
    /// format as they would in a new message, whatever letters their
    /// language or address share with the text.
    #[test]
    fn code_blocks_and_links_typed_into_a_change_format() {
        let message = formatted("hello world", vec![entity(6, 5, "textEntityTypeUnderline")]);
        let edit = tdlib_edit(&message);
        assert!(!edit.is_markdown());
        let underline = entity(6, 5, "textEntityTypeUnderline");
        let pre_code = |offset: usize, length: usize, language: &str| {
            json!({"@type": "textEntity", "offset": offset, "length": length,
                   "type": {"@type": "textEntityTypePreCode", "language": language}})
        };
        let cases = [
            (
                "hello world\n```python\nprint(1)\n```",
                "hello world\nprint(1)\n",
                vec![underline.clone(), pre_code(12, 9, "python")],
            ),
            (
                "hello world\n```print\nprint(1)```",
                "hello world\nprint(1)",
                vec![underline.clone(), pre_code(12, 8, "print")],
            ),
            (
                "hello world\n```\nx = 1\n```",
                "hello world\nx = 1\n",
                vec![underline.clone(), entity(12, 6, "textEntityTypePre")],
            ),
            (
                "hello world [a](https://a.com)a",
                "hello world aa",
                vec![
                    underline.clone(),
                    json!({"@type": "textEntity", "offset": 12, "length": 1,
                           "type": {"@type": "textEntityTypeTextUrl",
                                    "url": "https://a.com/"}}),
                ],
            ),
        ];
        for (typed, text, entities) in cases {
            let sent = edit
                .edited(&FormattedText::plain(typed), parse_markdown)
                .expect("changed");
            assert!(
                same_formatted_text(&sent, &formatted(text, entities)),
                "{typed:?}: {sent:?}"
            );
        }
        // A tab TDLib would turn into a space keeps the block as typed.
        let typed = "hello world\n```\na\tb```";
        let sent = edit
            .edited(&FormattedText::plain(typed), parse_markdown)
            .expect("changed");
        assert!(
            same_formatted_text(&sent, &formatted(typed, vec![underline])),
            "{sent:?}"
        );
    }

    /// Markdown typed over a word reads as one change even when Myers keeps
    /// a letter of the old word equal ("u" of "run" in "**use**").
    #[test]
    fn markdown_typed_over_a_word_is_one_change() {
        let message = formatted("then run.", vec![entity(0, 4, "textEntityTypeUnderline")]);
        let edit = tdlib_edit(&message);
        assert!(!edit.is_markdown());
        let sent = edit
            .edited(&FormattedText::plain("then **use**."), parse_markdown)
            .expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "then use.",
                    vec![
                        entity(0, 4, "textEntityTypeUnderline"),
                        entity(5, 3, "textEntityTypeBold"),
                    ],
                )
            ),
            "{sent:?}"
        );
    }

    /// Named mentions are the box's own: kept where the box kept them, moved
    /// with their text, and a change that cuts one takes it whole.
    #[test]
    fn named_mentions_come_from_the_box() {
        let message = formatted(
            "Alice and Bob met",
            vec![
                mention(0, 5, 1),
                mention(10, 3, 2),
                entity(14, 3, "textEntityTypeUnderline"),
            ],
        );
        let edit = plain_edit(&message);
        assert_eq!(
            edit.in_box().entities,
            json!([mention(0, 5, 1), mention(10, 3, 2)])
        );
        // "and" → "or": both mentions stay, the later one moves.
        let typed = formatted("Alice or Bob met", vec![mention(0, 5, 1), mention(9, 3, 2)]);
        let sent = edit.edited(&typed, bold_only).expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Alice or Bob met",
                    vec![
                        mention(0, 5, 1),
                        mention(9, 3, 2),
                        entity(13, 3, "textEntityTypeUnderline"),
                    ],
                )
            ),
            "{sent:?}"
        );
        // Deleting "Bob" took his mention with it in the box.
        let typed = formatted("Alice and  met", vec![mention(0, 5, 1)]);
        let sent = edit.edited(&typed, bold_only).expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Alice and  met",
                    vec![mention(0, 5, 1), entity(11, 3, "textEntityTypeUnderline")],
                )
            ),
            "{sent:?}"
        );
        // A change inside "Alice" (the box kept the tag on "Alyce").
        let typed = formatted(
            "Alyce and Bob met",
            vec![mention(0, 5, 1), mention(10, 3, 2)],
        );
        let sent = edit.edited(&typed, bold_only).expect("changed");
        assert!(
            same_formatted_text(
                &sent,
                &formatted(
                    "Alyce and Bob met",
                    vec![
                        mention(0, 5, 1),
                        mention(10, 3, 2),
                        entity(14, 3, "textEntityTypeUnderline"),
                    ],
                )
            ),
            "{sent:?}"
        );
    }

    /// A custom emoji names the character it is on; once that character is
    /// changed it is dropped, and surrogate pairs are never split.
    #[test]
    fn a_changed_custom_emoji_is_dropped_and_pairs_stay_whole() {
        let emoji = custom_emoji;
        let message = formatted("😀 hi 😀", vec![emoji(0), emoji(6)]);
        let edit = plain_edit(&message);
        // The second emoji replaced by another sharing its high surrogate.
        let sent = edit
            .edited(&FormattedText::plain("😀 hi 😁"), bold_only)
            .expect("changed");
        assert!(
            same_formatted_text(&sent, &formatted("😀 hi 😁", vec![emoji(0)])),
            "{sent:?}"
        );
        // A word changed beside them keeps both.
        let sent = edit
            .edited(&FormattedText::plain("😀 hey 😀"), bold_only)
            .expect("changed");
        assert!(
            same_formatted_text(&sent, &formatted("😀 hey 😀", vec![emoji(0), emoji(7)])),
            "{sent:?}"
        );
    }

    /// The draft set aside for an edit comes back when it ends; a newer one
    /// another device saved meanwhile replaces it then if it was saved
    /// (O190), and the caller fills in a new reply target's header.
    #[test]
    fn a_newer_server_draft_replaces_a_saved_draft_when_an_edit_ends() {
        let newer = Draft {
            reply_to_message_id: Some(78),
            text: FormattedText::plain("from the phone"),
        };
        for submitted in [false, true] {
            let mut c = Composer::new();
            c.begin_reply(77, "Alice".into(), "hi".into());
            c.set_text_from_user("half a thought".into());
            assert!(c.draft_to_flush().is_some());

            c.begin_edit(9, edit_of("original"));
            assert!(!c.apply_draft(Some(&newer), true), "the edit holds the box");
            if submitted {
                c.clear_after_send();
            } else {
                assert!(c.cancel_header());
            }
            assert_eq!(c.text, "half a thought");

            assert!(c.apply_draft(Some(&newer), true));
            assert_eq!(c.text, "from the phone");
            assert!(matches!(
                &c.header,
                ComposerHeader::Reply { message_id: 78, sender, .. } if sender.is_empty()
            ));
            assert_eq!(c.draft_to_flush(), None, "the server already has it");
        }
    }

    /// A draft typed but not yet saved when the edit began is the user's
    /// latest word: it stays, and the next flush sends it.
    #[test]
    fn an_unsaved_draft_outranks_the_server_draft_when_an_edit_ends() {
        let newer = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("from the phone"),
        };
        let mut c = Composer::new();
        c.set_text_from_user("not yet saved".into());
        c.begin_edit(9, edit_of("original"));
        assert!(c.cancel_header());
        assert!(!c.apply_draft(Some(&newer), true));
        assert_eq!(c.text, "not yet saved");
        let flushed = c.draft_to_flush().expect("still owed to the server");
        assert_eq!(flushed.unwrap().text.text, "not yet saved");

        // The server holding the same draft again changes nothing.
        let mut c = Composer::new();
        c.set_text_from_user("same".into());
        c.draft_to_flush();
        c.begin_edit(9, edit_of("original"));
        c.clear_after_send();
        assert!(!c.apply_draft(
            Some(&Draft {
                reply_to_message_id: None,
                text: FormattedText::plain("same"),
            }),
            true
        ));
        assert_eq!(c.text, "same");
    }

    /// An edit's answer arriving after the user cancelled it used to clear
    /// the draft that came back, as if a message had been sent, and the next
    /// flush deleted it on the server. It now ends its own edit or nothing.
    #[test]
    fn an_edit_answer_ends_only_the_edit_it_was_sent_from() {
        let mut c = Composer::new();
        c.set_text_from_user("saved draft".into());
        c.draft_to_flush();

        c.begin_edit(9, edit_of("original"));
        let sent = c.edit_ticket().expect("editing");
        assert!(c.cancel_header());
        assert!(!c.finish_edit(sent), "cancelled meanwhile");
        assert_eq!(c.text, "saved draft");
        assert_eq!(c.draft_to_flush(), None, "nothing to delete or save");

        // The same message edited again is another edit.
        c.begin_edit(9, edit_of("original"));
        c.set_text_from_user("second try".into());
        assert!(!c.finish_edit(sent));
        assert!(c.is_editing());
        assert_eq!(c.text, "second try");
        let second = c.edit_ticket().unwrap();
        assert_ne!(second, sent);

        // So is moving straight on to another message.
        c.begin_edit(10, edit_of("other"));
        assert!(!c.finish_edit(second));
        let third = c.edit_ticket().unwrap();
        assert!(c.finish_edit(third));
        assert!(!c.is_editing());
        assert_eq!(c.text, "saved draft");
        // A second answer for the same edit (Enter pressed twice) is stale.
        assert!(!c.finish_edit(third));
        assert_eq!(c.text, "saved draft");
        assert_eq!(c.edit_ticket(), None);
    }

    /// Deleting the message being edited ends the edit as a cancel does:
    /// the draft is back, still saved, so a newer server draft applies; a
    /// deleted reply target only takes the header.
    #[test]
    fn a_deleted_target_takes_its_header() {
        let mut c = Composer::new();
        c.set_text_from_user("saved draft".into());
        c.draft_to_flush();
        c.begin_edit(9, edit_of("original"));
        c.set_text_from_user("original, half edited".into());

        assert_eq!(c.drop_deleted_target(&[3, 4]), None);
        assert!(c.is_editing());
        assert_eq!(c.drop_deleted_target(&[4, 9]), Some(DroppedHeader::Edit));
        assert!(!c.is_editing());
        assert_eq!(c.text, "saved draft");
        assert_eq!(c.draft().map(|d| d.text.text), Some("saved draft".into()));
        assert_eq!(c.draft_to_flush(), None, "the server already has it");
        let newer = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("from the phone"),
        };
        assert!(c.apply_draft(Some(&newer), true));

        let mut c = Composer::new();
        c.begin_reply(77, "Alice".into(), "hi".into());
        c.set_text_from_user("answer".into());
        assert_eq!(c.drop_deleted_target(&[77]), Some(DroppedHeader::Reply));
        assert_eq!(c.header, ComposerHeader::None);
        assert_eq!(c.text, "answer");
        assert_eq!(c.drop_deleted_target(&[77]), None);
    }

    /// A draft replying to X, an edit of another message, X deleted: when
    /// the edit ends the draft comes back without "Replying to" a message
    /// that is gone, and the next flush tells the server so.
    #[test]
    fn a_set_aside_reply_loses_a_deleted_target() {
        let mut c = Composer::new();
        c.begin_reply(77, "Alice".into(), "hi".into());
        c.set_text_from_user("answer".into());
        c.draft_to_flush();
        c.begin_edit(9, edit_of("original"));

        assert_eq!(c.drop_deleted_target(&[77]), None, "the edit stays");
        assert!(c.is_editing());
        assert!(c.cancel_header());
        assert_eq!(c.header, ComposerHeader::None);
        assert_eq!(c.text, "answer");
        let flushed = c.draft_to_flush().expect("the reply went");
        assert_eq!(flushed.unwrap().reply_to_message_id, None);

        // Both at once: the edit ends and its draft has no reply either.
        let mut c = Composer::new();
        c.begin_reply(77, "Alice".into(), "hi".into());
        c.set_text_from_user("answer".into());
        c.begin_edit(9, edit_of("original"));
        assert_eq!(c.drop_deleted_target(&[9, 77]), Some(DroppedHeader::Edit));
        assert_eq!(c.header, ComposerHeader::None);
        assert_eq!(c.text, "answer");
    }

    /// What is left after the parts that went is the rest of the text, the
    /// same split the sender made, entities moved with it.
    #[test]
    fn the_unsent_rest_continues_where_the_sent_parts_stop() {
        let text = formatted("aaaa bbbb cccc", vec![entity(10, 4, "textEntityTypeBold")]);
        let parts = split_formatted_text(&text, 5);
        let first: usize = parts[0].text.encode_utf16().count();
        let rest = formatted_text_from(&text, first);
        let joined: String = parts[1..].iter().map(|part| part.text.as_str()).collect();
        assert_eq!(rest.text, joined);
        assert_eq!(rest.entities[0]["offset"], 10 - first as i64);
        assert_eq!(rest.entities[0]["length"], 4);
        assert_eq!(
            formatted_text_from(&text, 0),
            FormattedText {
                text: text.text.clone(),
                entities: text.entities.clone(),
            }
        );
        assert!(formatted_text_from(&text, 99).text.is_empty());
    }

    #[test]
    fn draft_flush_skips_unchanged() {
        let mut c = Composer::new();
        c.set_text_from_user("hello".into());
        let first = c.draft_to_flush().expect("changed");
        assert_eq!(first.as_ref().unwrap().text.text, "hello");
        assert!(c.draft_to_flush().is_none());
        c.set_text_from_user("hello!".into());
        assert!(c.draft_to_flush().is_some());
    }

    #[test]
    fn empty_text_clears_draft() {
        let mut c = Composer::new();
        c.set_text_from_user("x".into());
        c.draft_to_flush();
        c.set_text_from_user(String::new());
        assert_eq!(c.draft_to_flush(), Some(None));
    }

    #[test]
    fn remote_draft_ignored_while_dirty() {
        let mut c = Composer::new();
        c.set_text_from_user("typing…".into());
        let remote = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("from other device"),
        };
        assert!(!c.apply_draft(Some(&remote), true));
        assert_eq!(c.text, "typing…");
        // On open (non-remote) the draft applies.
        let mut c2 = Composer::new();
        assert!(c2.apply_draft(Some(&remote), false));
        assert_eq!(c2.text, "from other device");
    }

    #[test]
    fn editing_suppresses_draft_save() {
        let mut c = Composer::new();
        c.begin_edit(9, edit_of("original"));
        c.set_text_from_user("edited".into());
        assert!(c.draft_to_flush().is_none());
        assert!(c.cancel_header());
        assert!(c.text.is_empty());
    }

    /// The reported loss: a draft saved to the server, an edit begun and
    /// cancelled, and the next flush deleting the draft because the composer
    /// had been emptied.
    #[test]
    fn cancelling_an_edit_puts_the_draft_back() {
        let mut c = Composer::new();
        c.begin_reply(77, "Alice".into(), "hi".into());
        c.set_text_from_user("half a thought".into());
        let saved = c.draft_to_flush().unwrap().unwrap();

        c.begin_edit(9, edit_of("original"));
        c.set_text_from_user("original, edited".into());
        // Straight on to editing another message keeps the same draft.
        c.begin_edit(10, edit_of("other"));
        assert!(c.cancel_header());

        assert_eq!(c.text, "half a thought");
        assert_eq!(c.reply_to(), Some(77));
        assert!(matches!(
            &c.header,
            ComposerHeader::Reply { sender, .. } if sender == "Alice"
        ));
        assert_eq!(c.draft_to_flush(), None, "the server already has it");
        assert_eq!(c.snapshot(), Some(saved));
    }

    /// A draft typed but not yet flushed when the edit began is still owed
    /// to the server once the edit has been sent.
    #[test]
    fn a_submitted_edit_puts_back_an_unflushed_draft() {
        let mut c = Composer::new();
        c.set_text_from_user("not yet saved".into());
        c.begin_edit(9, edit_of("original"));
        c.set_text_from_user("edited".into());
        c.clear_after_send();

        assert!(!c.is_editing());
        assert_eq!(c.text, "not yet saved");
        let flushed = c.draft_to_flush().expect("still unflushed");
        assert_eq!(flushed.unwrap().text.text, "not yet saved");

        // With no draft at all, the composer simply empties.
        let mut c = Composer::new();
        c.begin_edit(9, edit_of("original"));
        c.clear_after_send();
        assert!(c.text.is_empty());
        assert_eq!(c.draft_to_flush(), None);
    }

    /// The reply's sender and preview were resolved once; a draft update
    /// that changes only the text must not blank them.
    #[test]
    fn a_draft_with_the_same_reply_keeps_its_resolved_header() {
        let mut c = Composer::new();
        let first = Draft {
            reply_to_message_id: Some(77),
            text: FormattedText::plain("one"),
        };
        c.apply_draft(Some(&first), false);
        c.begin_reply(77, "Alice".into(), "hi".into());
        let second = Draft {
            reply_to_message_id: Some(77),
            text: FormattedText::plain("two"),
        };
        assert!(c.apply_draft(Some(&second), false));
        assert_eq!(
            c.header,
            ComposerHeader::Reply {
                message_id: 77,
                sender: "Alice".into(),
                preview: "hi".into(),
            }
        );
        let third = Draft {
            reply_to_message_id: Some(78),
            text: FormattedText::plain("two"),
        };
        assert!(c.apply_draft(Some(&third), false));
        assert!(matches!(
            &c.header,
            ComposerHeader::Reply { message_id: 78, sender, .. } if sender.is_empty()
        ));
    }

    /// A draft that matches what the composer already holds changes nothing
    /// on screen, but it does say the server has that text: the composer is
    /// clean again, so the next remote draft is not ignored, and the next
    /// flush has nothing to send.
    #[test]
    fn a_draft_equal_to_the_composer_leaves_it_in_sync() {
        let mut c = Composer::new();
        c.set_text_from_user("same".into());
        let same = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("same"),
        };
        assert!(!c.apply_draft(Some(&same), false));
        assert_eq!(c.draft_to_flush(), None, "the server already has it");

        let newer = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("from another device"),
        };
        assert!(c.apply_draft(Some(&newer), true));
        assert_eq!(c.text, "from another device");
    }

    /// Filling in the sender and preview of a restored draft's reply header
    /// is not an edit: the composer stays clean, so a newer draft from
    /// another device still applies. A different target is an edit.
    #[test]
    fn naming_the_same_reply_target_does_not_dirty_the_composer() {
        let mut c = Composer::new();
        let restored = Draft {
            reply_to_message_id: Some(77),
            text: FormattedText::plain("answer"),
        };
        assert!(c.apply_draft(Some(&restored), false));
        assert!(c.begin_reply(77, "Alice".into(), "hi".into()));
        assert_eq!(c.draft_to_flush(), None);
        let newer = Draft {
            reply_to_message_id: Some(77),
            text: FormattedText::plain("answer, revised"),
        };
        assert!(c.apply_draft(Some(&newer), true));
        assert_eq!(c.text, "answer, revised");

        assert!(c.begin_reply(78, "Bob".into(), String::new()));
        let flushed = c.draft_to_flush().expect("a new target is a change");
        assert_eq!(flushed.unwrap().reply_to_message_id, Some(78));
    }

    /// A blank draft is no draft: recorded as itself, the next flush would
    /// clear it on the server although nobody touched the composer.
    #[test]
    fn a_blank_draft_is_not_cleared_again_on_the_next_flush() {
        let mut c = Composer::new();
        let blank = Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("  "),
        };
        assert!(c.apply_draft(Some(&blank), false));
        assert_eq!(c.draft_to_flush(), None);
    }

    /// While an edit holds the composer a reply cannot start, and the caller
    /// is told so rather than left to announce one.
    #[test]
    fn a_reply_is_refused_while_editing() {
        let mut c = Composer::new();
        c.begin_edit(9, edit_of("original"));
        assert!(!c.begin_reply(77, "Alice".into(), "hi".into()));
        assert!(c.is_editing());
        assert_eq!(c.reply_to(), None);

        assert!(c.cancel_header());
        assert!(c.begin_reply(77, "Alice".into(), "hi".into()));
        assert_eq!(c.reply_to(), Some(77));
    }

    #[test]
    fn reply_kept_in_draft_round_trip() {
        let mut c = Composer::new();
        c.begin_reply(77, "Alice".into(), "hi".into());
        c.set_text_from_user("answer".into());
        let draft = c.draft_to_flush().unwrap().unwrap();
        assert_eq!(draft.reply_to_message_id, Some(77));
        let mut c2 = Composer::new();
        c2.apply_draft(Some(&draft), false);
        assert!(matches!(
            c2.header,
            ComposerHeader::Reply { message_id: 77, .. }
        ));
        assert_eq!(c2.text, "answer");
    }

    #[test]
    fn split_preserves_entities_with_utf16_offsets() {
        let text = formatted(
            "aaaa bbbb",
            vec![
                entity(0, 4, "textEntityTypeBold"),
                entity(5, 4, "textEntityTypeItalic"),
            ],
        );
        let parts = split_formatted_text(&text, 5);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].text, "aaaa ");
        assert_eq!(parts[1].text, "bbbb");
        assert_eq!(parts[0].entities[0]["length"], 4);
        assert_eq!(parts[1].entities[0]["offset"], 0);
    }

    #[test]
    fn split_never_breaks_surrogate_pairs() {
        // 😀 is one surrogate pair (2 UTF-16 units).
        let text = FormattedText::plain("😀😀😀");
        // Limit 3 fits one pair (2 units) but would cut the second in half —
        // the split must retreat to the pair boundary each time.
        let parts = split_formatted_text(&text, 3);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.text == "😀"));
        // Limit 4 fits exactly two pairs.
        let parts = split_formatted_text(&text, 4);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].text, "😀😀");
        assert_eq!(parts[1].text, "😀");
    }

    /// A part never starts with a mark, half a flag or the rest of an emoji
    /// sequence: the split moves back to where the character began.
    #[test]
    fn split_never_breaks_a_character_apart() {
        let accented = format!("{}e\u{301}{}", "a".repeat(4095), "b".repeat(10));
        let parts = split_formatted_text(&FormattedText::plain(accented), 4096);
        assert_eq!(parts[0].text, "a".repeat(4095));
        assert!(parts[1].text.starts_with("e\u{301}"));

        // Two flags, each two regional indicators of two units: a cut after
        // six units falls inside the second flag.
        let flags = "\u{1F1F9}\u{1F1F7}\u{1F1E9}\u{1F1EA}";
        let parts = split_formatted_text(&FormattedText::plain(flags), 6);
        let texts: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, vec!["\u{1F1F9}\u{1F1F7}", "\u{1F1E9}\u{1F1EA}"]);

        // A family emoji is one character of eight units, joined by
        // zero-width joiners.
        let family = "x\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let parts = split_formatted_text(&FormattedText::plain(family), 8);
        assert_eq!(parts[0].text, "x");
        assert_eq!(parts[1].text, &family[1..]);

        // Thai: a vowel sign is never left at the start of a part.
        let thai = "\u{0E01}\u{0E34}".repeat(3);
        let parts = split_formatted_text(&FormattedText::plain(thai.clone()), 3);
        assert!(parts.iter().all(|p| p.text.chars().count() % 2 == 0));
        let joined: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, thai);

        // One character longer than the limit is still split, as before,
        // rather than never sent.
        let stacked = format!("e{}", "\u{301}".repeat(9));
        let parts = split_formatted_text(&FormattedText::plain(stacked.clone()), 4);
        let joined: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, stacked);
        assert!(parts.iter().all(|p| p.text.encode_utf16().count() <= 4));
    }

    /// A long message breaks after the last space or newline in the second
    /// half of a part, never earlier, and a last part that fits is sent
    /// whole.
    #[test]
    fn a_long_message_breaks_at_a_space_or_newline_late_in_the_part() {
        let texts = |text: &str, limit: usize| -> Vec<String> {
            split_formatted_text(&FormattedText::plain(text), limit)
                .into_iter()
                .map(|part| part.text)
                .collect()
        };
        assert_eq!(texts("aaaa bbbb b", 6), ["aaaa ", "bbbb b"]);
        assert_eq!(texts("aaaa\nbbbb\nb", 6), ["aaaa\n", "bbbb\nb"]);
        // A space at exactly half the limit is too early to break at.
        assert_eq!(texts("aaa bbbbbb", 6), ["aaa bb", "bbbb"]);
    }

    /// The pieces of one character stay together however the limit falls:
    /// a carriage return and its line feed, a skin-toned emoji, a Hangul
    /// syllable written as its letters.
    #[test]
    fn a_split_keeps_a_line_break_an_emoji_and_a_syllable_whole() {
        let texts = |text: &str, limit: usize| -> Vec<String> {
            split_formatted_text(&FormattedText::plain(text), limit)
                .into_iter()
                .map(|part| part.text)
                .collect()
        };
        assert_eq!(texts("ab\r\ncd", 3), ["ab", "\r\nc", "d"]);
        assert_eq!(
            texts("ab\u{1F44D}\u{1F3FD}", 5),
            ["ab", "\u{1F44D}\u{1F3FD}"]
        );
        assert_eq!(
            texts("a\u{1100}\u{1161}\u{11A8}", 3),
            ["a", "\u{1100}\u{1161}\u{11A8}"]
        );
        // After a line break any character may start the next part, even a
        // combining mark.
        assert_eq!(texts("ab\n\u{301}cd", 3), ["ab\n", "\u{301}cd"]);
    }

    /// A limit too small for one pair used to retreat to where it started
    /// and spin there forever; so did a limit of zero.
    #[test]
    fn split_always_makes_progress() {
        let text = FormattedText::plain("😀a😀");
        let parts = split_formatted_text(&text, 1);
        let joined: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, vec!["😀", "a", "😀"]);
        let parts = split_formatted_text(&FormattedText::plain("ab"), 0);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn malformed_entity_spans_are_dropped_not_overflowed() {
        let entities = serde_json::json!([
            {"offset": i64::MAX, "length": i64::MAX, "type": {"@type": "textEntityTypeBold"}},
            {"offset": -3, "length": 5, "type": {"@type": "textEntityTypeBold"}},
            {"offset": 1, "length": -1, "type": {"@type": "textEntityTypeBold"}},
            {"offset": 1, "length": 2, "type": {"@type": "textEntityTypeItalic"}},
        ]);
        let clipped = clip_entities(&entities, 0, 10);
        let clipped = clipped.as_array().unwrap();
        assert_eq!(clipped.len(), 1);
        assert_eq!(clipped[0]["type"]["@type"], "textEntityTypeItalic");
    }
}
