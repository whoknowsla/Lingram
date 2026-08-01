//! Authoritative per-session state (ADR-3): single writer (the reducer),
//! lock-cheap readers, owned clones out. No lock is ever held across an
//! `.await`; write methods live on `StoreWriter`, which only the reducer owns.

use std::collections::{BTreeSet, HashMap};
use std::sync::RwLock;

use crate::types::*;

/// Ordered chat-list mirror: descending `(order, chat_id)`
/// (`shared-architecture.md §4`). `BTreeSet<(i64, i64)>` iterated in reverse
/// gives exactly Unigram's `order desc, chatId desc` tie-break.
#[derive(Default)]
pub struct ChatListIndex {
    entries: BTreeSet<(i64, ChatId)>,
    /// Chat id → order currently in `entries` (for O(log n) reposition).
    orders: HashMap<ChatId, i64>,
    /// Set when TDLib answered `loadChats` with error 404.
    pub have_full: bool,
}

impl ChatListIndex {
    /// Applies a new order for a chat. `order == 0` removes it.
    /// Returns `true` when membership or position changed.
    pub fn set_order(&mut self, chat_id: ChatId, order: i64) -> bool {
        let previous = self.orders.get(&chat_id).copied();
        if previous == Some(order) || (previous.is_none() && order == 0) {
            return false;
        }
        if let Some(old) = previous {
            self.entries.remove(&(old, chat_id));
            self.orders.remove(&chat_id);
        }
        if order != 0 {
            self.entries.insert((order, chat_id));
            self.orders.insert(chat_id, order);
        }
        true
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, chat_id: ChatId) -> bool {
        self.orders.contains_key(&chat_id)
    }

    /// Chat ids ordered best-first (highest order).
    pub fn range(&self, offset: usize, limit: usize) -> Vec<ChatId> {
        self.entries
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .map(|&(_, id)| id)
            .collect()
    }

    pub fn all(&self) -> Vec<ChatId> {
        self.entries.iter().rev().map(|&(_, id)| id).collect()
    }

    /// 0-based position of a chat in the ordered list.
    pub fn position_of(&self, chat_id: ChatId) -> Option<usize> {
        let order = *self.orders.get(&chat_id)?;
        self.entries
            .iter()
            .rev()
            .position(|&e| e == (order, chat_id))
    }
}

/// Typed cache of TDLib options that arrive as `updateOption`.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub my_id: UserId,
    pub message_text_length_max: i64,
}

#[derive(Default)]
pub struct Store {
    pub(crate) chats: RwLock<HashMap<ChatId, Chat>>,
    pub(crate) users: RwLock<HashMap<UserId, User>>,
    pub(crate) chat_lists: RwLock<HashMap<ChatListKey, ChatListIndex>>,
    pub(crate) options: RwLock<Options>,
    /// Latest known state per file id. TDLib treats files as process-wide
    /// singletons keyed by id (`subsystem-media-files.md`); this mirror lets a
    /// viewer skip the round trip when the file is already cached.
    pub(crate) files: RwLock<HashMap<FileId, FileRef>>,
}

impl Store {
    pub fn chat(&self, id: ChatId) -> Option<Chat> {
        self.chats.read().expect("chats lock").get(&id).cloned()
    }

    pub fn file(&self, id: FileId) -> Option<FileRef> {
        self.files.read().expect("files lock").get(&id).cloned()
    }

    pub fn user(&self, id: UserId) -> Option<User> {
        self.users.read().expect("users lock").get(&id).cloned()
    }

    pub fn options(&self) -> Options {
        self.options.read().expect("options lock").clone()
    }

    pub fn my_id(&self) -> UserId {
        self.options.read().expect("options lock").my_id
    }

    /// Max message length in UTF-16 code units; TDLib default 4096 until the
    /// option arrives.
    pub fn message_text_length_max(&self) -> usize {
        let v = self
            .options
            .read()
            .expect("options lock")
            .message_text_length_max;
        if v > 0 {
            v as usize
        } else {
            4096
        }
    }

    pub fn with_chat_list<R>(&self, key: ChatListKey, f: impl FnOnce(&ChatListIndex) -> R) -> R {
        let lists = self.chat_lists.read().expect("chat_lists lock");
        static EMPTY: std::sync::OnceLock<ChatListIndex> = std::sync::OnceLock::new();
        match lists.get(&key) {
            Some(index) => f(index),
            None => f(EMPTY.get_or_init(ChatListIndex::default)),
        }
    }

    /// Display name for a message sender, resolved from the cache.
    pub fn sender_name(&self, msg: &Message) -> String {
        if let Some(uid) = msg.sender_user_id {
            if let Some(user) = self.user(uid) {
                return user.full_name();
            }
        }
        if let Some(cid) = msg.sender_chat_id {
            if let Some(chat) = self.chat(cid) {
                return chat.title;
            }
        }
        String::new()
    }
}

/// Write facade owned exclusively by the reducer task (ADR-3 mitigation:
/// no writer can exist outside it).
pub struct StoreWriter {
    pub(crate) store: std::sync::Arc<Store>,
}

impl StoreWriter {
    pub(crate) fn upsert_chat(&self, chat: Chat) {
        self.store
            .chats
            .write()
            .expect("chats lock")
            .insert(chat.id, chat);
    }

    pub(crate) fn with_chat_mut(&self, id: ChatId, f: impl FnOnce(&mut Chat)) -> bool {
        let mut chats = self.store.chats.write().expect("chats lock");
        match chats.get_mut(&id) {
            Some(chat) => {
                f(chat);
                true
            }
            None => false,
        }
    }

    pub(crate) fn upsert_user(&self, user: User) {
        self.store
            .users
            .write()
            .expect("users lock")
            .insert(user.id, user);
    }

    pub(crate) fn with_user_mut(&self, id: UserId, f: impl FnOnce(&mut User)) {
        if let Some(user) = self.store.users.write().expect("users lock").get_mut(&id) {
            f(user);
        }
    }

    /// Applies one chat position; returns whether the ordered index changed.
    pub(crate) fn set_position(&self, chat_id: ChatId, position: &ChatPosition) -> bool {
        let mut lists = self.store.chat_lists.write().expect("chat_lists lock");
        lists
            .entry(position.list)
            .or_default()
            .set_order(chat_id, position.order)
    }

    pub(crate) fn upsert_file(&self, file: FileRef) {
        self.store
            .files
            .write()
            .expect("files lock")
            .insert(file.id, file);
    }

    pub(crate) fn set_option(&self, name: &str, value: &serde_json::Value) {
        let mut options = self.store.options.write().expect("options lock");
        let as_i64 = || {
            value["value"]
                .as_i64()
                .or_else(|| value["value"].as_str().and_then(|s| s.parse().ok()))
                .unwrap_or(0)
        };
        match name {
            "my_id" => options.my_id = as_i64(),
            "message_text_length_max" => options.message_text_length_max = as_i64(),
            _ => {}
        }
    }

    pub(crate) fn clear(&self) {
        self.store.chats.write().expect("chats lock").clear();
        self.store.users.write().expect("users lock").clear();
        self.store
            .chat_lists
            .write()
            .expect("chat_lists lock")
            .clear();
        self.store.files.write().expect("files lock").clear();
        *self.store.options.write().expect("options lock") = Options::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_orders_descending_with_id_tiebreak() {
        let mut idx = ChatListIndex::default();
        idx.set_order(1, 100);
        idx.set_order(2, 300);
        idx.set_order(3, 100); // tie with chat 1 → higher id first
        assert_eq!(idx.all(), vec![2, 3, 1]);
    }

    #[test]
    fn index_zero_order_removes() {
        let mut idx = ChatListIndex::default();
        assert!(idx.set_order(1, 50));
        assert!(idx.set_order(1, 0));
        assert!(idx.is_empty());
        // removing an absent chat is not a change
        assert!(!idx.set_order(1, 0));
    }

    #[test]
    fn index_reposition() {
        let mut idx = ChatListIndex::default();
        idx.set_order(1, 100);
        idx.set_order(2, 200);
        assert_eq!(idx.all(), vec![2, 1]);
        assert!(idx.set_order(1, 300));
        assert_eq!(idx.all(), vec![1, 2]);
        assert!(!idx.set_order(1, 300)); // no-op
        assert_eq!(idx.position_of(2), Some(1));
    }

    #[test]
    fn index_range_pagination() {
        let mut idx = ChatListIndex::default();
        for i in 1..=10 {
            idx.set_order(i, i * 10);
        }
        assert_eq!(idx.range(0, 3), vec![10, 9, 8]);
        assert_eq!(idx.range(8, 5), vec![2, 1]);
    }
}
