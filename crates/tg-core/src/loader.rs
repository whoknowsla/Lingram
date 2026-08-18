//! History loading state machine (sans-io): decides *what* to request and
//! applies results to the `HistoryWindow`; the caller performs the actual
//! TDLib call. This keeps re-entrancy guards and edge flags testable without
//! a network (`subsystem-message-history.md`).

use crate::history::{HistoryWindow, WindowDelta};
use crate::types::{Message, MessageId};

/// One page (Unigram loads 20-50; 50 keeps keyboard navigation fluid).
pub const PAGE_SIZE: i64 = 50;
/// Initial-load continuation bound: keep requesting older slices until this
/// many messages arrived or the end was hit (bounded like Unigram's
/// non-scrollable loop, `interaction-invariants.md §3`).
pub const INITIAL_TARGET: usize = 30;
const INITIAL_MAX_ATTEMPTS: u32 = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRequest {
    pub from_message_id: MessageId,
    pub offset: i64,
    pub limit: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Initial,
    Older,
    Newer,
}

pub struct HistoryLoader {
    pub window: HistoryWindow,
    phase: Phase,
    initial_attempts: u32,
    last_read_inbox_message_id: MessageId,
}

impl Default for HistoryLoader {
    fn default() -> Self {
        HistoryLoader {
            window: HistoryWindow::new(),
            phase: Phase::Idle,
            initial_attempts: 0,
            last_read_inbox_message_id: 0,
        }
    }
}

impl HistoryLoader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_loading(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// Starts the initial load. Opens at the last-read position so the
    /// unread divider lands in the slice (`§6`); for fully read chats
    /// `last_read == last_message` and TDLib returns the newest page.
    pub fn begin_initial(
        &mut self,
        last_read_inbox_message_id: MessageId,
        last_message_id: Option<MessageId>,
    ) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle {
            return None;
        }
        self.phase = Phase::Initial;
        self.initial_attempts = 0;
        self.last_read_inbox_message_id = last_read_inbox_message_id;
        let unread_anchor = last_read_inbox_message_id != 0
            && last_message_id.is_some_and(|last| last != last_read_inbox_message_id);
        if unread_anchor {
            // Slice around the last read message: half older, half newer.
            Some(HistoryRequest {
                from_message_id: last_read_inbox_message_id,
                offset: -(PAGE_SIZE / 2),
                limit: PAGE_SIZE,
            })
        } else {
            // From the newest message down.
            Some(HistoryRequest {
                from_message_id: 0,
                offset: 0,
                limit: PAGE_SIZE,
            })
        }
    }

    /// Applies the initial slice (TDLib order: newest first). Returns a
    /// follow-up request when the slice is too small to fill the view
    /// (TDLib "may return fewer" contract).
    pub fn apply_initial(&mut self, messages: Vec<Message>) -> Option<HistoryRequest> {
        debug_assert_eq!(self.phase, Phase::Initial);
        let newest_loaded = if self.window.is_empty() {
            let requested_around_unread = self.last_read_inbox_message_id != 0;
            let has_newer_than_read = messages
                .iter()
                .any(|m| m.id > self.last_read_inbox_message_id);
            // If we anchored at last-read and got nothing newer, the read
            // message IS the newest → newest slice loaded.
            !requested_around_unread || has_newer_than_read || messages.is_empty()
        } else {
            true
        };
        let end_reached = messages.is_empty();
        if self.window.is_empty() {
            self.window.reset_initial(
                messages,
                self.last_read_inbox_message_id,
                end_reached,
                newest_loaded,
            );
        } else {
            self.window.prepend_older(messages, end_reached);
        }
        self.initial_attempts += 1;
        if !self.window.oldest_loaded
            && self.window.message_count() < INITIAL_TARGET
            && self.initial_attempts < INITIAL_MAX_ATTEMPTS
        {
            return Some(HistoryRequest {
                from_message_id: self.window.first_message_id().unwrap_or(0),
                offset: 0,
                limit: PAGE_SIZE,
            });
        }
        self.phase = Phase::Idle;
        None
    }

    /// Requests the next older page (anchor = oldest shown message,
    /// offset 0 — Unigram's Backward branch).
    pub fn begin_older(&mut self) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle || self.window.oldest_loaded {
            return None;
        }
        let from = self.window.first_message_id()?;
        self.phase = Phase::Older;
        Some(HistoryRequest {
            from_message_id: from,
            offset: 0,
            limit: PAGE_SIZE,
        })
    }

    pub fn apply_older(&mut self, messages: Vec<Message>) -> WindowDelta {
        debug_assert_eq!(self.phase, Phase::Older);
        self.phase = Phase::Idle;
        let end = messages.is_empty();
        self.window.prepend_older(messages, end)
    }

    /// Requests the next newer page (anchor = newest shown message,
    /// offset -limit — Unigram's Forward branch).
    pub fn begin_newer(&mut self) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle || self.window.newest_loaded {
            return None;
        }
        let from = self.window.last_message_id()?;
        self.phase = Phase::Newer;
        Some(HistoryRequest {
            from_message_id: from,
            offset: -PAGE_SIZE,
            limit: PAGE_SIZE,
        })
    }

    pub fn apply_newer(&mut self, messages: Vec<Message>) -> WindowDelta {
        debug_assert_eq!(self.phase, Phase::Newer);
        self.phase = Phase::Idle;
        // Forward loads include the anchor message; dedup handles it. The
        // end is reached when nothing newer than the anchor arrived.
        let newest_shown = self.window.last_message_id().unwrap_or(0);
        let end = !messages.iter().any(|m| m.id > newest_shown);
        self.window.append_newer(messages, end)
    }

    /// Drops a failed in-flight request so loading can resume.
    pub fn abort(&mut self) {
        self.phase = Phase::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{FormattedText, MessageContent, SendingState};

    fn msg(id: MessageId) -> Message {
        Message {
            id,
            chat_id: 1,
            sender_user_id: Some(5),
            sender_chat_id: None,
            date: 1_700_000_000 + id,
            edit_date: 0,
            is_outgoing: false,
            is_channel_post: false,
            is_pinned: false,
            topic: None,
            reply_info: None,
            reply_to: None,
            sending_state: SendingState::Sent,
            content: MessageContent::Text(FormattedText::plain("x")),
            is_service: false,
            content_type: "messageText".into(),
            forward_origin: None,
            reactions: Vec::new(),
            reply_markup: crate::types::ReplyMarkup::default(),
        }
    }

    #[test]
    fn initial_load_continues_until_target() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(0, Some(100)).unwrap();
        assert_eq!(req.from_message_id, 0);
        // TDLib returns a single message first (typical cold cache).
        let follow = loader.apply_initial(vec![msg(100)]);
        let follow = follow.expect("must continue loading");
        assert_eq!(follow.from_message_id, 100);
        // Second slice big enough.
        let batch: Vec<Message> = (60..100).map(msg).collect();
        assert!(loader.apply_initial(batch).is_none());
        assert!(!loader.is_loading());
        assert_eq!(loader.window.message_count(), 41);
        assert!(loader.window.newest_loaded);
    }

    #[test]
    fn initial_load_stops_at_end() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(0, Some(3)).unwrap();
        let follow = loader.apply_initial(vec![msg(3), msg(2)]).unwrap();
        assert_eq!(follow.from_message_id, 2);
        assert!(loader.apply_initial(vec![]).is_none());
        assert!(loader.window.oldest_loaded);
    }

    #[test]
    fn unread_anchor_slices_around_last_read() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(50, Some(80)).unwrap();
        assert_eq!(req.from_message_id, 50);
        assert_eq!(req.offset, -(PAGE_SIZE / 2));
    }

    #[test]
    fn single_flight_guard() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(0, None).unwrap();
        assert!(loader.begin_older().is_none());
        assert!(loader.begin_initial(0, None).is_none());
        loader.apply_initial((1..40).map(msg).collect());
        assert!(loader.begin_older().is_some());
        assert!(loader.begin_newer().is_none()); // still loading older
    }

    #[test]
    fn newer_end_detection() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(0, None).unwrap();
        loader.apply_initial((1..60).map(msg).collect());
        // Window trimmed? 59 messages < 200, fine. Simulate scroll up then
        // forward load returning only known messages → end reached.
        loader.window.newest_loaded = false;
        let req = loader.begin_newer().unwrap();
        assert_eq!(req.offset, -PAGE_SIZE);
        loader.apply_newer(vec![msg(59)]);
        assert!(loader.window.newest_loaded);
    }
}
