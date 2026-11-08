//! Multi-message selection state.
//!
//! Selection is a client-side mode (`interaction-invariants.md §9`): it is
//! entered explicitly, every row becomes checkable, and it must survive
//! history mutations — after a splice the view re-reads this set instead of
//! trusting widget state, so visual selection and the model cannot diverge.

use std::collections::HashSet;

use crate::types::MessageId;

#[derive(Debug, Default)]
pub struct Selection {
    active: bool,
    ids: HashSet<MessageId>,
}

impl Selection {
    /// True while the list shows check boxes.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Whether this message is checked. Says nothing about the mode: see
    /// [`Selection::is_active`].
    pub fn contains(&self, id: MessageId) -> bool {
        self.ids.contains(&id)
    }

    /// How many messages are checked, whether or not the mode is active.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether no message is checked. The mode may still be active — it is
    /// left with Escape, not by unchecking the last message — so "selecting,
    /// with something selected" is `is_active() && !is_empty()`.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Selected ids, oldest first — the order forwarding and copying expect.
    ///
    /// Ascending id is chronological, messages still being sent included:
    /// TDLib gives a yet-unsent message the next id after the newest server
    /// message it knows, so it sorts after what it was sent under.
    pub fn ids(&self) -> Vec<MessageId> {
        let mut ids: Vec<MessageId> = self.ids.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Enters selection mode. Returns whether the mode changed.
    pub fn activate(&mut self) -> bool {
        !std::mem::replace(&mut self.active, true)
    }

    /// Toggles one message, entering selection mode if needed. Returns the
    /// new state of that message.
    pub fn toggle(&mut self, id: MessageId) -> bool {
        self.active = true;
        if self.ids.remove(&id) {
            false
        } else {
            self.ids.insert(id);
            true
        }
    }

    /// Leaves selection mode. Returns whether anything changed.
    pub fn clear(&mut self) -> bool {
        let changed = self.active || !self.ids.is_empty();
        self.active = false;
        self.ids.clear();
        changed
    }

    /// Drops the ids of deleted messages (server-confirmed deletions).
    /// Returns whether the set shrank.
    pub fn remove_deleted(&mut self, deleted: &[MessageId]) -> bool {
        let before = self.ids.len();
        for id in deleted {
            self.ids.remove(id);
        }
        self.ids.len() != before
    }

    /// Follows a message through a successful send (yet-unsent id → server
    /// id), so a selection made while sending stays on the same message.
    /// Both ids name that one message, so if the new one is somehow selected
    /// already the two entries are one.
    pub fn rename(&mut self, old_id: MessageId, new_id: MessageId) {
        if self.ids.remove(&old_id) {
            self.ids.insert(new_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_activates_and_returns_new_state() {
        let mut selection = Selection::default();
        assert!(!selection.is_active());
        assert!(selection.toggle(5));
        assert!(selection.is_active());
        assert!(selection.contains(5));
        assert!(!selection.toggle(5));
        assert!(!selection.contains(5));
        // Emptying the set does not leave the mode — Escape does.
        assert!(selection.is_active());
    }

    #[test]
    fn ids_are_ordered_oldest_first() {
        let mut selection = Selection::default();
        for id in [30, 10, 20] {
            selection.toggle(id);
        }
        assert_eq!(selection.ids(), vec![10, 20, 30]);
        assert_eq!(selection.len(), 3);
    }

    #[test]
    fn deleted_messages_leave_the_selection() {
        let mut selection = Selection::default();
        selection.toggle(1);
        selection.toggle(2);
        assert!(selection.remove_deleted(&[2, 99]));
        assert_eq!(selection.ids(), vec![1]);
        assert!(!selection.remove_deleted(&[99]));
    }

    /// TDLib's ids: a server message's is its server id shifted past the
    /// type bits, and a yet-unsent one is the next free id after the newest
    /// server message TDLib knows (`MessageId::get_next_message_id`).
    fn server(id: MessageId) -> MessageId {
        id << 20
    }

    #[test]
    fn selection_follows_a_message_through_sending() {
        let mut selection = Selection::default();
        let pending = server(41) + 1;
        selection.toggle(pending);
        selection.rename(pending, server(42));
        assert_eq!(selection.ids(), vec![server(42)]);
    }

    /// A message still being sent is the newest, and comes out last.
    #[test]
    fn a_message_being_sent_is_ordered_after_what_it_was_sent_under() {
        let mut selection = Selection::default();
        for id in [server(41) + 9, server(40), server(41) + 1, server(41)] {
            selection.toggle(id);
        }
        assert_eq!(
            selection.ids(),
            vec![server(40), server(41), server(41) + 1, server(41) + 9]
        );
    }

    #[test]
    fn clear_leaves_the_mode() {
        let mut selection = Selection::default();
        selection.toggle(1);
        assert!(selection.clear());
        assert!(!selection.is_active());
        assert!(selection.is_empty());
        assert!(!selection.clear());
    }
}
