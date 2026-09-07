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
/// How many times one edge request is repeated before its answer is taken at
/// face value. TDLib's schema says the number of returned messages "is chosen
/// by TDLib and can be smaller than the specified limit", and its instruction
/// for a short answer is to ask again — so a page that extended nothing is
/// not evidence that the history ended.
const EDGE_MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRequest {
    pub from_message_id: MessageId,
    pub offset: i64,
    pub limit: i64,
}

/// What one older/newer page did to the window, and whether the loader wants
/// the same request sent again.
///
/// The retry exists because nothing else would ever ask. Pagination is driven
/// by the scroll adjustment, and a page that added no rows moves nothing — so
/// no scroll event follows, and a conversation that stalled here stays
/// stalled until it is closed and reopened.
#[derive(Debug, Clone, PartialEq)]
pub struct PageOutcome {
    pub delta: WindowDelta,
    pub retry: Option<HistoryRequest>,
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
    /// The newest message of whatever this conversation is scoped to, as it
    /// stood when the initial load began. It is what says whether a slice
    /// reached the present; the read marker cannot, because the initial
    /// request asks for only half a page of messages newer than it.
    last_message_id: Option<MessageId>,
    /// True when the initial request was anchored at the read marker rather
    /// than run from the newest message down.
    unread_anchored: bool,
    /// Repeats already spent on the edge request in hand. Reset by every
    /// fresh ask and by every page that actually extended the window, so the
    /// budget bounds one stall rather than the conversation's whole life.
    edge_attempts: u32,
}

impl Default for HistoryLoader {
    fn default() -> Self {
        HistoryLoader {
            window: HistoryWindow::new(),
            phase: Phase::Idle,
            initial_attempts: 0,
            last_read_inbox_message_id: 0,
            last_message_id: None,
            unread_anchored: false,
            edge_attempts: 0,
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
        self.last_message_id = last_message_id;
        let unread_anchor = last_read_inbox_message_id != 0
            && last_message_id.is_some_and(|last| last != last_read_inbox_message_id);
        self.unread_anchored = unread_anchor;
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
        let end_reached = messages.is_empty();
        if self.window.is_empty() {
            let newest_loaded = self.reached_present(&messages);
            self.window.reset_initial(
                messages,
                self.last_read_inbox_message_id,
                end_reached,
                newest_loaded,
            );
        } else {
            // Continuation slices only ever extend the window backwards, so
            // the newest edge keeps whatever the first slice established.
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

    /// Whether the first initial slice reached the present.
    ///
    /// A load anchored at the read marker asks for `PAGE_SIZE / 2` messages
    /// newer than it and no more, so "the slice contains something newer than
    /// the marker" answers a different question — with a hundred unread it is
    /// true of a window that stops seventy-five messages short. Deciding it
    /// that way latched `newest_loaded`, and `begin_newer` then refused every
    /// page for the life of the conversation: the history stopped advancing
    /// until the chat was closed and reopened, which is exactly how far the
    /// reader got each time. Unigram asks the answerable question instead,
    /// comparing the last loaded message against the chat's own newest one
    /// (`DialogViewModel.IsEndReached`), and so does this.
    fn reached_present(&self, messages: &[Message]) -> bool {
        if !self.unread_anchored {
            // The request ran from the newest message down.
            return true;
        }
        match self.last_message_id {
            Some(last) => messages.iter().any(|m| m.id >= last),
            None => messages.is_empty(),
        }
    }

    /// Requests the next older page (anchor = oldest shown message,
    /// offset 0 — Unigram's Backward branch).
    pub fn begin_older(&mut self) -> Option<HistoryRequest> {
        self.edge_attempts = 0;
        self.request_older()
    }

    fn request_older(&mut self) -> Option<HistoryRequest> {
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

    pub fn apply_older(&mut self, messages: Vec<Message>) -> PageOutcome {
        debug_assert_eq!(self.phase, Phase::Older);
        self.phase = Phase::Idle;
        // An empty answer is the start of the history (Unigram's rule). A
        // short one is not, and is repeated below rather than believed.
        let end = messages.is_empty();
        let delta = self.window.prepend_older(messages, end);
        self.edge_outcome(delta, false)
    }

    /// Requests the next newer page (anchor = newest shown message,
    /// offset -limit — Unigram's Forward branch).
    pub fn begin_newer(&mut self) -> Option<HistoryRequest> {
        self.edge_attempts = 0;
        self.request_newer()
    }

    fn request_newer(&mut self) -> Option<HistoryRequest> {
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

    /// Applies a newer page. `chat_last_message_id` is the newest message of
    /// the scope being read, re-read at each call because it moves.
    ///
    /// Reaching it is the one positive proof that the present is loaded, and
    /// it has to be proved rather than assumed: `newest_loaded` also decides
    /// whether a live message may be inserted, so leaving it false forever
    /// would trade a frozen history for a silent one. Where the scope cannot
    /// name its newest message, the older rule stands — nothing newer arrived
    /// — but only once repeating the request has stopped producing anything.
    pub fn apply_newer(
        &mut self,
        messages: Vec<Message>,
        chat_last_message_id: Option<MessageId>,
    ) -> PageOutcome {
        debug_assert_eq!(self.phase, Phase::Newer);
        self.phase = Phase::Idle;
        // Forward loads include the anchor message; dedup handles it.
        let newest_shown = self.window.last_message_id().unwrap_or(0);
        let reached_last = chat_last_message_id
            .is_some_and(|last| newest_shown >= last || messages.iter().any(|m| m.id >= last));
        let nothing_newer = !messages.iter().any(|m| m.id > newest_shown);
        let end = reached_last || (nothing_newer && self.edge_attempts >= EDGE_MAX_ATTEMPTS);
        let delta = self.window.append_newer(messages, end);
        self.edge_outcome(delta, true)
    }

    /// Decides whether an edge request that changed nothing is repeated.
    ///
    /// A page that extended the window needs no help: it moved the scroll
    /// position, so the next one is asked for in the ordinary way, and the
    /// budget starts again. A page that extended nothing has to ask again
    /// here or never — see `PageOutcome`.
    fn edge_outcome(&mut self, delta: WindowDelta, newer: bool) -> PageOutcome {
        if delta.structural {
            self.edge_attempts = 0;
            return PageOutcome { delta, retry: None };
        }
        let edge_loaded = if newer {
            self.window.newest_loaded
        } else {
            self.window.oldest_loaded
        };
        if edge_loaded || self.edge_attempts >= EDGE_MAX_ATTEMPTS {
            return PageOutcome { delta, retry: None };
        }
        self.edge_attempts += 1;
        let retry = if newer {
            self.request_newer()
        } else {
            self.request_older()
        };
        PageOutcome { delta, retry }
    }

    /// Drops a failed in-flight request so loading can resume.
    pub fn abort(&mut self) {
        self.phase = Phase::Idle;
        self.edge_attempts = 0;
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
        // The chat's newest message is the one already shown, so this page
        // reaches the present and says so at once.
        loader.apply_newer(vec![msg(59)], Some(59));
        assert!(loader.window.newest_loaded);
    }

    /// The reported freeze: a hundred unread messages, read one at a time,
    /// and the history stops advancing partway through until the chat is
    /// closed and reopened. The initial slice carries messages newer than
    /// the read marker but nowhere near the chat's newest, so calling that
    /// "the newest slice is loaded" refuses every page that follows.
    #[test]
    fn a_long_unread_run_does_not_claim_the_newest_slice() {
        let mut loader = HistoryLoader::new();
        // Read up to 100, newest is 200: a hundred unread.
        let req = loader.begin_initial(100, Some(200)).unwrap();
        assert_eq!(req.from_message_id, 100);
        // TDLib answers with the half-page either side of the marker.
        let slice: Vec<Message> = (76..=125).map(msg).collect();
        assert!(loader.apply_initial(slice).is_none());
        assert!(
            !loader.window.newest_loaded,
            "75 messages are still unloaded ahead of the reader"
        );
        // So the reader can keep going.
        let req = loader
            .begin_newer()
            .expect("the next page must be asked for");
        assert_eq!(req.from_message_id, 125);
        let outcome = loader.apply_newer((126..=175).map(msg).collect(), Some(200));
        assert!(outcome.delta.structural);
        assert!(!loader.window.newest_loaded);
        let req = loader.begin_newer().expect("and the page after that");
        assert_eq!(req.from_message_id, 175);
        loader.apply_newer((176..=200).map(msg).collect(), Some(200));
        assert!(
            loader.window.newest_loaded,
            "the chat's own newest message arrived, so the present is loaded"
        );
    }

    /// A slice that does reach the chat's newest message is the newest slice,
    /// unread marker or not — otherwise every fully-caught-up chat would go
    /// on asking for pages that do not exist.
    #[test]
    fn an_initial_slice_that_reaches_the_present_says_so() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(100, Some(110)).unwrap();
        loader.apply_initial((80..=110).map(msg).collect());
        assert!(loader.window.newest_loaded);
        assert!(loader.begin_newer().is_none());
    }

    /// TDLib "can return fewer messages than the specified limit" and expects
    /// the request to be repeated. Nothing else will: a page that added no
    /// rows moved no scrollbar, so no scroll event follows it.
    #[test]
    fn a_short_page_is_asked_for_again_rather_than_believed() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(100, Some(200)).unwrap();
        loader.apply_initial((76..=125).map(msg).collect());
        let req = loader.begin_newer().unwrap();

        // TDLib answers with the anchor alone — nothing new.
        let outcome = loader.apply_newer(vec![msg(125)], Some(200));
        assert!(!outcome.delta.structural);
        let retry = outcome.retry.expect("a short answer is repeated");
        assert_eq!(retry, req, "repeated verbatim, as the schema asks");
        assert!(!loader.window.newest_loaded);

        // The repeat carries the rest, and the budget starts again.
        let outcome = loader.apply_newer((126..=175).map(msg).collect(), Some(200));
        assert!(outcome.delta.structural);
        assert!(outcome.retry.is_none());
        assert_eq!(loader.window.last_message_id(), Some(175));
    }

    /// The repeats are bounded, and a scope that cannot name its newest
    /// message still settles — `newest_loaded` gates live insertion too, so
    /// it cannot stay false forever.
    #[test]
    fn repeats_are_bounded_and_settle_without_a_known_newest_message() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(0, None).unwrap();
        loader.apply_initial((1..60).map(msg).collect());
        loader.window.newest_loaded = false;
        let mut request = loader.begin_newer();
        let mut asks = 0;
        while let Some(_req) = request.take() {
            asks += 1;
            assert!(asks <= EDGE_MAX_ATTEMPTS + 1, "the repeats must be bounded");
            request = loader.apply_newer(vec![msg(59)], None).retry;
        }
        assert_eq!(asks, EDGE_MAX_ATTEMPTS + 1);
        assert!(loader.window.newest_loaded);
        assert!(!loader.is_loading());
    }

    /// An older page that adds nothing is repeated the same way, but never
    /// latches: the oldest edge only gates requests, so leaving it open costs
    /// one more ask rather than a silent history.
    #[test]
    fn an_empty_older_page_is_the_start_of_the_history() {
        let mut loader = HistoryLoader::new();
        loader.begin_initial(0, Some(60)).unwrap();
        loader.apply_initial((10..60).map(msg).collect());
        loader.begin_older().unwrap();
        let outcome = loader.apply_older(vec![]);
        assert!(loader.window.oldest_loaded);
        assert!(outcome.retry.is_none());
        assert!(loader.begin_older().is_none());
    }
}
