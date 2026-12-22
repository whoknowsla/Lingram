//! Semantic invalidation events (ADR-2): recoverable, id-carrying, never raw
//! TDLib payloads. Consumers re-read the `Store`; a controller that
//! (re)subscribes performs a snapshot rebuild first, then applies events, so
//! gaps cannot occur (subscribe-then-snapshot ordering).
//!
//! Delivery is lossless and unbounded, and the high-rate streams are
//! coalesced per subscriber: while a
//! [`SemanticEvent::FileUpdated`] for a file — or a
//! [`SemanticEvent::CallSignalingData`] for a call, a
//! [`SemanticEvent::GroupCallParticipantsChanged`] for a group call, or a
//! [`SemanticEvent::UserUpdated`] for a user — is still waiting in a
//! subscriber's queue, another one for the same id is not queued behind it.
//! All four carry nothing but the id and only say "re-read the store", and
//! the one already waiting will. Without that a consumer that falls behind a
//! download's progress ticks, a busy video chat's participant updates, or the
//! status changes of a long contact list, queues every one of them.
//!
//! Nothing else is coalesced, deliberately: a history change carries the
//! change itself (which message was sent, replaced or deleted), and a
//! notification change whether it was a removal, so dropping a later one
//! would lose what it says.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::mpsc;

use crate::types::{
    CallId, ChatId, ChatListKey, FileId, ForumTopicId, GroupCallId, MessageId, NotificationKey,
    UserId,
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
    /// evictions never reach the UI).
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
    ///
    /// Coalesced per subscriber: `sequence` is the first packet since the
    /// subscriber last received one of these for the call, and there may be
    /// more after it. Read them all with `Store::call_signals_after` from
    /// the last sequence handled.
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
    /// reconnect. Consumers suppress the replay and withdraw only `removed`.
    ///
    /// `active` is the snapshot itself, as the reducer wrote it. A consumer
    /// re-reading the store instead would find notifications added after the
    /// snapshot as well — their own `NotificationChanged` still queued behind
    /// this event — and suppress them as replay.
    NotificationsSynchronized {
        removed: Vec<NotificationKey>,
        active: Vec<NotificationKey>,
    },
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
    /// A user's record changed: their name, whether they are a contact, or
    /// their online status (`updateUser`, `updateUserStatus`). Consumers
    /// re-read the user from `Store`.
    UserUpdated { user_id: UserId },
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
            | SemanticEvent::ChatFoldersChanged
            | SemanticEvent::UserUpdated { .. } => None,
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
    /// Every call invalidation: one-to-one call state and signaling, and
    /// group-call (video chat) state and participant changes. A one-to-one
    /// call controller wakes for group-call changes too and ignores them.
    Calls,
    /// Desktop notification additions, replacements, and removals.
    Notifications,
    /// One forum's topic list.
    Topics(ChatId),
    /// The account's chat folder list.
    ChatFolders,
    /// Every user change: the contact list, which shows its people's
    /// status and follows who is a contact.
    Users,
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
            EventFilter::Users => matches!(event, SemanticEvent::UserUpdated { .. }),
        }
    }
}

/// What a coalesced event is keyed by: at most one event per key waits in
/// any one subscriber's queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Coalesced {
    File(FileId),
    CallSignals(CallId),
    GroupCallParticipants(GroupCallId),
    User(UserId),
}

impl Coalesced {
    fn of(event: &SemanticEvent) -> Option<Coalesced> {
        match event {
            SemanticEvent::FileUpdated { file_id } => Some(Coalesced::File(*file_id)),
            SemanticEvent::CallSignalingData { call_id, .. } => {
                Some(Coalesced::CallSignals(*call_id))
            }
            SemanticEvent::GroupCallParticipantsChanged { group_call_id } => {
                Some(Coalesced::GroupCallParticipants(*group_call_id))
            }
            SemanticEvent::UserUpdated { user_id } => Some(Coalesced::User(*user_id)),
            _ => None,
        }
    }
}

/// The coalesced keys sitting in one subscriber's queue. Shared by the hub,
/// which adds a key as it queues the event, and the [`Subscription`], which
/// removes it as the event is taken — under the one lock, so an event is
/// skipped only while one for the same key is still unread.
type Pending = Arc<Mutex<HashSet<Coalesced>>>;

fn lock_pending(pending: &Pending) -> std::sync::MutexGuard<'_, HashSet<Coalesced>> {
    // A set of keys cannot be left half-updated in a way that matters.
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Subscriber {
    filter: EventFilter,
    tx: mpsc::UnboundedSender<SemanticEvent>,
    pending: Pending,
}

/// One subscription's events, in publication order. Dropping it
/// unsubscribes.
///
/// The receiving half of an unbounded channel plus the bookkeeping that
/// coalesces the high-rate events (see the module note): taking an event
/// out is what lets the next one with its key be queued, so it must happen
/// here and nowhere else.
pub struct Subscription {
    rx: mpsc::UnboundedReceiver<SemanticEvent>,
    pending: Pending,
}

impl Subscription {
    /// The next event, or `None` once the hub is gone. Cancel-safe, like
    /// the channel's own `recv`.
    pub async fn recv(&mut self) -> Option<SemanticEvent> {
        let event = self.rx.recv().await?;
        self.taken(&event);
        Some(event)
    }

    /// The next event if one is waiting.
    pub fn try_recv(&mut self) -> Result<SemanticEvent, mpsc::error::TryRecvError> {
        let event = self.rx.try_recv()?;
        self.taken(&event);
        Ok(event)
    }

    /// Releases the event's key before the consumer re-reads the store, so
    /// a write that lands after this is announced again while one that
    /// landed before it is already in what the consumer is about to read.
    fn taken(&self, event: &SemanticEvent) {
        if let Some(key) = Coalesced::of(event) {
            lock_pending(&self.pending).remove(&key);
        }
    }
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription").finish_non_exhaustive()
    }
}

/// Registry of live subscriptions. Dropping a receiver unsubscribes
/// (senders with closed peers are pruned on publish).
#[derive(Default, Clone)]
pub struct EventHub {
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
}

impl EventHub {
    /// Neither method can leave the list half-changed — a push, or a
    /// `retain` whose predicate does not panic — so a poisoned lock is
    /// recovered rather than turned into a panic on the reducer's path,
    /// which would end delivery for every subscriber at once.
    fn subscribers(&self) -> std::sync::MutexGuard<'_, Vec<Subscriber>> {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// How many subscribers would receive the next event.
    #[cfg(test)]
    fn subscriber_count(&self) -> usize {
        self.subscribers().len()
    }

    pub fn subscribe(&self, filter: EventFilter) -> Subscription {
        let (tx, rx) = mpsc::unbounded_channel();
        let pending = Pending::default();
        self.subscribers().push(Subscriber {
            filter,
            tx,
            pending: Arc::clone(&pending),
        });
        Subscription { rx, pending }
    }

    pub fn publish(&self, event: SemanticEvent) {
        let key = Coalesced::of(&event);
        let mut subs = self.subscribers();
        subs.retain(|s| {
            if !s.filter.matches(&event) {
                return !s.tx.is_closed();
            }
            if let Some(key) = key {
                if !lock_pending(&s.pending).insert(key) {
                    // One for this key is still unread; it covers this.
                    return !s.tx.is_closed();
                }
            }
            s.tx.send(event.clone()).is_ok()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A forum's topic list wakes for its own chat's topics and the chat
    /// itself, and for nothing else; the folder list only for folders.
    #[test]
    fn topic_and_folder_lists_take_only_their_own_events() {
        let hub = EventHub::default();
        let mut topics = hub.subscribe(EventFilter::Topics(5));
        let mut folders = hub.subscribe(EventFilter::ChatFolders);
        let mut everything = hub.subscribe(EventFilter::All);
        let published = [
            SemanticEvent::TopicUpdated {
                chat_id: 5,
                topic_id: 1,
            },
            SemanticEvent::ChatUpdated { chat_id: 5 },
            SemanticEvent::TopicUpdated {
                chat_id: 6,
                topic_id: 1,
            },
            SemanticEvent::HistoryChanged {
                chat_id: 5,
                change: HistoryChange::NewMessage(1),
            },
            SemanticEvent::ChatFoldersChanged,
        ];
        for event in published.clone() {
            hub.publish(event);
        }
        let drain =
            |rx: &mut Subscription| std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
        assert_eq!(drain(&mut topics), published[..2]);
        assert_eq!(drain(&mut folders), [SemanticEvent::ChatFoldersChanged]);
        assert_eq!(drain(&mut everything), published);
    }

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
            active: vec![NotificationKey { group_id: 1, id: 3 }],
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

    /// A consumer that falls behind a download's progress ticks holds one
    /// of them, not every one; taking it lets the next one through.
    #[test]
    fn repeated_file_and_signaling_events_wait_once_per_subscriber() {
        let hub = EventHub::default();
        let mut file_rx = hub.subscribe(EventFilter::File(12));
        let mut call_rx = hub.subscribe(EventFilter::Calls);
        for sequence in 1..=100 {
            hub.publish(SemanticEvent::FileUpdated { file_id: 12 });
            hub.publish(SemanticEvent::CallSignalingData {
                call_id: 3,
                sequence,
            });
        }
        assert_eq!(
            file_rx.try_recv().unwrap(),
            SemanticEvent::FileUpdated { file_id: 12 }
        );
        assert!(file_rx.try_recv().is_err(), "a duplicate was queued");
        assert_eq!(
            call_rx.try_recv().unwrap(),
            SemanticEvent::CallSignalingData {
                call_id: 3,
                sequence: 1
            }
        );
        assert!(call_rx.try_recv().is_err());

        // Taken, so the next change is announced again.
        hub.publish(SemanticEvent::FileUpdated { file_id: 12 });
        assert!(file_rx.try_recv().is_ok());
    }

    /// A contact list hears every user change and nothing else, and a
    /// user's status ticks wait once per user, like file progress.
    #[test]
    fn user_changes_reach_the_user_filter_once_per_user() {
        let hub = EventHub::default();
        let mut users = hub.subscribe(EventFilter::Users);
        let mut list = hub.subscribe(EventFilter::ChatList);
        for user_id in [5, 5, 6, 5] {
            hub.publish(SemanticEvent::UserUpdated { user_id });
        }
        hub.publish(SemanticEvent::ChatUpdated { chat_id: 1 });
        assert_eq!(
            users.try_recv().unwrap(),
            SemanticEvent::UserUpdated { user_id: 5 }
        );
        assert_eq!(
            users.try_recv().unwrap(),
            SemanticEvent::UserUpdated { user_id: 6 }
        );
        assert!(users.try_recv().is_err());
        assert_eq!(
            list.try_recv().unwrap(),
            SemanticEvent::ChatUpdated { chat_id: 1 }
        );
        assert!(list.try_recv().is_err());
    }

    /// A busy video chat's participant updates wait once per call, like
    /// file progress: the one queued re-reads every change behind it, and
    /// taking it lets the next one through. Another call is its own key.
    #[test]
    fn participant_changes_wait_once_per_group_call() {
        let hub = EventHub::default();
        let mut rx = hub.subscribe(EventFilter::Calls);
        for group_call_id in [5, 5, 6, 5, 6] {
            hub.publish(SemanticEvent::GroupCallParticipantsChanged { group_call_id });
        }
        assert_eq!(
            rx.try_recv().unwrap(),
            SemanticEvent::GroupCallParticipantsChanged { group_call_id: 5 }
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            SemanticEvent::GroupCallParticipantsChanged { group_call_id: 6 }
        );
        assert!(rx.try_recv().is_err(), "a duplicate was queued");

        hub.publish(SemanticEvent::GroupCallParticipantsChanged { group_call_id: 5 });
        assert!(rx.try_recv().is_ok());
    }

    /// History changes carry the change itself, so none is ever merged into
    /// another: each one a lagging consumer has not taken is still there.
    #[test]
    fn history_changes_are_never_coalesced() {
        let hub = EventHub::default();
        let mut rx = hub.subscribe(EventFilter::Chat(7));
        for change in [
            HistoryChange::NewMessage(1),
            HistoryChange::NewMessage(1),
            HistoryChange::Deleted(vec![1]),
        ] {
            hub.publish(SemanticEvent::HistoryChanged { chat_id: 7, change });
        }
        let mut received = 0;
        while rx.try_recv().is_ok() {
            received += 1;
        }
        assert_eq!(received, 3);
    }

    /// Coalescing is per key and per subscriber: another call's packets and
    /// another subscriber's queue are their own, and nothing else merges.
    #[test]
    fn coalescing_never_merges_different_keys_or_other_events() {
        let hub = EventHub::default();
        let mut first = hub.subscribe(EventFilter::Calls);
        let mut second = hub.subscribe(EventFilter::Calls);
        for call_id in [3, 4, 3] {
            hub.publish(SemanticEvent::CallSignalingData {
                call_id,
                sequence: 1,
            });
        }
        hub.publish(SemanticEvent::CallUpdated { call_id: 3 });
        hub.publish(SemanticEvent::CallUpdated { call_id: 3 });
        for rx in [&mut first, &mut second] {
            let mut received = Vec::new();
            while let Ok(event) = rx.try_recv() {
                received.push(event);
            }
            assert_eq!(received.len(), 4, "{received:?}");
        }
    }

    #[test]
    fn dropped_receiver_unsubscribes() {
        let hub = EventHub::default();
        let rx = hub.subscribe(EventFilter::All);
        drop(rx);
        hub.publish(SemanticEvent::ChatUpdated { chat_id: 1 });
        assert_eq!(hub.subscriber_count(), 0);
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
