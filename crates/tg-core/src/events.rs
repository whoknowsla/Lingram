//! Semantic invalidation events (ADR-2): recoverable, id-carrying, never raw
//! TDLib payloads. Consumers re-read the `Store`; a controller that
//! (re)subscribes performs a snapshot rebuild first, then applies events, so
//! gaps cannot occur (subscribe-then-snapshot ordering).

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

use crate::types::{
    CallId, ChatId, ChatListKey, FileId, ForumTopicId, GroupCallId, MessageId, NotificationKey,
};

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
    /// The outbox read watermark moved. Only outgoing messages crossing
    /// this boundary can change their rendered "seen" state; inbox progress
    /// belongs to the chat-list/unread model and deliberately emits no
    /// history-row invalidation.
    OutboxReadStateChanged {
        previous: MessageId,
        current: MessageId,
    },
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
    /// Download progress or readiness changed for a file currently observed
    /// by a progressive media surface.
    FileUpdated { file_id: FileId },
    /// A one-to-one call changed state. Consumers re-read it from `Store`.
    CallUpdated { call_id: CallId },
    /// A signaling packet was appended to the bounded store queue.
    CallSignalingData { call_id: CallId, sequence: u64 },
    /// A group call (video chat) changed. The reducer also publishes
    /// `ChatUpdated` for the chat that owns it, so headers and rows refresh
    /// through the path they already use.
    GroupCallUpdated { group_call_id: GroupCallId },
    /// A group call's participant list changed.
    GroupCallParticipantsChanged { group_call_id: GroupCallId },
    /// One TDLib notification was added, replaced, or removed. Consumers
    /// re-read it from `Store`; a removed key intentionally has no value.
    NotificationChanged { key: NotificationKey, removed: bool },
    /// TDLib replaced the active-notification snapshot during startup or
    /// reconnect. Consumers suppress the replay and withdraw only these ids.
    NotificationsSynchronized { removed: Vec<NotificationKey> },
    /// A forum topic of this chat was created, renamed, closed, pinned, read
    /// or removed. Ids only, like every other event here: the topic list
    /// re-reads the store.
    TopicUpdated {
        chat_id: ChatId,
        topic_id: ForumTopicId,
    },
    /// The account's chat folders changed (`updateChatFolders`). Consumers
    /// re-read the list from `Store`.
    ChatFoldersChanged,
}

impl SemanticEvent {
    pub fn chat_id(&self) -> Option<ChatId> {
        match self {
            SemanticEvent::ChatListChanged { chat_id, .. }
            | SemanticEvent::HistoryChanged { chat_id, .. }
            | SemanticEvent::TopicUpdated { chat_id, .. }
            | SemanticEvent::ChatUpdated { chat_id } => Some(*chat_id),
            SemanticEvent::FileUpdated { .. }
            | SemanticEvent::CallUpdated { .. }
            | SemanticEvent::CallSignalingData { .. }
            | SemanticEvent::GroupCallUpdated { .. }
            | SemanticEvent::GroupCallParticipantsChanged { .. }
            | SemanticEvent::NotificationChanged { .. }
            | SemanticEvent::NotificationsSynchronized { .. }
            | SemanticEvent::ChatFoldersChanged => None,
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
    /// A channel discussion: the source post and linked-group thread.
    Chats(ChatId, ChatId),
    /// One TDLib file currently displayed or downloaded.
    File(FileId),
    /// All one-to-one call state and signaling invalidations.
    Calls,
    /// Desktop notification additions, replacements, and removals.
    Notifications,
    /// One forum's topic list.
    Topics(ChatId),
    /// The account's chat folder list.
    ChatFolders,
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
            // A forum's topic list is its own surface: it subscribes to one
            // chat's topics and to nothing else, so a busy account does not
            // wake it for every chat.
            EventFilter::Topics(id) => {
                event.chat_id() == Some(*id)
                    && matches!(
                        event,
                        SemanticEvent::TopicUpdated { .. } | SemanticEvent::ChatUpdated { .. }
                    )
            }
            EventFilter::Chat(id) => {
                event.chat_id() == Some(*id)
                    && matches!(
                        event,
                        SemanticEvent::HistoryChanged { .. } | SemanticEvent::ChatUpdated { .. }
                    )
            }
            EventFilter::Chats(first, second) => {
                matches!(event.chat_id(), Some(id) if id == *first || id == *second)
                    && matches!(
                        event,
                        SemanticEvent::HistoryChanged { .. } | SemanticEvent::ChatUpdated { .. }
                    )
            }
            EventFilter::File(id) => {
                matches!(event, SemanticEvent::FileUpdated { file_id } if file_id == id)
            }
            EventFilter::Calls => matches!(
                event,
                SemanticEvent::CallUpdated { .. }
                    | SemanticEvent::CallSignalingData { .. }
                    | SemanticEvent::GroupCallUpdated { .. }
                    | SemanticEvent::GroupCallParticipantsChanged { .. }
            ),
            EventFilter::Notifications => {
                matches!(
                    event,
                    SemanticEvent::NotificationChanged { .. }
                        | SemanticEvent::NotificationsSynchronized { .. }
                )
            }
            EventFilter::ChatFolders => matches!(event, SemanticEvent::ChatFoldersChanged),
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
        let mut file_rx = hub.subscribe(EventFilter::File(12));
        let mut call_rx = hub.subscribe(EventFilter::Calls);
        let mut notification_rx = hub.subscribe(EventFilter::Notifications);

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
        hub.publish(SemanticEvent::FileUpdated { file_id: 12 });
        hub.publish(SemanticEvent::CallUpdated { call_id: 3 });
        hub.publish(SemanticEvent::NotificationsSynchronized {
            removed: vec![NotificationKey { group_id: 1, id: 2 }],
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
        assert!(matches!(
            file_rx.try_recv().unwrap(),
            SemanticEvent::FileUpdated { file_id: 12 }
        ));
        assert!(matches!(
            call_rx.try_recv().unwrap(),
            SemanticEvent::CallUpdated { call_id: 3 }
        ));
        assert!(matches!(
            notification_rx.try_recv().unwrap(),
            SemanticEvent::NotificationsSynchronized { .. }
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

    #[test]
    fn discussion_filter_routes_source_post_and_linked_group_only() {
        let hub = EventHub::default();
        let mut rx = hub.subscribe(EventFilter::Chats(7, 70));
        for chat_id in [7, 70, 8] {
            hub.publish(SemanticEvent::HistoryChanged {
                chat_id,
                change: HistoryChange::Edited(9),
            });
        }
        assert_eq!(rx.try_recv().unwrap().chat_id(), Some(7));
        assert_eq!(rx.try_recv().unwrap().chat_id(), Some(70));
        assert!(rx.try_recv().is_err());
    }
}
