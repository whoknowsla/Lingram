//! History window: the visible slice of one chat as an explicit row list.
//! All separator, grouping, divider, and
//! trimming rules are pure functions here, testable headless rather than
//! embedded in a widget collection.
//!
//! Invariants maintained after every mutation:
//! - messages ascending by id; no duplicates;
//! - a `DateSeparator` precedes the first message of each local day;
//! - `is_first`/`is_last` attach flags follow the 900-second same-sender
//!   rule, and a date separator always ends a group;
//! - at most one `UnreadDivider`, never trailing;
//! - at most `MAX_WINDOW` messages; trimming clears the far-end "loaded" flag.
//!
//! Id order is TDLib's own history order, messages still being sent
//! included: a yet-unsent message's id is TDLib's next one after the newest
//! server message it knows (`MessagesManager::get_next_message_id`), which
//! sorts after that message and before the next one the server assigns.

use crate::types::{Message, MessageId, SendingState};

/// Window cap (ADR-5).
pub const MAX_WINDOW: usize = 200;

/// Messages within this many seconds of the same sender attach into one
/// visual group (`are_together`, 900 s).
const ATTACH_WINDOW_SECS: i64 = 900;

// Variant size skew is fine: the window holds ≤ ~210 rows, and boxing the
// entry would ripple through every consumer for no measurable gain.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Message(MessageEntry),
    /// Date separator; value = local days since Unix epoch.
    DateSeparator(i64),
    UnreadDivider,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageEntry {
    pub message: Message,
    /// First message of its sender group (renders the sender header).
    pub is_first: bool,
    /// Last message of its sender group.
    pub is_last: bool,
}

impl Row {
    pub fn message(&self) -> Option<&Message> {
        match self {
            Row::Message(e) => Some(&e.message),
            _ => None,
        }
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message().map(|m| m.id)
    }
}

/// Local calendar day for a unix timestamp, using the process time zone.
pub use crate::localtime::local_day;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadDirection {
    Older,
    Newer,
}

/// Result of a structural mutation, for the view layer's anchoring logic.
///
/// The counts are rows, separators included, measured from the message that
/// was at that edge before the load: a load that reaches the window cap also
/// trims the opposite end, and the net change in length would hide the rows
/// it added.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowDelta {
    /// How many more rows now stand in front of the message that used to be
    /// first (view must re-anchor).
    pub prepended: usize,
    /// How many more rows now follow the message that used to be last.
    pub appended: usize,
    /// True when rows anywhere were removed/replaced — view rebuild region.
    /// A trim at the far end is one of those.
    pub structural: bool,
}

impl WindowDelta {
    /// A load that added nothing: the view has no anchoring to do.
    pub const UNCHANGED: WindowDelta = WindowDelta {
        prepended: 0,
        appended: 0,
        structural: false,
    };
}

/// A message row as it arrives. `normalize` recomputes the sender-block flags
/// for the whole window afterwards, so both start true.
fn fresh_row(message: Message) -> Row {
    Row::Message(MessageEntry {
        message,
        is_first: true,
        is_last: true,
    })
}

#[derive(Default)]
pub struct HistoryWindow {
    rows: Vec<Row>,
    /// The oldest message of the scope is in the window. Kept by the load
    /// and trim paths; within tg-core the loader also reads it to decide
    /// what to ask for next.
    pub(crate) oldest_loaded: bool,
    /// The scope's newest message is in the window, which is what lets
    /// [`push_live`](Self::push_live) append without leaving a gap. Same
    /// ownership as `oldest_loaded`.
    pub(crate) newest_loaded: bool,
}

impl HistoryWindow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether the window reaches the oldest message of its scope. Read-only
    /// outside tg-core: flipping it would stop or repeat paging.
    pub fn oldest_loaded(&self) -> bool {
        self.oldest_loaded
    }

    /// Whether the window reaches the newest message of its scope — the gate
    /// on live insertion. Read-only outside tg-core: setting it on a window
    /// that is not at the tail would let live messages in across a gap.
    pub fn newest_loaded(&self) -> bool {
        self.newest_loaded
    }

    pub fn message_count(&self) -> usize {
        self.rows.iter().filter(|r| r.message().is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        !self.rows.iter().any(|r| r.message().is_some())
    }

    pub fn first_message_id(&self) -> Option<MessageId> {
        self.rows.iter().find_map(Row::message_id)
    }

    pub fn last_message_id(&self) -> Option<MessageId> {
        self.rows.iter().rev().find_map(Row::message_id)
    }

    pub fn contains(&self, id: MessageId) -> bool {
        self.index_of(id).is_some()
    }

    pub fn index_of(&self, id: MessageId) -> Option<usize> {
        self.rows.iter().position(|r| r.message_id() == Some(id))
    }

    pub fn get_message(&self, id: MessageId) -> Option<&Message> {
        self.rows
            .iter()
            .find_map(|r| r.message().filter(|m| m.id == id))
    }

    /// Index of the first message row after the unread divider (initial
    /// focus target; a date separator may sit between them).
    pub fn first_unread_index(&self) -> Option<usize> {
        let divider = self.rows.iter().position(|r| *r == Row::UnreadDivider)?;
        self.rows[divider + 1..]
            .iter()
            .position(|r| r.message().is_some())
            .map(|offset| divider + 1 + offset)
    }

    /// Where focus lands when a conversation opens: the first unread
    /// message, else the newest row. `None` for an empty window.
    pub fn initial_focus_index(&self) -> Option<usize> {
        self.first_unread_index()
            .or_else(|| self.rows.len().checked_sub(1))
    }

    /// The row focus goes to when it comes back into the history from
    /// outside it: the message the reader was last on (`last_focused`)
    /// while it is still in the window, otherwise where opening the
    /// conversation puts it ([`initial_focus_index`](Self::initial_focus_index)).
    ///
    /// The list widget cannot answer this. GTK clears its focus child as
    /// soon as focus leaves it, and a list without a selection then offers
    /// its first row — the oldest of up to two hundred.
    pub fn return_index(&self, last_focused: Option<MessageId>) -> Option<usize> {
        last_focused
            .and_then(|id| self.index_of(id))
            .or_else(|| self.initial_focus_index())
    }

    /// Builds the initial window from an ascending slice, inserting the
    /// unread divider.
    pub fn reset_initial(
        &mut self,
        mut messages: Vec<Message>,
        last_read_inbox_message_id: MessageId,
        oldest_loaded: bool,
        newest_loaded: bool,
    ) {
        messages.sort_by_key(|m| m.id);
        messages.dedup_by_key(|m| m.id);

        // Divider target: scan newest→oldest over unread; incoming sets the
        // candidate, outgoing resets it.
        let mut divider_target: Option<MessageId> = None;
        if last_read_inbox_message_id != 0 {
            for m in messages.iter().rev() {
                if m.id <= last_read_inbox_message_id {
                    break;
                }
                divider_target = if m.is_outgoing { None } else { Some(m.id) };
            }
        }

        self.rows.clear();
        for m in messages {
            if divider_target == Some(m.id) {
                self.rows.push(Row::UnreadDivider);
            }
            self.rows.push(fresh_row(m));
        }
        self.oldest_loaded = oldest_loaded;
        self.newest_loaded = newest_loaded;
        // Every caller hands over one TDLib page, far below the cap, but the
        // cap is this window's invariant rather than its callers'. A slice
        // over it loses its oldest end, as a load of newer messages would:
        // the present stays reachable, a target at the middle of a slice up
        // to twice the cap stays in it, and `oldest_loaded` is cleared so
        // paging back still works. The divider survives exactly when its
        // first unread message does.
        self.trim(LoadDirection::Newer);
        self.normalize();
    }

    /// Merges an older slice (any order) before the current window. The
    /// delta's `prepended` counts rows (see [`WindowDelta`]); a slice that
    /// adds no message is [`WindowDelta::UNCHANGED`].
    pub fn prepend_older(&mut self, messages: Vec<Message>, end_reached: bool) -> WindowDelta {
        let anchor = self.first_message_id();
        let rows_in_front = anchor.and_then(|id| self.index_of(id));
        let boundary = anchor.unwrap_or(MessageId::MAX);
        let mut fresh: Vec<Message> = messages
            .into_iter()
            .filter(|m| m.id < boundary && !self.contains(m.id))
            .collect();
        fresh.sort_by_key(|m| m.id);
        fresh.dedup_by_key(|m| m.id);
        let inserted = fresh.len();
        if end_reached {
            self.oldest_loaded = true;
        }
        if inserted == 0 {
            self.normalize();
            return WindowDelta::UNCHANGED;
        }
        let entries: Vec<Row> = fresh.into_iter().map(fresh_row).collect();
        self.rows.splice(0..0, entries);
        self.trim(LoadDirection::Older);
        self.normalize();
        // Measured at the old first message, which the trim at the newest
        // end leaves where it is. Only a slice bigger than the whole window
        // could trim it away, and then every row is new.
        let prepended = match (anchor.and_then(|id| self.index_of(id)), rows_in_front) {
            (Some(now), Some(before)) => now.saturating_sub(before),
            _ => self.rows.len(),
        };
        WindowDelta {
            prepended,
            appended: 0,
            structural: true,
        }
    }

    /// Merges a newer slice after the current window. The delta's
    /// `appended` counts rows (see [`WindowDelta`]).
    pub fn append_newer(&mut self, messages: Vec<Message>, end_reached: bool) -> WindowDelta {
        let anchor = self.last_message_id();
        let rows_behind = |window: &HistoryWindow| {
            anchor
                .and_then(|id| window.index_of(id))
                .map(|at| window.rows.len() - 1 - at)
        };
        let rows_behind_before = rows_behind(self);
        let boundary = anchor.unwrap_or(0);
        let mut fresh: Vec<Message> = messages
            .into_iter()
            .filter(|m| m.id > boundary && !self.contains(m.id))
            .collect();
        fresh.sort_by_key(|m| m.id);
        fresh.dedup_by_key(|m| m.id);
        let inserted = fresh.len();
        if end_reached {
            self.newest_loaded = true;
        }
        if inserted == 0 {
            self.normalize();
            return WindowDelta::UNCHANGED;
        }
        for m in fresh {
            self.rows.push(fresh_row(m));
        }
        self.trim(LoadDirection::Newer);
        self.normalize();
        // Measured behind the old last message, which the trim at the oldest
        // end does not move relative to the back.
        let appended = match (rows_behind(self), rows_behind_before) {
            (Some(now), Some(before)) => now.saturating_sub(before),
            _ => self.rows.len(),
        };
        WindowDelta {
            prepended: 0,
            appended,
            structural: true,
        }
    }

    /// Inserts a message at its place in id order, scanning from the tail
    /// (messages almost always arrive newest-last). Rows before the
    /// insertion point that are separators belong to the previous block.
    ///
    /// A message whose id is already in the window replaces that row rather
    /// than standing beside it: one id, one row, or every lookup by id finds
    /// only the first copy and the other can never be updated or removed.
    fn insert_in_order(&mut self, message: Message) {
        let mut at = self.rows.len();
        while at > 0 {
            if let Some(id) = self.rows[at - 1].message_id() {
                if id == message.id {
                    self.rows[at - 1] = fresh_row(message);
                    return;
                }
                if id < message.id {
                    break;
                }
            }
            at -= 1;
        }
        self.rows.insert(at, fresh_row(message));
    }

    /// Inserts one live message. Caller must ensure `newest_loaded` — live
    /// messages are discarded otherwise.
    pub fn push_live(&mut self, message: Message) -> bool {
        if !self.newest_loaded || self.contains(message.id) {
            return false;
        }
        self.insert_in_order(message);
        self.trim(LoadDirection::Newer);
        self.normalize();
        true
    }

    /// Server-confirmed deletion. Returns whether any row went.
    ///
    /// Removing a message can take its date separator and the unread divider
    /// with it, so no list of positions describes the new layout: a caller
    /// that sees `true` re-reads [`rows`](Self::rows), as after any
    /// structural change.
    pub fn remove_messages(&mut self, ids: &[MessageId]) -> bool {
        let before = self.rows.len();
        self.rows
            .retain(|r| !r.message_id().is_some_and(|id| ids.contains(&id)));
        if self.rows.len() == before {
            return false;
        }
        self.normalize();
        true
    }

    /// Replaces a provisional message id after send success/failure.
    ///
    /// The server's copy may already be in the window — a page fetched while
    /// the send was finishing carries it under its new id — and then it is
    /// that row which takes the message, so the provisional row simply goes.
    pub fn replace_message(&mut self, old_id: MessageId, message: Message) -> bool {
        let Some(at) = self.index_of(old_id) else {
            return false;
        };
        // Id changes may require repositioning; remove + reinsert in order.
        self.rows.remove(at);
        self.insert_in_order(message);
        self.normalize();
        true
    }

    /// Applies edited content/metadata in place.
    ///
    /// The grouping is recomputed, because a content change can change what
    /// it depends on: a self-destructing photo that expires becomes
    /// `messageExpiredPhoto`, a service message, which no longer attaches to
    /// its neighbours.
    pub fn update_message(&mut self, message: Message) -> bool {
        let Some(at) = self.index_of(message.id) else {
            return false;
        };
        if let Row::Message(entry) = &mut self.rows[at] {
            entry.message = message;
        }
        self.normalize();
        true
    }

    /// Window-cap trimming: drop rows at the edge opposite the load
    /// direction and clear that edge's "fully loaded" flag.
    fn trim(&mut self, direction: LoadDirection) {
        let overflow = self.message_count().saturating_sub(MAX_WINDOW);
        if overflow == 0 {
            return;
        }
        match direction {
            LoadDirection::Older => {
                // Trim newest end.
                let mut dropped = 0;
                while dropped < overflow {
                    match self.rows.pop() {
                        Some(row) => {
                            if row.message().is_some() {
                                dropped += 1;
                            }
                        }
                        None => break,
                    }
                }
                self.newest_loaded = false;
            }
            LoadDirection::Newer => {
                let mut dropped = 0;
                let mut cut = 0;
                for (i, row) in self.rows.iter().enumerate() {
                    if dropped == overflow {
                        cut = i;
                        break;
                    }
                    if row.message().is_some() {
                        dropped += 1;
                    }
                    cut = i + 1;
                }
                self.rows.drain(0..cut);
                self.oldest_loaded = false;
            }
        }
    }

    /// Re-establishes separators, divider and attach-flag invariants.
    /// O(window); the window is ≤ ~200 rows, so a full pass per mutation is
    /// cheap and eliminates a whole class of incremental-maintenance bugs.
    fn normalize(&mut self) {
        // 1. Keep only message rows and (position-preserved) the divider.
        let mut divider_after: Option<MessageId> = None;
        {
            let mut last_msg: Option<MessageId> = None;
            for row in &self.rows {
                match row {
                    Row::Message(e) => last_msg = Some(e.message.id),
                    Row::UnreadDivider => divider_after = Some(last_msg.unwrap_or(0)),
                    Row::DateSeparator(_) => {}
                }
            }
        }
        let messages: Vec<MessageEntry> = self
            .rows
            .drain(..)
            .filter_map(|r| match r {
                Row::Message(e) => Some(e),
                _ => None,
            })
            .collect();

        // 2. Rebuild with date separators + attach flags. A date separator
        // ends a sender group: two messages a minute apart across midnight
        // are two groups, so the first message of the new day names its
        // sender instead of reading as a continuation of a group the
        // separator has already interrupted.
        let mut entries: Vec<MessageEntry> = messages;
        let len = entries.len();
        let attached =
            |a: &Message, b: &Message| are_together(a, b) && local_day(a.date) == local_day(b.date);
        for i in 0..len {
            let attach_prev = i > 0 && attached(&entries[i - 1].message, &entries[i].message);
            let attach_next = i + 1 < len && attached(&entries[i].message, &entries[i + 1].message);
            entries[i].is_first = !attach_prev;
            entries[i].is_last = !attach_next;
        }
        let mut rebuilt: Vec<Row> = Vec::with_capacity(len + 8);
        let mut previous_day: Option<i64> = None;
        for entry in entries {
            let day = local_day(entry.message.date);
            if previous_day != Some(day) {
                rebuilt.push(Row::DateSeparator(day));
                previous_day = Some(day);
            }
            if divider_after == Some(0) {
                // Divider preceded the first message; keep it after that
                // message's date separator.
                rebuilt.push(Row::UnreadDivider);
                divider_after = None;
            }
            let id = entry.message.id;
            rebuilt.push(Row::Message(entry));
            if divider_after == Some(id) {
                rebuilt.push(Row::UnreadDivider);
                divider_after = None;
            }
        }

        // 3. Divider must never trail.
        while matches!(
            rebuilt.last(),
            Some(Row::UnreadDivider) | Some(Row::DateSeparator(_))
        ) {
            rebuilt.pop();
        }
        self.rows = rebuilt;
    }
}

/// The core grouping rule: same sender, both plain messages
/// (service rows always break groups), sent within 900 s, same direction.
fn are_together(a: &Message, b: &Message) -> bool {
    if a.is_service || b.is_service {
        return false;
    }
    if a.is_outgoing != b.is_outgoing {
        return false;
    }
    let same_sender = match (a.sender_user_id, b.sender_user_id) {
        (Some(x), Some(y)) => x == y,
        _ => match (a.sender_chat_id, b.sender_chat_id) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    };
    same_sender && (b.date - a.date).abs() < ATTACH_WINDOW_SECS
}

/// True when a failed-send row should offer the retry action.
pub fn is_failed(message: &Message) -> bool {
    matches!(message.sending_state, SendingState::Failed { .. })
}

/// What a message arriving live in the open conversation does to the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveArrival {
    /// Insert it; `follow` scrolls the view down to it.
    Insert { follow: bool },
    /// The window stops short of the present and this client has just sent
    /// the message: load the newest page so the user can see what they
    /// sent. Focus stays where it is unless it was in the history, whose
    /// rows the new page replaces.
    JumpToPresent,
    /// The window stops short of the present: count it as new below.
    CountBelow,
}

/// Decides [`LiveArrival`] for `message`.
///
/// Only a message this client is sending follows the user to the present.
/// Such a message arrives `Pending`; one this account sent from another
/// device arrives already `Sent`, with `is_outgoing` set all the same, and is
/// news like anybody else's — following it would throw a reader of old
/// history to the bottom whenever they write from their phone.
pub fn live_arrival(message: &Message, newest_loaded: bool, at_bottom: bool) -> LiveArrival {
    let sent_here = message.is_outgoing && message.sending_state == SendingState::Pending;
    if !newest_loaded {
        return if sent_here {
            LiveArrival::JumpToPresent
        } else {
            LiveArrival::CountBelow
        };
    }
    LiveArrival::Insert {
        follow: sent_here || at_bottom,
    }
}

/// Where one history row lies, in the list's coordinates, for
/// [`visible_message_row`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowExtent {
    pub top: f64,
    pub height: f64,
    pub is_message: bool,
}

/// The message row a move into the history from beside it lands on
/// (`Shift+Tab` from the composer's buttons, `Page Up` and `Page Down` in
/// the message box): the first (`first`) or last message row wholly inside
/// the viewport `top..bottom`.
///
/// When none fits — the message on screen is taller than the pane, or only
/// parts of two show — the message row showing most of itself, the earlier
/// of two equals for `first` and the later otherwise, so focus stays on what
/// is on screen. `None` when no message row is on screen at all.
pub fn visible_message_row(
    rows: &[RowExtent],
    top: f64,
    bottom: f64,
    first: bool,
) -> Option<usize> {
    // A row is "inside" to within a pixel of rounding.
    const SLACK: f64 = 1.0;
    let messages = || rows.iter().enumerate().filter(|(_, row)| row.is_message);
    let mut whole = messages()
        .filter(|(_, row)| row.top >= top - SLACK && row.top + row.height <= bottom + SLACK)
        .map(|(index, _)| index);
    let fitting = if first {
        whole.next()
    } else {
        whole.next_back()
    };
    fitting.or_else(|| {
        let shown = |row: &RowExtent| bottom.min(row.top + row.height) - top.max(row.top);
        messages()
            .map(|(index, row)| (index, shown(row)))
            .filter(|(_, shown)| *shown > 0.0)
            // Of two equal shares the earlier is kept for `first`, the later
            // otherwise.
            .fold(None::<(usize, f64)>, |best, (index, shown)| match best {
                Some((_, most)) if shown < most || (first && shown == most) => best,
                _ => Some((index, shown)),
            })
            .map(|(index, _)| index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // Noon UTC keeps local_day stable across ±14 h time zones in tests.
    use crate::localtime::midday_of as noon;
    use crate::types::test_message as msg;

    #[test]
    fn date_separator_between_days() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![msg(1, noon(1), 5, false), msg(2, noon(2), 5, false)],
            0,
            true,
            true,
        );
        let seps = w
            .rows()
            .iter()
            .filter(|r| matches!(r, Row::DateSeparator(_)))
            .count();
        assert_eq!(seps, 2);
        assert!(matches!(w.rows()[0], Row::DateSeparator(_)));
    }

    #[test]
    fn attach_flags_follow_900s_rule() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![
                msg(1, noon(1), 5, false),
                msg(2, noon(1) + 100, 5, false),
                msg(3, noon(1) + 2000, 5, false), // > 900 s gap → new group
            ],
            0,
            true,
            true,
        );
        let entries: Vec<&MessageEntry> = w
            .rows()
            .iter()
            .filter_map(|r| match r {
                Row::Message(e) => Some(e),
                _ => None,
            })
            .collect();
        assert!(entries[0].is_first && !entries[0].is_last);
        assert!(!entries[1].is_first && entries[1].is_last);
        assert!(entries[2].is_first && entries[2].is_last);
    }

    /// Which messages start a group decides which ones say their sender's
    /// name. A group holds one sender's messages less than 900 s apart:
    /// 899 s keeps it, 900 s starts a new one, and so does another sender
    /// however soon. A chat posting as itself is a sender too.
    #[test]
    fn a_group_ends_at_900_seconds_or_another_sender() {
        let as_chat = |id, date, chat_id| Message {
            sender_user_id: None,
            sender_chat_id: Some(chat_id),
            ..msg(id, date, 0, false)
        };
        let starts = |messages: Vec<Message>| -> Vec<bool> {
            let mut w = HistoryWindow::new();
            w.reset_initial(messages, 0, true, true);
            w.rows()
                .iter()
                .filter_map(|row| match row {
                    Row::Message(entry) => Some(entry.is_first),
                    _ => None,
                })
                .collect()
        };
        let t = noon(1);
        assert_eq!(
            starts(vec![
                msg(1, t, 5, false),
                msg(2, t + 899, 5, false),
                msg(3, t + 899 + 900, 5, false),
                msg(4, t + 899 + 901, 6, false),
            ]),
            [true, false, true, true]
        );
        assert_eq!(
            starts(vec![
                as_chat(1, t, -100),
                as_chat(2, t + 10, -100),
                as_chat(3, t + 20, -200),
            ]),
            [true, false, true]
        );
    }

    #[test]
    fn unread_divider_before_oldest_incoming_unread() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![
                msg(10, noon(1), 5, false),
                msg(20, noon(1) + 10, 5, false), // first unread
                msg(30, noon(1) + 20, 5, false),
            ],
            10,
            true,
            true,
        );
        let di = w
            .rows()
            .iter()
            .position(|r| *r == Row::UnreadDivider)
            .unwrap();
        assert_eq!(w.rows()[di + 1].message_id(), Some(20));
        assert_eq!(w.first_unread_index(), Some(di + 1));
    }

    #[test]
    fn all_outgoing_unread_no_divider() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![
                msg(10, noon(1), 5, false),
                msg(20, noon(1) + 10, 9, true),
                msg(30, noon(1) + 20, 9, true),
            ],
            10,
            true,
            true,
        );
        assert!(w.rows().iter().all(|r| *r != Row::UnreadDivider));
    }

    #[test]
    fn divider_removed_when_trailing() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![msg(10, noon(1), 5, false), msg(20, noon(1) + 10, 5, false)],
            10,
            true,
            true,
        );
        assert!(w.rows().contains(&Row::UnreadDivider));
        w.remove_messages(&[20]);
        assert!(w.rows().iter().all(|r| *r != Row::UnreadDivider));
    }

    #[test]
    fn prepend_dedups_and_orders() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(50, noon(2), 5, false)], 0, false, true);
        let delta = w.prepend_older(
            vec![
                msg(30, noon(1), 5, false),
                msg(50, noon(2), 5, false),
                msg(40, noon(1) + 60, 5, false),
            ],
            false,
        );
        assert!(delta.structural);
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(ids, vec![30, 40, 50]);
        // duplicate 50 was dropped
        assert_eq!(w.message_count(), 3);
    }

    /// A page of older messages adds only what is older than the window, a
    /// page of newer ones only what is newer: a stray message from the
    /// other end would be placed out of order.
    #[test]
    fn each_page_adds_only_its_own_side_of_the_window() {
        let mut w = HistoryWindow::new();
        assert!(w.is_empty());
        w.reset_initial(vec![msg(50, noon(2), 5, false)], 0, false, false);
        assert!(!w.is_empty());
        w.prepend_older(vec![msg(60, noon(2) + 60, 5, false)], false);
        w.append_newer(vec![msg(40, noon(1), 5, false)], false);
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(ids, [50]);
        assert_eq!(w.get_message(50).map(|m| m.id), Some(50));
        assert!(w.get_message(60).is_none());
    }

    /// A live message older than the newest one shown, which reaches the
    /// client late, takes its place by id rather than the end.
    #[test]
    fn a_late_live_message_takes_its_place_by_id() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![msg(10, noon(1), 5, false), msg(30, noon(1) + 20, 5, false)],
            0,
            true,
            true,
        );
        assert!(w.push_live(msg(20, noon(1) + 10, 5, false)));
        assert!(w.push_live(msg(5, noon(1) - 10, 5, false)));
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(ids, [5, 10, 20, 30]);
    }

    /// The first unread message is the focus target even when a date
    /// separator stands between it and the divider.
    #[test]
    fn the_first_unread_message_is_found_past_a_date_separator() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![msg(10, noon(1), 5, false), msg(20, noon(2), 5, false)],
            10,
            true,
            true,
        );
        let first = w.first_unread_index().expect("an unread message");
        assert_eq!(w.rows()[first].message_id(), Some(20));
    }

    #[test]
    fn only_a_failed_send_offers_retry() {
        let mut failed = msg(10, noon(1), 9, true);
        failed.sending_state = SendingState::Failed {
            error: String::new(),
            can_retry: true,
        };
        assert!(is_failed(&failed));
        assert!(!is_failed(&msg(11, noon(1), 9, true)));
    }

    #[test]
    fn empty_prepend_marks_end() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(50, noon(2), 5, false)], 0, false, true);
        let delta = w.prepend_older(vec![], true);
        assert!(w.oldest_loaded());
        assert_eq!(delta.prepended, 0);
    }

    #[test]
    fn window_cap_trims_far_end() {
        let mut w = HistoryWindow::new();
        let initial: Vec<Message> = (1000..1200)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        w.reset_initial(initial, 0, false, true);
        assert_eq!(w.message_count(), 200);
        assert!(w.newest_loaded());
        let older: Vec<Message> = (900..950)
            .map(|i| msg(i, noon(3) + i - 500, 5, false))
            .collect();
        let delta = w.prepend_older(older, false);
        assert_eq!(w.message_count(), 200);
        // Newest end trimmed → flag cleared.
        assert!(!w.newest_loaded());
        assert_eq!(w.first_message_id(), Some(900));
        // Fifty rows went in front even though the length did not change.
        assert_eq!(delta.prepended, 50);
        assert!(delta.structural);
    }

    /// The cap holds from the first slice on, not only once something is
    /// loaded on top of it: the oldest end goes, and with it the claim that
    /// the oldest message is loaded.
    #[test]
    fn an_initial_slice_over_the_cap_is_trimmed_at_its_oldest_end() {
        let mut w = HistoryWindow::new();
        let slice: Vec<Message> = (1000..1250)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        w.reset_initial(slice, 0, true, true);
        assert_eq!(w.message_count(), MAX_WINDOW);
        assert_eq!(w.first_message_id(), Some(1050));
        assert_eq!(w.last_message_id(), Some(1249));
        assert!(
            !w.oldest_loaded(),
            "fifty older messages are no longer shown"
        );
        assert!(w.newest_loaded(), "the present is still in the window");
        assert!(matches!(w.rows()[0], Row::DateSeparator(_)));

        // The divider stays with its first unread message when that is kept…
        let slice: Vec<Message> = (1000..1250)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        w.reset_initial(slice, 1100, false, true);
        let divider = w
            .rows()
            .iter()
            .position(|r| *r == Row::UnreadDivider)
            .expect("the divider is kept");
        assert_eq!(w.rows()[divider + 1].message_id(), Some(1101));

        // …and goes with it when that message is trimmed away.
        let slice: Vec<Message> = (1000..1250)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        w.reset_initial(slice, 1010, false, true);
        assert!(w.rows().iter().all(|r| *r != Row::UnreadDivider));
    }

    #[test]
    fn a_capped_newer_page_still_reports_what_it_appended() {
        let mut w = HistoryWindow::new();
        let initial: Vec<Message> = (1000..1200)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        w.reset_initial(initial, 0, true, false);
        let newer: Vec<Message> = (1200..1250)
            .map(|i| msg(i, noon(3) + i, 5, false))
            .collect();
        let delta = w.append_newer(newer, false);
        assert_eq!(w.message_count(), 200);
        assert!(!w.oldest_loaded());
        assert_eq!(delta.appended, 50);

        // Into an empty window, everything is new.
        let mut empty = HistoryWindow::new();
        let delta = empty.append_newer(vec![msg(1, noon(1), 5, false)], true);
        assert_eq!(delta.appended, empty.rows().len());
    }

    #[test]
    fn live_message_only_when_newest_loaded() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(10, noon(1), 5, false)], 0, true, false);
        assert!(!w.push_live(msg(20, noon(1) + 5, 5, false)));
        // The reader reaches the present: an empty page of newer messages.
        w.append_newer(Vec::new(), true);
        assert!(w.push_live(msg(20, noon(1) + 5, 5, false)));
        assert_eq!(w.last_message_id(), Some(20));
        // Duplicate rejected.
        assert!(!w.push_live(msg(20, noon(1) + 5, 5, false)));
    }

    /// TDLib's ids: a server message's is its server id shifted past the
    /// type bits, and a yet-unsent one is the next free id after the newest
    /// server message TDLib knows (`MessageId::get_next_message_id`).
    fn server(id: MessageId) -> MessageId {
        id << 20
    }

    #[test]
    fn replace_provisional_id() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(server(10), noon(1), 5, false)], 0, true, true);
        let mut pending = msg(server(10) + 1, noon(1) + 5, 9, true);
        pending.sending_state = SendingState::Pending;
        w.push_live(pending);
        let confirmed = msg(server(11), noon(1) + 5, 9, true);
        assert!(w.replace_message(server(10) + 1, confirmed));
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(ids, vec![server(10), server(11)]);
    }

    /// A newer page fetched while a send was finishing can bring the server's
    /// copy in under its new id before the provisional row is renamed. The
    /// rename must then leave one row, not two with the same id.
    #[test]
    fn a_rename_onto_an_id_already_shown_leaves_one_row() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(server(10), noon(1), 5, false)], 0, true, true);
        let mut pending = msg(server(10) + 1, noon(1) + 5, 9, true);
        pending.sending_state = SendingState::Pending;
        assert!(w.push_live(pending));
        w.append_newer(vec![msg(server(11), noon(1) + 5, 9, true)], true);

        let confirmed = msg(server(11), noon(1) + 5, 9, true);
        assert!(w.replace_message(server(10) + 1, confirmed));
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(ids, vec![server(10), server(11)]);
        assert!(w.remove_messages(&[server(11)]));
        assert!(!w.contains(server(11)), "no second copy is left behind");
    }

    /// A date separator ends a sender group even inside the 900-second
    /// window, so the first message of a new day names its sender.
    #[test]
    fn a_group_does_not_reach_across_midnight() {
        // The first instant, to the minute, of the local day after day 1 —
        // found rather than computed, so it holds in any time zone.
        let mut midnight = noon(1);
        while local_day(midnight) == local_day(noon(1)) {
            midnight += 60;
        }
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![
                msg(1, midnight - 120, 5, false),
                msg(2, midnight + 60, 5, false),
            ],
            0,
            true,
            true,
        );
        let rows: Vec<String> = w
            .rows()
            .iter()
            .map(|r| match r {
                Row::DateSeparator(_) => "date".to_owned(),
                Row::UnreadDivider => "unread".to_owned(),
                Row::Message(e) => format!("{} {} {}", e.message.id, e.is_first, e.is_last),
            })
            .collect();
        assert_eq!(rows, vec!["date", "1 true true", "date", "2 true true"]);
    }

    /// A message still being sent sorts where TDLib sorts it — after what it
    /// was sent under, before anything the server numbers later — so it
    /// neither hides newer server messages nor takes their place.
    #[test]
    fn a_pending_message_at_the_tail_hides_nothing_newer() {
        let mut w = HistoryWindow::new();
        w.reset_initial(vec![msg(server(10), noon(1), 5, false)], 0, true, true);
        let mut pending = msg(server(10) + 1, noon(1) + 5, 9, true);
        pending.sending_state = SendingState::Pending;
        assert!(w.push_live(pending));
        assert!(w.push_live(msg(server(11), noon(1) + 6, 5, false)));
        let delta = w.append_newer(vec![msg(server(12), noon(1) + 7, 5, false)], true);
        assert!(delta.structural);
        let ids: Vec<MessageId> = w.rows().iter().filter_map(Row::message_id).collect();
        assert_eq!(
            ids,
            vec![server(10), server(10) + 1, server(11), server(12)]
        );
    }

    /// An expiring self-destructing photo turns into a service message, which
    /// no longer belongs to its sender's group.
    #[test]
    fn an_update_that_makes_a_service_message_regroups_the_window() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![msg(1, noon(1), 5, false), msg(2, noon(1) + 10, 5, false)],
            0,
            true,
            true,
        );
        let flags = |w: &HistoryWindow| -> Vec<(bool, bool)> {
            w.rows()
                .iter()
                .filter_map(|r| match r {
                    Row::Message(e) => Some((e.is_first, e.is_last)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(flags(&w), vec![(true, false), (false, true)]);
        let mut expired = msg(2, noon(1) + 10, 5, false);
        expired.is_service = true;
        assert!(w.update_message(expired));
        assert_eq!(flags(&w), vec![(true, true), (true, true)]);
    }

    #[test]
    fn remove_reports_a_change_and_merges_separators() {
        let mut w = HistoryWindow::new();
        w.reset_initial(
            vec![
                msg(1, noon(1), 5, false),
                msg(2, noon(2), 5, false),
                msg(3, noon(2) + 9, 5, false),
            ],
            0,
            true,
            true,
        );
        // rows: sep, m1, sep, m2, m3
        assert!(w.remove_messages(&[2, 3]));
        assert!(!w.remove_messages(&[2, 3]), "nothing left to remove");
        // Day-2 separator must be gone.
        let seps = w
            .rows()
            .iter()
            .filter(|r| matches!(r, Row::DateSeparator(_)))
            .count();
        assert_eq!(seps, 1);
        assert_eq!(w.message_count(), 1);
    }

    fn pending(mut message: Message) -> Message {
        message.sending_state = SendingState::Pending;
        message
    }

    /// The account's own message from another device is not a send from
    /// this screen: it must not pull a reader of old history to the bottom,
    /// nor scroll a reader who is not at the bottom.
    #[test]
    fn only_a_message_sent_here_follows_the_user_to_the_present() {
        let from_phone = msg(10, noon(1), 5, true);
        let sent_here = pending(msg(11, noon(1), 5, true));
        let theirs = msg(12, noon(1), 6, false);

        assert_eq!(
            live_arrival(&from_phone, false, false),
            LiveArrival::CountBelow
        );
        assert_eq!(
            live_arrival(&sent_here, false, false),
            LiveArrival::JumpToPresent
        );
        assert_eq!(live_arrival(&theirs, false, true), LiveArrival::CountBelow);

        assert_eq!(
            live_arrival(&from_phone, true, false),
            LiveArrival::Insert { follow: false }
        );
        assert_eq!(
            live_arrival(&sent_here, true, false),
            LiveArrival::Insert { follow: true }
        );
        assert_eq!(
            live_arrival(&theirs, true, true),
            LiveArrival::Insert { follow: true }
        );
    }

    /// Coming back into the history lands on the reader's own row, and
    /// without one on the row opening the chat chose — never on the oldest
    /// row of the window, which is what the list itself offers.
    #[test]
    fn focus_returns_to_the_readers_row_or_to_where_opening_put_it() {
        let mut w = HistoryWindow::new();
        let messages = vec![
            msg(1, noon(1), 5, false),
            msg(2, noon(1) + 10, 6, false),
            msg(3, noon(1) + 20, 5, false),
        ];
        w.reset_initial(messages.clone(), 0, true, true);
        // rows: sep, m1, m2, m3
        assert_eq!(w.return_index(Some(2)), Some(2));
        assert_eq!(w.return_index(None), Some(3), "the newest row");
        assert_eq!(w.return_index(Some(99)), Some(3), "a row that has gone");

        // Read up to 1: the first unread message is where opening put focus.
        w.reset_initial(messages, 1, true, true);
        // rows: sep, m1, divider, m2, m3
        assert_eq!(w.return_index(None), Some(3));
        assert_eq!(HistoryWindow::new().return_index(Some(1)), None);
    }

    fn extent(top: f64, height: f64) -> RowExtent {
        RowExtent {
            top,
            height,
            is_message: true,
        }
    }

    #[test]
    fn the_row_beside_the_composer_is_a_whole_visible_message() {
        let separator = RowExtent {
            top: 0.0,
            height: 20.0,
            is_message: false,
        };
        let rows = [
            separator,
            extent(20.0, 50.0),
            extent(70.0, 50.0),
            extent(120.0, 50.0),
        ];
        // Viewport 10..130: rows 1 and 2 fit, row 3 only partly.
        assert_eq!(visible_message_row(&rows, 10.0, 130.0, true), Some(1));
        assert_eq!(visible_message_row(&rows, 10.0, 130.0, false), Some(2));
    }

    /// A message taller than the pane fits nowhere; it is still the one on
    /// screen, and focus belongs on it rather than on the first row loaded.
    #[test]
    fn a_message_taller_than_the_pane_is_still_the_one_on_screen() {
        let rows = [
            extent(0.0, 50.0),
            extent(50.0, 1000.0),
            extent(1050.0, 50.0),
        ];
        assert_eq!(visible_message_row(&rows, 300.0, 700.0, false), Some(1));
        assert_eq!(visible_message_row(&rows, 300.0, 700.0, true), Some(1));
        // Parts of two: the one showing more of itself.
        assert_eq!(visible_message_row(&rows, 900.0, 1080.0, false), Some(1));
        assert_eq!(visible_message_row(&rows, 1020.0, 1090.0, true), Some(2));
        // Nothing allocated on screen.
        assert_eq!(visible_message_row(&rows, 5000.0, 5400.0, false), None);
    }

    /// A row within a pixel of the viewport counts as wholly inside it; of
    /// two equal shares, `first` keeps the earlier and the other the later;
    /// a row that only touches the edge is not on screen.
    #[test]
    fn rounding_and_ties_decide_the_visible_row_the_same_way_every_time() {
        let rows = [extent(9.5, 50.0), extent(59.5, 71.0)];
        assert_eq!(visible_message_row(&rows, 10.0, 130.0, true), Some(0));
        assert_eq!(visible_message_row(&rows, 10.0, 130.0, false), Some(1));
        let halves = [extent(0.0, 100.0), extent(100.0, 100.0)];
        assert_eq!(visible_message_row(&halves, 50.0, 150.0, true), Some(0));
        assert_eq!(visible_message_row(&halves, 50.0, 150.0, false), Some(1));
        assert_eq!(
            visible_message_row(&[extent(0.0, 100.0)], 100.0, 200.0, true),
            None
        );
    }
}
