//! Composer state per open chat: text, reply/edit header, draft snapshots
//! (`subsystem-drafts.md`, `subsystem-message-operations.md`). Pure state —
//! the GTK layer owns the actual text widget and mirrors it here on change;
//! debounce timing lives with the widget, snapshot/merge rules live here.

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
        original: FormattedText,
    },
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
    /// priority, Unigram's equality check).
    dirty: bool,
    /// Last draft state pushed to TDLib, to skip redundant round-trips
    /// (Unigram's `_draft` cache).
    last_saved: Option<Draft>,
    /// What the composer held when an edit began, put back when it ends.
    before_edit: Option<BeforeEdit>,
}

/// The draft an edit displaced. Unigram saves the draft before an edit and
/// shows it again afterwards (`EditMessage`'s `SaveDraft`, `ClearReply`'s
/// and the edit result's `ShowDraftMessage`); keeping it here does the same
/// without a round-trip, and keeps the edit's text out of it.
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

    /// Enters edit mode. The draft being written is set aside, not saved or
    /// lost: while editing, drafts are not saved (`SaveDraft` early-return),
    /// and the draft comes back when the edit ends either way. Moving from
    /// one edit straight to another keeps the draft from before the first.
    pub fn begin_edit(&mut self, message_id: MessageId, original: FormattedText) {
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
        self.header = ComposerHeader::Edit {
            message_id,
            original: original.clone(),
        };
        self.text = original.text;
        self.entities = original.entities;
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
    /// only when the composer is not dirty; equal content is a no-op.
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
/// TDLib entity offsets are UTF-16). Port of Unigram's entity-preserving
/// `FormattedText.Split`.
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

    /// What is left after the parts that went is the rest of the text, the
    /// same split the sender made, entities moved with it.
    #[test]
    fn the_unsent_rest_continues_where_the_sent_parts_stop() {
        let text = FormattedText {
            text: "aaaa bbbb cccc".to_owned(),
            entities: serde_json::json!([
                {"@type": "textEntity", "offset": 10, "length": 4,
                 "type": {"@type": "textEntityTypeBold"}}
            ]),
        };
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
        c.begin_edit(9, FormattedText::plain("original"));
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

        c.begin_edit(9, FormattedText::plain("original"));
        c.set_text_from_user("original, edited".into());
        // Straight on to editing another message keeps the same draft.
        c.begin_edit(10, FormattedText::plain("other"));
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
        c.begin_edit(9, FormattedText::plain("original"));
        c.set_text_from_user("edited".into());
        c.clear_after_send();

        assert!(!c.is_editing());
        assert_eq!(c.text, "not yet saved");
        let flushed = c.draft_to_flush().expect("still unflushed");
        assert_eq!(flushed.unwrap().text.text, "not yet saved");

        // With no draft at all, the composer simply empties.
        let mut c = Composer::new();
        c.begin_edit(9, FormattedText::plain("original"));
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
        c.begin_edit(9, FormattedText::plain("original"));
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
        let text = FormattedText {
            text: "aaaa bbbb".into(),
            entities: serde_json::json!([
                {"@type": "textEntity", "offset": 0, "length": 4,
                 "type": {"@type": "textEntityTypeBold"}},
                {"@type": "textEntity", "offset": 5, "length": 4,
                 "type": {"@type": "textEntityTypeItalic"}},
            ]),
        };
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
