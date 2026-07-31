//! Semantic invalidation events (ADR-2): recoverable, id-carrying, never raw
//! TDLib payloads. Consumers re-read the `Store`; a controller that
//! (re)subscribes performs a snapshot rebuild first, then applies events, so
//! gaps cannot occur (subscribe-then-snapshot ordering).

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

use crate::types::{ChatId, ChatListKey, MessageId};

#[derive(Debug, Clone, PartialEq)]
pub enum ChatListChangeKind {
    /// Position changed (or chat newly entered the list).
    Moved,
    /// Chat left the list (order 0).
    Removed,
    /// Row content changed without reordering (title, unread, mute, draft…).
    Updated,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HistoryChange {
    /// New message appended live.
    NewMessage(MessageId),
    /// Provisional message replaced after the server accepted it.
    SendSucceeded {
        old_id: MessageId,
        new_id: MessageId,
    },
    /// Send failed; the message stays with `new_id` in failed state.
    SendFailed {
        old_id: MessageId,
        new_id: MessageId,
        error: String,
        can_retry: bool,
    },
    /// Server-confirmed deletion (`from_cache == false` only — cache
    /// evictions never reach the UI, per subsystem-message-operations.md).
    Deleted(Vec<MessageId>),
    /// Content or metadata edited.
    Edited(MessageId),
    /// Inbox/outbox read watermark moved (row read-state re-render).
    ReadStateChanged,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SemanticEvent {
    ChatListChanged {
        list: ChatListKey,
        chat_id: ChatId,
        kind: ChatListChangeKind,
    },
    HistoryChanged {
        chat_id: ChatId,
        change: HistoryChange,
    },
    /// A chat object changed in a way that affects open-chat headers
    /// (title, draft from another device…).
    ChatUpdated { chat_id: ChatId },
}

impl SemanticEvent {
    pub fn chat_id(&self) -> ChatId {
        match self {
            SemanticEvent::ChatListChanged { chat_id, .. }
            | SemanticEvent::HistoryChanged { chat_id, .. }
            | SemanticEvent::ChatUpdated { chat_id } => *chat_id,
        }
    }
}

/// Server-side subscription filter, evaluated in the reducer before send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    /// Chat-list surface: all `ChatListChanged` + `ChatUpdated`.
    ChatList,
    /// One open chat: its `HistoryChanged` + `ChatUpdated`.
    Chat(ChatId),
    /// Everything (tests, logging).
    All,
}

impl EventFilter {
    fn matches(&self, event: &SemanticEvent) -> bool {
        match self {
            EventFilter::All => true,
            EventFilter::ChatList => matches!(
                event,
                SemanticEvent::ChatListChanged { .. } | SemanticEvent::ChatUpdated { .. }
            ),
            EventFilter::Chat(id) => {
                event.chat_id() == *id
                    && matches!(
                        event,
                        SemanticEvent::HistoryChanged { .. } | SemanticEvent::ChatUpdated { .. }
                    )
            }
        }
    }
}

struct Subscriber {
    filter: EventFilter,
    tx: mpsc::UnboundedSender<SemanticEvent>,
}

/// Registry of live subscriptions. Dropping a receiver unsubscribes
/// (senders with closed peers are pruned on publish).
#[derive(Default, Clone)]
pub struct EventHub {
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
}

impl EventHub {
    pub fn subscribe(&self, filter: EventFilter) -> mpsc::UnboundedReceiver<SemanticEvent> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.subscribers
            .lock()
            .expect("subscribers lock")
            .push(Subscriber { filter, tx });
        rx
    }

    pub fn publish(&self, event: SemanticEvent) {
        let mut subs = self.subscribers.lock().expect("subscribers lock");
        subs.retain(|s| {
            if s.filter.matches(&event) {
                s.tx.send(event.clone()).is_ok()
            } else {
                !s.tx.is_closed()
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_routing() {
        let hub = EventHub::default();
        let mut list_rx = hub.subscribe(EventFilter::ChatList);
        let mut chat_rx = hub.subscribe(EventFilter::Chat(7));

        hub.publish(SemanticEvent::HistoryChanged {
            chat_id: 7,
            change: HistoryChange::NewMessage(1),
        });
        hub.publish(SemanticEvent::HistoryChanged {
            chat_id: 8,
            change: HistoryChange::NewMessage(2),
        });
        hub.publish(SemanticEvent::ChatListChanged {
            list: ChatListKey::Main,
            chat_id: 8,
            kind: ChatListChangeKind::Moved,
        });

        assert!(matches!(
            chat_rx.try_recv().unwrap(),
            SemanticEvent::HistoryChanged { chat_id: 7, .. }
        ));
        assert!(chat_rx.try_recv().is_err());
        assert!(matches!(
            list_rx.try_recv().unwrap(),
            SemanticEvent::ChatListChanged { chat_id: 8, .. }
        ));
    }

    #[test]
    fn dropped_receiver_unsubscribes() {
        let hub = EventHub::default();
        let rx = hub.subscribe(EventFilter::All);
        drop(rx);
        hub.publish(SemanticEvent::ChatUpdated { chat_id: 1 });
        assert!(hub.subscribers.lock().unwrap().is_empty());
    }
}
