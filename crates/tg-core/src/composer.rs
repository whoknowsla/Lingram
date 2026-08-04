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
    pub entities: serde_json::Value,
    pub header: ComposerHeader,
    /// True once the user typed since the last draft application/flush;
    /// remote drafts are ignored while dirty (last-writer-wins with local
    /// priority, Unigram's equality check).
    dirty: bool,
    /// Last draft state pushed to TDLib, to skip redundant round-trips
    /// (Unigram's `_draft` cache).
    last_saved: Option<Draft>,
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            text: String::new(),
            entities: serde_json::Value::Array(Vec::new()),
            header: ComposerHeader::None,
            dirty: false,
            last_saved: None,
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

    pub fn begin_reply(&mut self, message_id: MessageId, sender: String, preview: String) {
        // Reply replaces an existing reply header; edit state is exclusive
        // and must be cancelled explicitly first.
        if !self.is_editing() {
            self.header = ComposerHeader::Reply {
                message_id,
                sender,
                preview,
            };
            self.dirty = true;
        }
    }

    /// Enters edit mode, saving nothing: while editing, drafts are not
    /// saved (`SaveDraft` early-return).
    pub fn begin_edit(&mut self, message_id: MessageId, original: FormattedText) {
        self.header = ComposerHeader::Edit {
            message_id,
            original: original.clone(),
        };
        self.text = original.text;
        self.entities = original.entities;
    }

    /// Escape: cancel header. Returns true when something was cancelled.
    /// Cancelling an edit restores the pre-edit (draft) text empty state.
    pub fn cancel_header(&mut self) -> bool {
        match &self.header {
            ComposerHeader::None => false,
            ComposerHeader::Edit { .. } => {
                self.header = ComposerHeader::None;
                self.text.clear();
                self.entities = serde_json::Value::Array(Vec::new());
                true
            }
            ComposerHeader::Reply { .. } => {
                self.header = ComposerHeader::None;
                self.dirty = true;
                true
            }
        }
    }

    /// Clears text + header after a successful send/edit submission.
    pub fn clear_after_send(&mut self) {
        self.text.clear();
        self.entities = serde_json::Value::Array(Vec::new());
        self.header = ComposerHeader::None;
        self.dirty = true;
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
        let current_reply = match &self.header {
            ComposerHeader::Reply { message_id, .. } => Some(*message_id),
            _ => None,
        };
        if self.text == new_text && self.entities == new_entities && current_reply == new_reply {
            return false;
        }
        self.text = new_text;
        self.entities = new_entities;
        self.header = match new_reply {
            // Sender/preview resolved by the controller afterwards.
            Some(id) => ComposerHeader::Reply {
                message_id: id,
                sender: String::new(),
                preview: String::new(),
            },
            None => ComposerHeader::None,
        };
        self.dirty = false;
        self.last_saved = draft.cloned();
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
        let reply = match &self.header {
            ComposerHeader::Reply { message_id, .. } => Some(*message_id),
            _ => None,
        };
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
pub fn split_formatted_text(text: &FormattedText, limit: usize) -> Vec<FormattedText> {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    if units.len() <= limit {
        return vec![text.clone()];
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    while start < units.len() {
        let mut end = (start + limit).min(units.len());
        // Never split a surrogate pair.
        if end < units.len() && (0xDC00..0xE000).contains(&units[end]) {
            end -= 1;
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

fn clip_entities(entities: &serde_json::Value, start: i64, end: i64) -> serde_json::Value {
    let Some(list) = entities.as_array() else {
        return serde_json::Value::Array(vec![]);
    };
    let clipped: Vec<serde_json::Value> = list
        .iter()
        .filter_map(|e| {
            let offset = e["offset"].as_i64()?;
            let length = e["length"].as_i64()?;
            let (s, t) = (offset.max(start), (offset + length).min(end));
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
}
