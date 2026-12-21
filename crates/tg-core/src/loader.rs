//! History loading state machine (sans-io): decides *what* to request and
//! applies results to the `HistoryWindow`; the caller performs the actual
//! TDLib call. This keeps re-entrancy guards and edge flags testable without
//! a network.

use crate::history::{HistoryWindow, WindowDelta};
use crate::types::{Message, MessageId};

/// One page (50 keeps keyboard navigation fluid).
pub const PAGE_SIZE: i64 = 50;
/// Initial-load continuation bound: keep requesting older slices until this
/// many messages arrived or the end was hit (a bounded loop for a window
/// that cannot scroll yet).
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

impl PageOutcome {
    /// An answer to a request the loader was not waiting on: nothing applied,
    /// nothing asked.
    pub const IGNORED: PageOutcome = PageOutcome {
        delta: WindowDelta::UNCHANGED,
        retry: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Initial,
    Older,
    Newer,
}

/// Where the initial request was anchored, with the newest message of
/// whatever this conversation is scoped to as it stood when the load began.
/// That message is what says whether a slice reached the present; the read
/// marker cannot, because the initial request asks for only half a page of
/// messages newer than it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitialAnchor {
    /// Run from the newest message down. The scope may not name its newest
    /// message at all.
    Newest { last_message_id: Option<MessageId> },
    /// Around the read marker, which is chosen only when the scope names a
    /// newest message the marker has not reached.
    Unread { last_message_id: MessageId },
}

impl InitialAnchor {
    fn last_message_id(self) -> Option<MessageId> {
        match self {
            InitialAnchor::Newest { last_message_id } => last_message_id,
            InitialAnchor::Unread { last_message_id } => Some(last_message_id),
        }
    }
}

pub struct HistoryLoader {
    pub window: HistoryWindow,
    phase: Phase,
    /// Answers to initial requests received so far in this load.
    initial_attempts: u32,
    /// Whether an initial answer has been taken as the first slice. Until
    /// then the window is the empty one `begin_initial` left.
    first_slice_applied: bool,
    last_read_inbox_message_id: MessageId,
    anchor: InitialAnchor,
    /// Repeats already spent on the edge request in hand. Reset by every
    /// fresh ask and by every page that actually extended the window, so the
    /// budget bounds one stall rather than the conversation's whole life.
    edge_attempts: u32,
    /// The request this loader is waiting on. An answer to any other — one
    /// asked for before a jump replaced the loader, or one that crossed this
    /// one in flight — is not applied: it would extend the window with
    /// another request's messages and end a wait that is still going on.
    in_flight: Option<HistoryRequest>,
}

impl Default for HistoryLoader {
    fn default() -> Self {
        HistoryLoader {
            window: HistoryWindow::new(),
            phase: Phase::Idle,
            initial_attempts: 0,
            first_slice_applied: false,
            last_read_inbox_message_id: 0,
            anchor: InitialAnchor::Newest {
                last_message_id: None,
            },
            edge_attempts: 0,
            in_flight: None,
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

    /// Records `request` as the one now awaited and hands it out.
    fn ask(&mut self, phase: Phase, request: HistoryRequest) -> Option<HistoryRequest> {
        self.phase = phase;
        self.in_flight = Some(request.clone());
        Some(request)
    }

    /// Whether `request` is the one this loader is waiting on, as `phase`.
    fn awaits(&self, phase: Phase, request: &HistoryRequest) -> bool {
        self.phase == phase && self.in_flight.as_ref() == Some(request)
    }

    /// Stops waiting: the answer has been applied.
    fn settle(&mut self) {
        self.phase = Phase::Idle;
        self.in_flight = None;
    }

    /// Starts the initial load. Opens at the last-read position so the
    /// unread divider lands in the slice (`§6`); for fully read chats
    /// `last_read == last_message` and TDLib returns the newest page.
    ///
    /// The load starts from nothing: a window, edge flags or repeat budget
    /// left over from an earlier load describe a history this one replaces.
    pub fn begin_initial(
        &mut self,
        last_read_inbox_message_id: MessageId,
        last_message_id: Option<MessageId>,
    ) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle {
            return None;
        }
        self.window = HistoryWindow::new();
        self.edge_attempts = 0;
        self.initial_attempts = 0;
        self.first_slice_applied = false;
        self.last_read_inbox_message_id = last_read_inbox_message_id;
        self.anchor = match last_message_id {
            Some(last) if last_read_inbox_message_id != 0 && last != last_read_inbox_message_id => {
                InitialAnchor::Unread {
                    last_message_id: last,
                }
            }
            _ => InitialAnchor::Newest { last_message_id },
        };
        let request = match self.anchor {
            // Slice around the last read message: half older, half newer.
            InitialAnchor::Unread { .. } => HistoryRequest {
                from_message_id: last_read_inbox_message_id,
                offset: -(PAGE_SIZE / 2),
                limit: PAGE_SIZE,
            },
            // From the newest message down.
            InitialAnchor::Newest { .. } => HistoryRequest {
                from_message_id: 0,
                offset: 0,
                limit: PAGE_SIZE,
            },
        };
        self.ask(Phase::Initial, request)
    }

    /// Applies the initial slice (TDLib order: newest first) answering
    /// `request`. Returns a follow-up request when the slice is too small to
    /// fill the view (TDLib "may return fewer" contract), and `None` both
    /// when the load is done and when `request` is not the one awaited.
    ///
    /// An empty *first* answer is not believed while the scope names a
    /// newest message: a history that has a message in it has not ended, and
    /// TDLib's "fewer than the limit" includes none at all. Taking it as the
    /// whole history latched both edges on an empty window, and with no
    /// message to page from, nothing could ever ask again. The same request
    /// is repeated instead, within the same bound as the continuation; a
    /// scope that names no newest message is empty, and is shown as such.
    pub fn apply_initial(
        &mut self,
        request: &HistoryRequest,
        messages: Vec<Message>,
    ) -> Option<HistoryRequest> {
        if !self.awaits(Phase::Initial, request) {
            return None;
        }
        self.initial_attempts += 1;
        let end_reached = messages.is_empty();
        if !self.first_slice_applied {
            if end_reached
                && self.anchor.last_message_id().is_some()
                && self.initial_attempts < INITIAL_MAX_ATTEMPTS
            {
                return self.ask(Phase::Initial, request.clone());
            }
            self.first_slice_applied = true;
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
        if !self.window.oldest_loaded
            && self.window.message_count() < INITIAL_TARGET
            && self.initial_attempts < INITIAL_MAX_ATTEMPTS
        {
            // Paged back from the oldest message shown. A window with none
            // has nothing to page from, and asking "from 0" would be the
            // first request again rather than an older page.
            if let Some(from_message_id) = self.window.first_message_id() {
                return self.ask(
                    Phase::Initial,
                    HistoryRequest {
                        from_message_id,
                        offset: 0,
                        limit: PAGE_SIZE,
                    },
                );
            }
        }
        self.settle();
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
    /// reader got each time. This asks the answerable question instead,
    /// comparing the last loaded message against the chat's own newest one.
    fn reached_present(&self, messages: &[Message]) -> bool {
        match self.anchor {
            // The request ran from the newest message down.
            InitialAnchor::Newest { .. } => true,
            InitialAnchor::Unread { last_message_id } => {
                slice_reaches_present(messages, Some(last_message_id))
            }
        }
    }

    /// Requests the next older page (anchor = oldest shown message,
    /// offset 0).
    pub fn begin_older(&mut self) -> Option<HistoryRequest> {
        self.edge_attempts = 0;
        self.request_older()
    }

    fn request_older(&mut self) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle || self.window.oldest_loaded {
            return None;
        }
        let from = self.window.first_message_id()?;
        let request = HistoryRequest {
            from_message_id: from,
            offset: 0,
            limit: PAGE_SIZE,
        };
        self.ask(Phase::Older, request)
    }

    /// Applies the older page answering `request`; an answer to anything
    /// but the awaited request changes nothing.
    pub fn apply_older(&mut self, request: &HistoryRequest, messages: Vec<Message>) -> PageOutcome {
        if !self.awaits(Phase::Older, request) {
            return PageOutcome::IGNORED;
        }
        self.settle();
        // An empty answer is the start of the history. A short one is not,
        // and is repeated below rather than believed.
        let end = messages.is_empty();
        let delta = self.window.prepend_older(messages, end);
        self.edge_outcome(delta, false)
    }

    /// Requests the next newer page (anchor = newest shown message,
    /// offset -limit).
    pub fn begin_newer(&mut self) -> Option<HistoryRequest> {
        self.edge_attempts = 0;
        self.request_newer()
    }

    fn request_newer(&mut self) -> Option<HistoryRequest> {
        if self.phase != Phase::Idle || self.window.newest_loaded {
            return None;
        }
        let from = self.window.last_message_id()?;
        let request = HistoryRequest {
            from_message_id: from,
            offset: -PAGE_SIZE,
            limit: PAGE_SIZE,
        };
        self.ask(Phase::Newer, request)
    }

    /// Applies the newer page answering `request`; an answer to anything but
    /// the awaited request changes nothing. `chat_last_message_id` is the
    /// newest message of the scope being read, re-read at each call because
    /// it moves.
    ///
    /// Reaching it is the one positive proof that the present is loaded, and
    /// it has to be proved rather than assumed: `newest_loaded` also decides
    /// whether a live message may be inserted, so leaving it false forever
    /// would trade a frozen history for a silent one. Where the scope cannot
    /// name its newest message, the older rule stands — nothing newer arrived
    /// — but only once repeating the request has stopped producing anything.
    /// Where it can, pages that bring nothing are not proof of anything: the
    /// repeats stop, the edge stays open, and the next scroll asks again —
    /// latching there would accept live messages across a gap of ones never
    /// loaded and refuse every page that could fill it.
    pub fn apply_newer(
        &mut self,
        request: &HistoryRequest,
        messages: Vec<Message>,
        chat_last_message_id: Option<MessageId>,
    ) -> PageOutcome {
        if !self.awaits(Phase::Newer, request) {
            return PageOutcome::IGNORED;
        }
        self.settle();
        // Forward loads include the anchor message; dedup handles it.
        let newest_shown = self.window.last_message_id().unwrap_or(0);
        let end = match chat_last_message_id {
            Some(last) => newest_shown >= last || messages.iter().any(|m| m.id >= last),
            None => {
                let nothing_newer = !messages.iter().any(|m| m.id > newest_shown);
                nothing_newer && self.edge_attempts >= EDGE_MAX_ATTEMPTS
            }
        };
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
        let retry = if newer {
            self.request_newer()
        } else {
            self.request_older()
        };
        // The budget counts requests sent, not decisions to send one.
        if retry.is_some() {
            self.edge_attempts += 1;
        }
        PageOutcome { delta, retry }
    }

    /// Drops `request`, which failed, so loading can resume. A failure of a
    /// request this loader is not waiting on leaves the one it is alone.
    pub fn abort(&mut self, request: &HistoryRequest) {
        if self.in_flight.as_ref() != Some(request) {
            return;
        }
        self.settle();
        self.edge_attempts = 0;
    }
}

/// Whether a slice fetched around one message — a jump to it, or a
/// conversation opened at it — reaches the present: it holds the scope's
/// newest message (`last_message_id`, read when the slice arrives).
///
/// It decides `newest_loaded` for a window built from that slice, which also
/// gates live insertion. Taking it as false for a slice that does reach the
/// present left a short history, one that fits the pane, waiting for a
/// scroll that can never happen, and every new message was only counted as
/// "below". A scope that cannot name its newest message proves nothing here,
/// and the caller asks for a newer page to settle it.
pub fn slice_reaches_present(messages: &[Message], last_message_id: Option<MessageId>) -> bool {
    last_message_id.is_some_and(|last| messages.iter().any(|m| m.id >= last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slice_holding_the_newest_message_is_at_the_present() {
        let slice = vec![msg(8), msg(9), msg(10)];
        assert!(slice_reaches_present(&slice, Some(10)));
        // Newer than the newest TDLib named: the present moved meanwhile.
        assert!(slice_reaches_present(&slice, Some(9)));
        assert!(!slice_reaches_present(&slice, Some(11)));
        assert!(!slice_reaches_present(&slice, None));
        assert!(!slice_reaches_present(&[], Some(10)));
    }

    fn msg(id: MessageId) -> Message {
        crate::types::test_message(id, 1_700_000_000 + id, 5, false)
    }

    /// Runs an initial load to completion, answering every request with
    /// `slice` the first time and nothing after.
    fn load_initial(
        loader: &mut HistoryLoader,
        last_read: MessageId,
        last: Option<MessageId>,
        slice: Vec<Message>,
    ) {
        let mut request = loader.begin_initial(last_read, last);
        let mut answer = Some(slice);
        while let Some(req) = request.take() {
            request = loader.apply_initial(&req, answer.take().unwrap_or_default());
        }
    }

    #[test]
    fn initial_load_continues_until_target() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(0, Some(100)).unwrap();
        assert_eq!(req.from_message_id, 0);
        // TDLib returns a single message first (typical cold cache).
        let follow = loader.apply_initial(&req, vec![msg(100)]);
        let follow = follow.expect("must continue loading");
        assert_eq!(follow.from_message_id, 100);
        // Second slice big enough.
        let batch: Vec<Message> = (60..100).map(msg).collect();
        assert!(loader.apply_initial(&follow, batch).is_none());
        assert!(!loader.is_loading());
        assert_eq!(loader.window.message_count(), 41);
        assert!(loader.window.newest_loaded());
    }

    #[test]
    fn initial_load_stops_at_end() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(0, Some(3)).unwrap();
        let follow = loader.apply_initial(&req, vec![msg(3), msg(2)]).unwrap();
        assert_eq!(follow.from_message_id, 2);
        assert!(loader.apply_initial(&follow, vec![]).is_none());
        assert!(loader.window.oldest_loaded());
    }

    /// A loader used for a second initial load — another scope, or a reload
    /// after a jump — starts that load from nothing. Prepending the new
    /// first slice to the old window as an "older" page would keep the old
    /// edge flags and never ask whether the new one reached the present.
    #[test]
    fn a_second_initial_load_replaces_the_first() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 0, Some(500), (450..=500).map(msg).collect());
        assert!(loader.window.newest_loaded());

        load_initial(&mut loader, 100, Some(200), (76..=125).map(msg).collect());
        assert_eq!(loader.window.first_message_id(), Some(76));
        assert_eq!(loader.window.last_message_id(), Some(125));
        assert!(
            !loader.window.newest_loaded(),
            "the new slice stops short of the present"
        );
    }

    /// An answer to a request the loader is not waiting on — left over from
    /// before a jump, or crossing another — is not applied, and does not end
    /// the wait for the real one.
    #[test]
    fn an_answer_to_another_request_changes_nothing() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 0, None, (100..160).map(msg).collect());
        let stale = HistoryRequest {
            from_message_id: 7,
            offset: 0,
            limit: PAGE_SIZE,
        };
        // Nothing is awaited at all.
        assert_eq!(
            loader.apply_older(&stale, (1..7).map(msg).collect()),
            PageOutcome::IGNORED
        );
        assert_eq!(loader.window.first_message_id(), Some(100));

        let older = loader.begin_older().unwrap();
        assert_eq!(
            loader.apply_older(&stale, (1..7).map(msg).collect()),
            PageOutcome::IGNORED
        );
        assert_eq!(
            loader.apply_newer(&older, vec![msg(500)], None),
            PageOutcome::IGNORED,
            "an older request is not answered by a newer page"
        );
        // A failure of the stale request leaves the real one in flight.
        loader.abort(&stale);
        assert!(loader.is_loading());
        assert!(loader.apply_initial(&older, vec![msg(1)]).is_none());
        assert!(loader.is_loading());

        let outcome = loader.apply_older(&older, (50..100).map(msg).collect());
        assert!(outcome.delta.structural);
        assert_eq!(loader.window.first_message_id(), Some(50));
        assert!(!loader.is_loading());
    }

    #[test]
    fn unread_anchor_slices_around_last_read() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(50, Some(80)).unwrap();
        assert_eq!(req.from_message_id, 50);
        assert_eq!(req.offset, -(PAGE_SIZE / 2));
    }

    /// A chat read to its end, or one never read, opens at its newest
    /// message, not around a read marker.
    #[test]
    fn a_read_or_never_read_chat_opens_at_its_newest_message() {
        for (last_read, last) in [(80, 80), (0, 80)] {
            let mut loader = HistoryLoader::new();
            let req = loader.begin_initial(last_read, Some(last)).unwrap();
            assert_eq!((req.from_message_id, req.offset), (0, 0), "{last_read}");
        }
    }

    /// The first load stops once the window holds its target, and gives up
    /// after a bounded number of short pages.
    #[test]
    fn the_initial_load_stops_at_its_target_and_its_attempts() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(0, Some(1000)).unwrap();
        let target = 1000 - INITIAL_TARGET as i64;
        assert!(loader
            .apply_initial(&req, ((target + 1)..=1000).rev().map(msg).collect())
            .is_none());
        assert_eq!(loader.window.message_count(), INITIAL_TARGET);

        let mut loader = HistoryLoader::new();
        let mut request = loader.begin_initial(0, Some(1000));
        let mut next = 1000;
        let mut asked = 0;
        while let Some(req) = request.take() {
            asked += 1;
            request = loader.apply_initial(&req, vec![msg(next)]);
            next -= 1;
        }
        assert_eq!(asked, INITIAL_MAX_ATTEMPTS);
    }

    /// A failed request frees the loader for the next one; a failure of a
    /// request it is not waiting on leaves the one it is waiting on.
    #[test]
    fn a_failed_request_frees_the_loader_and_a_stale_failure_does_not() {
        let mut loader = HistoryLoader::new();
        load_initial(
            &mut loader,
            0,
            Some(100),
            (51..=100).rev().map(msg).collect(),
        );
        let older = loader.begin_older().expect("an older page");
        let stale = HistoryRequest {
            from_message_id: 7,
            ..older
        };
        loader.abort(&stale);
        assert!(loader.is_loading());
        loader.abort(&older);
        assert!(!loader.is_loading());
        assert_eq!(loader.begin_older(), Some(older));
    }

    #[test]
    fn single_flight_guard() {
        let mut loader = HistoryLoader::new();
        let req = loader.begin_initial(0, None).unwrap();
        assert!(loader.begin_older().is_none());
        assert!(loader.begin_initial(0, None).is_none());
        loader.apply_initial(&req, (1..40).map(msg).collect());
        assert!(loader.begin_older().is_some());
        assert!(loader.begin_newer().is_none()); // still loading older
    }

    #[test]
    fn newer_end_detection() {
        let mut loader = HistoryLoader::new();
        // Read up to 30 of 60: the slice around the marker stops short of
        // the present, so the newest edge is still open.
        load_initial(&mut loader, 30, Some(60), (1..60).map(msg).collect());
        assert!(!loader.window.newest_loaded());
        let req = loader.begin_newer().unwrap();
        assert_eq!(req.offset, -PAGE_SIZE);
        // The chat's newest message is the one already shown, so this page
        // reaches the present and says so at once.
        loader.apply_newer(&req, vec![msg(59)], Some(59));
        assert!(loader.window.newest_loaded());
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
        assert!(loader.apply_initial(&req, slice).is_none());
        assert!(
            !loader.window.newest_loaded(),
            "75 messages are still unloaded ahead of the reader"
        );
        // So the reader can keep going.
        let req = loader
            .begin_newer()
            .expect("the next page must be asked for");
        assert_eq!(req.from_message_id, 125);
        let outcome = loader.apply_newer(&req, (126..=175).map(msg).collect(), Some(200));
        assert!(outcome.delta.structural);
        assert!(!loader.window.newest_loaded());
        let req = loader.begin_newer().expect("and the page after that");
        assert_eq!(req.from_message_id, 175);
        loader.apply_newer(&req, (176..=200).map(msg).collect(), Some(200));
        assert!(
            loader.window.newest_loaded(),
            "the chat's own newest message arrived, so the present is loaded"
        );
    }

    /// A slice that does reach the chat's newest message is the newest slice,
    /// unread marker or not — otherwise every fully-caught-up chat would go
    /// on asking for pages that do not exist.
    #[test]
    fn an_initial_slice_that_reaches_the_present_says_so() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 100, Some(110), (80..=110).map(msg).collect());
        assert!(loader.window.newest_loaded());
        assert!(loader.begin_newer().is_none());
    }

    /// TDLib "can return fewer messages than the specified limit" and expects
    /// the request to be repeated. Nothing else will: a page that added no
    /// rows moved no scrollbar, so no scroll event follows it.
    #[test]
    fn a_short_page_is_asked_for_again_rather_than_believed() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 100, Some(200), (76..=125).map(msg).collect());
        let req = loader.begin_newer().unwrap();

        // TDLib answers with the anchor alone — nothing new.
        let outcome = loader.apply_newer(&req, vec![msg(125)], Some(200));
        assert!(!outcome.delta.structural);
        let retry = outcome.retry.expect("a short answer is repeated");
        assert_eq!(retry, req, "repeated verbatim, as the schema asks");
        assert!(!loader.window.newest_loaded());

        // The repeat carries the rest, and the budget starts again.
        let outcome = loader.apply_newer(&retry, (126..=175).map(msg).collect(), Some(200));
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
        load_initial(&mut loader, 30, Some(60), (1..60).map(msg).collect());
        assert!(!loader.window.newest_loaded());
        // From here on the scope cannot name its newest message.
        let mut request = loader.begin_newer();
        let mut asks = 0;
        while let Some(req) = request.take() {
            asks += 1;
            assert!(asks <= EDGE_MAX_ATTEMPTS + 1, "the repeats must be bounded");
            request = loader.apply_newer(&req, vec![msg(59)], None).retry;
        }
        assert_eq!(asks, EDGE_MAX_ATTEMPTS + 1);
        assert!(loader.window.newest_loaded());
        assert!(!loader.is_loading());
    }

    /// A scope that does name its newest message is not declared caught up
    /// by pages that bring nothing: with seventy-five messages still ahead,
    /// latching would refuse every later page and let live messages in across
    /// the gap. The repeats stop, the edge stays open, and the next scroll
    /// asks again.
    #[test]
    fn short_pages_never_latch_a_scope_whose_newest_message_is_known() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 100, Some(200), (76..=125).map(msg).collect());
        let mut request = loader.begin_newer();
        let mut asks = 0;
        while let Some(req) = request.take() {
            asks += 1;
            assert!(asks <= EDGE_MAX_ATTEMPTS + 1, "the repeats must be bounded");
            request = loader.apply_newer(&req, vec![msg(125)], Some(200)).retry;
        }
        assert_eq!(asks, EDGE_MAX_ATTEMPTS + 1);
        assert!(!loader.window.newest_loaded());
        assert!(!loader.is_loading());

        let req = loader.begin_newer().expect("a later scroll asks again");
        loader.apply_newer(&req, (126..=200).map(msg).collect(), Some(200));
        assert!(loader.window.newest_loaded());
    }

    /// An older page that adds nothing is repeated the same way, but never
    /// latches: the oldest edge only gates requests, so leaving it open costs
    /// one more ask rather than a silent history.
    #[test]
    fn an_older_page_that_adds_nothing_is_repeated_but_never_latches() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 0, Some(60), (10..60).map(msg).collect());
        let mut request = loader.begin_older();
        let mut asks = 0;
        while let Some(req) = request.take() {
            asks += 1;
            assert!(asks <= EDGE_MAX_ATTEMPTS + 1, "the repeats must be bounded");
            request = loader.apply_older(&req, vec![msg(10)]).retry;
        }
        assert_eq!(asks, EDGE_MAX_ATTEMPTS + 1);
        assert!(!loader.window.oldest_loaded());
        assert!(!loader.is_loading());
        assert!(loader.begin_older().is_some(), "a later scroll asks again");
    }

    /// A first answer with nothing in it, from a chat whose newest message is
    /// known, used to latch both edges on an empty window: no message to page
    /// from, no page ever asked for, an empty history until the chat was
    /// reopened. It is asked for again instead, exactly as it was.
    #[test]
    fn an_empty_first_answer_from_a_chat_with_messages_is_asked_again() {
        for (last_read, last) in [(0, Some(100)), (50, Some(100))] {
            let mut loader = HistoryLoader::new();
            let first = loader.begin_initial(last_read, last).unwrap();
            let again = loader
                .apply_initial(&first, vec![])
                .expect("an empty first answer is repeated");
            assert_eq!(again, first, "repeated verbatim");
            assert!(!loader.window.oldest_loaded());
            assert!(!loader.window.newest_loaded());

            let slice: Vec<Message> = (60..=100).map(msg).collect();
            assert!(loader.apply_initial(&again, slice).is_none());
            assert!(!loader.is_loading());
            assert_eq!(loader.window.first_message_id(), Some(60));
            assert!(loader.window.newest_loaded());
            assert!(!loader.window.oldest_loaded());
            assert!(loader.begin_older().is_some(), "and paging works from it");
        }
    }

    /// The repeats are bounded like the continuation, and what is still
    /// empty at the end is shown as empty rather than asked for forever.
    #[test]
    fn empty_first_answers_are_repeated_a_bounded_number_of_times() {
        let mut loader = HistoryLoader::new();
        let mut request = loader.begin_initial(0, Some(100));
        let mut asks = 0;
        while let Some(req) = request.take() {
            asks += 1;
            assert!(asks <= INITIAL_MAX_ATTEMPTS, "the repeats must be bounded");
            request = loader.apply_initial(&req, vec![]);
        }
        assert_eq!(asks, INITIAL_MAX_ATTEMPTS);
        assert!(!loader.is_loading());
        assert!(loader.window.is_empty());
    }

    /// A scope that names no newest message has none: its empty answer is
    /// the whole history, believed at once.
    #[test]
    fn an_empty_scope_settles_on_its_first_answer() {
        let mut loader = HistoryLoader::new();
        let first = loader.begin_initial(0, None).unwrap();
        assert!(loader.apply_initial(&first, vec![]).is_none());
        assert!(!loader.is_loading());
        assert!(loader.window.oldest_loaded());
        assert!(loader.window.newest_loaded());
    }

    #[test]
    fn an_empty_older_page_is_the_start_of_the_history() {
        let mut loader = HistoryLoader::new();
        load_initial(&mut loader, 0, Some(60), (10..60).map(msg).collect());
        let req = loader.begin_older().unwrap();
        let outcome = loader.apply_older(&req, vec![]);
        assert!(loader.window.oldest_loaded());
        assert!(outcome.retry.is_none());
        assert!(loader.begin_older().is_none());
    }
}
