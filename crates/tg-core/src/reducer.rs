//! The per-session reducer task (ADR-2): sole writer of the `Store`, applies
//! every TDLib update, then publishes semantic invalidation events. Mirrors
//! Unigram's "cache consistent before events fire" invariant
//! (`ClientService.OnResult`) without running subscriber code on the receive
//! thread.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use serde_json::{json, Value};
use td_client::TdHandle;
use tokio::sync::{mpsc, watch};

use crate::events::{ChatListChangeKind, EventHub, HistoryChange, SemanticEvent};
use crate::store::StoreWriter;
use crate::types::*;

/// Bounded per-chat cache of messages seen in live updates, so event
/// consumers can re-read payloads from the store instead of round-tripping
/// to TDLib (ADR-2 "payload = re-read the store").
#[derive(Default)]
pub struct MessageCache {
    by_id: HashMap<(ChatId, MessageId), Message>,
    order: VecDeque<(ChatId, MessageId)>,
}

const MESSAGE_CACHE_CAP: usize = 2048;

impl MessageCache {
    fn insert(&mut self, message: Message) {
        let key = (message.chat_id, message.id);
        if self.by_id.insert(key, message).is_none() {
            self.order.push_back(key);
            if self.order.len() > MESSAGE_CACHE_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.by_id.remove(&old);
                }
            }
        }
    }

    fn remove(&mut self, chat_id: ChatId, message_id: MessageId) {
        self.by_id.remove(&(chat_id, message_id));
    }

    pub fn get(&self, chat_id: ChatId, message_id: MessageId) -> Option<Message> {
        self.by_id.get(&(chat_id, message_id)).cloned()
    }
}

pub(crate) struct Reducer {
    pub writer: StoreWriter,
    pub hub: EventHub,
    pub auth_tx: watch::Sender<AuthState>,
    pub connection_tx: watch::Sender<ConnectionState>,
    pub handle: TdHandle,
    pub bootstrap: BootstrapConfig,
    pub messages: Arc<std::sync::Mutex<MessageCache>>,
}

/// Everything needed to answer `authorizationStateWaitTdlibParameters`.
/// Holds the api credentials; this struct is never logged.
pub(crate) struct BootstrapConfig {
    pub api_id: i32,
    pub api_hash: String,
    pub database_directory: String,
    pub use_test_dc: bool,
}

pub(crate) async fn run(mut reducer: Reducer, mut updates: mpsc::UnboundedReceiver<Value>) {
    while let Some(update) = updates.recv().await {
        reducer.apply(&update);
        if *reducer.auth_tx.borrow() == AuthState::Closed {
            break;
        }
    }
    tracing::debug!("reducer task exited");
}

impl Reducer {
    fn apply(&mut self, update: &Value) {
        let ty = update["@type"].as_str().unwrap_or("");
        match ty {
            "updateAuthorizationState" => self.apply_auth(&update["authorization_state"]),
            "updateConnectionState" => {
                let state = ConnectionState::parse(&update["state"]);
                self.connection_tx.send_replace(state);
            }
            "updateOption" => {
                let name = update["name"].as_str().unwrap_or("");
                self.writer.set_option(name, &update["value"]);
            }
            "updateNewChat" => {
                let chat = Chat::parse(&update["chat"]);
                let chat_id = chat.id;
                let positions = chat.positions.clone();
                self.writer.upsert_chat(chat);
                self.apply_positions(chat_id, &positions);
            }
            "updateChatTitle" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let title = update["title"].as_str().unwrap_or("").to_owned();
                if self.writer.with_chat_mut(chat_id, |c| c.title = title) {
                    self.publish_row_updated(chat_id);
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateChatPosition" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let position = ChatPosition::parse(&update["position"]);
                self.writer.with_chat_mut(chat_id, |c| {
                    c.positions.retain(|p| p.list != position.list);
                    if position.order != 0 {
                        c.positions.push(position);
                    }
                });
                self.apply_positions(chat_id, std::slice::from_ref(&position));
            }
            "updateChatLastMessage" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last = update
                    .get("last_message")
                    .filter(|m| m.is_object())
                    .map(Message::parse);
                let positions: Vec<ChatPosition> = update["positions"]
                    .as_array()
                    .map(|a| a.iter().map(ChatPosition::parse).collect())
                    .unwrap_or_default();
                self.writer.with_chat_mut(chat_id, |c| {
                    c.last_message = last;
                    merge_positions(c, &positions);
                });
                if !self.apply_positions(chat_id, &positions) {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatDraftMessage" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let draft = update
                    .get("draft_message")
                    .filter(|d| d.is_object())
                    .map(Draft::parse);
                let positions: Vec<ChatPosition> = update["positions"]
                    .as_array()
                    .map(|a| a.iter().map(ChatPosition::parse).collect())
                    .unwrap_or_default();
                self.writer.with_chat_mut(chat_id, |c| {
                    c.draft = draft;
                    merge_positions(c, &positions);
                });
                if !self.apply_positions(chat_id, &positions) {
                    self.publish_row_updated(chat_id);
                }
                // Open-chat composer may need to apply the remote draft.
                self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
            }
            "updateChatReadInbox" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last_read = update["last_read_inbox_message_id"].as_i64().unwrap_or(0);
                let unread = update["unread_count"].as_i64().unwrap_or(0);
                self.writer.with_chat_mut(chat_id, |c| {
                    c.last_read_inbox_message_id = last_read;
                    c.unread_count = unread;
                });
                self.publish_row_updated(chat_id);
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::ReadStateChanged,
                });
            }
            "updateChatReadOutbox" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last_read = update["last_read_outbox_message_id"].as_i64().unwrap_or(0);
                self.writer
                    .with_chat_mut(chat_id, |c| c.last_read_outbox_message_id = last_read);
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::ReadStateChanged,
                });
            }
            "updateChatUnreadMentionCount" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_mention_count"].as_i64().unwrap_or(0);
                self.writer
                    .with_chat_mut(chat_id, |c| c.unread_mention_count = count);
                self.publish_row_updated(chat_id);
            }
            "updateChatUnreadReactionCount" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_reaction_count"].as_i64().unwrap_or(0);
                self.writer
                    .with_chat_mut(chat_id, |c| c.unread_reaction_count = count);
                self.publish_row_updated(chat_id);
            }
            "updateChatNotificationSettings" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let muted = update["notification_settings"]["mute_for"]
                    .as_i64()
                    .unwrap_or(0)
                    > 0;
                self.writer.with_chat_mut(chat_id, |c| c.is_muted = muted);
                self.publish_row_updated(chat_id);
            }
            "updateChatIsMarkedAsUnread" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let marked = update["is_marked_as_unread"].as_bool().unwrap_or(false);
                self.writer
                    .with_chat_mut(chat_id, |c| c.is_marked_as_unread = marked);
                self.publish_row_updated(chat_id);
            }
            "updateUser" => {
                self.writer.upsert_user(User::parse(&update["user"]));
            }
            "updateUserStatus" => {
                let user_id = update["user_id"].as_i64().unwrap_or(0);
                let online = update["status"]["@type"] == "userStatusOnline";
                self.writer.with_user_mut(user_id, |u| u.is_online = online);
            }
            "updateFile" => {
                // File progress is high-frequency; it updates the mirror but
                // never publishes an event (the viewer awaits its own
                // `downloadFile` future instead).
                self.writer.upsert_file(FileRef::parse(&update["file"]));
            }
            "updateMessageIsPinned" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let message_id = update["message_id"].as_i64().unwrap_or(0);
                let is_pinned = update["is_pinned"].as_bool().unwrap_or(false);
                {
                    let mut cache = self.messages.lock().expect("message cache lock");
                    if let Some(mut cached) = cache.get(chat_id, message_id) {
                        cached.is_pinned = is_pinned;
                        cache.insert(cached);
                    }
                }
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::Edited(message_id),
                });
            }
            "updateNewMessage" => {
                let message = Message::parse(&update["message"]);
                let chat_id = message.chat_id;
                let id = message.id;
                self.cache_message(message);
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::NewMessage(id),
                });
            }
            "updateMessageSendSucceeded" => {
                let message = Message::parse(&update["message"]);
                let old_id = update["old_message_id"].as_i64().unwrap_or(0);
                let (chat_id, new_id) = (message.chat_id, message.id);
                let mut cache = self.messages.lock().expect("message cache lock");
                cache.remove(chat_id, old_id);
                cache.insert(message);
                drop(cache);
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::SendSucceeded { old_id, new_id },
                });
            }
            "updateMessageSendFailed" => {
                let message = Message::parse(&update["message"]);
                let old_id = update["old_message_id"].as_i64().unwrap_or(0);
                let (chat_id, new_id) = (message.chat_id, message.id);
                let (error, can_retry) = match &message.sending_state {
                    SendingState::Failed { error, can_retry } => (error.clone(), *can_retry),
                    _ => (
                        update["error"]["message"].as_str().unwrap_or("").to_owned(),
                        true,
                    ),
                };
                let mut cache = self.messages.lock().expect("message cache lock");
                cache.remove(chat_id, old_id);
                cache.insert(message);
                drop(cache);
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::SendFailed {
                        old_id,
                        new_id,
                        error,
                        can_retry,
                    },
                });
            }
            "updateMessageContent" | "updateMessageEdited" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let message_id = update["message_id"].as_i64().unwrap_or(0);
                {
                    let mut cache = self.messages.lock().expect("message cache lock");
                    if let Some(mut cached) = cache.get(chat_id, message_id) {
                        if ty == "updateMessageContent" {
                            cached.content = MessageContent::parse(&update["new_content"]);
                            cached.content_type = update["new_content"]["@type"]
                                .as_str()
                                .unwrap_or("")
                                .to_owned();
                        } else {
                            cached.edit_date = update["edit_date"].as_i64().unwrap_or(0);
                        }
                        cache.insert(cached);
                    }
                }
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::Edited(message_id),
                });
            }
            "updateDeleteMessages" => {
                // Cache evictions (`from_cache == true`) never reach the UI.
                let from_cache = update["from_cache"].as_bool().unwrap_or(false);
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let ids: Vec<MessageId> = update["message_ids"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                if from_cache {
                    return;
                }
                {
                    let mut cache = self.messages.lock().expect("message cache lock");
                    for id in &ids {
                        cache.remove(chat_id, *id);
                    }
                }
                self.hub.publish(SemanticEvent::HistoryChanged {
                    chat_id,
                    change: HistoryChange::Deleted(ids),
                });
            }
            _ => {
                tracing::trace!(update = %ty, "unhandled update");
            }
        }
    }

    fn cache_message(&self, message: Message) {
        self.messages
            .lock()
            .expect("message cache lock")
            .insert(message);
    }

    /// Applies positions to the ordered indexes and publishes
    /// Moved/Removed per affected list. Returns whether anything reordered.
    fn apply_positions(&self, chat_id: ChatId, positions: &[ChatPosition]) -> bool {
        let mut changed = false;
        for position in positions {
            if self.writer.set_position(chat_id, position) {
                changed = true;
                self.hub.publish(SemanticEvent::ChatListChanged {
                    list: position.list,
                    chat_id,
                    kind: if position.order == 0 {
                        ChatListChangeKind::Removed
                    } else {
                        ChatListChangeKind::Moved
                    },
                });
            }
        }
        changed
    }

    /// Publishes an in-place row refresh for every list the chat is in.
    fn publish_row_updated(&self, chat_id: ChatId) {
        let lists: Vec<ChatListKey> = self
            .writer
            .store
            .chat(chat_id)
            .map(|c| c.positions.iter().map(|p| p.list).collect())
            .unwrap_or_default();
        for list in lists {
            self.hub.publish(SemanticEvent::ChatListChanged {
                list,
                chat_id,
                kind: ChatListChangeKind::Updated,
            });
        }
    }

    fn apply_auth(&mut self, state: &Value) {
        let auth = AuthState::parse(state);
        match &auth {
            AuthState::WaitTdlibParameters => self.send_tdlib_parameters(),
            AuthState::Ready => {
                // InitializeReady warm-up: preload the main chat list.
                self.handle.send_detached(json!({
                    "@type": "loadChats",
                    "chat_list": {"@type": "chatListMain"},
                    "limit": 20,
                }));
            }
            AuthState::Closed => {
                self.writer.clear();
            }
            _ => {}
        }
        self.auth_tx.send_replace(auth);
    }

    fn send_tdlib_parameters(&self) {
        // Order mirrors Unigram: options first, then parameters
        // (`ClientService.Initialize`). Every client starts offline.
        self.handle.send_detached(json!({
            "@type": "setOption",
            "name": "online",
            "value": {"@type": "optionValueBoolean", "value": false},
        }));
        self.handle.send_detached(json!({
            "@type": "setOption",
            "name": "use_pfs",
            "value": {"@type": "optionValueBoolean", "value": true},
        }));
        self.handle.send_detached(json!({
            "@type": "setTdlibParameters",
            "use_test_dc": self.bootstrap.use_test_dc,
            "database_directory": self.bootstrap.database_directory,
            "files_directory": "",
            "database_encryption_key": "",
            "use_file_database": true,
            "use_chat_info_database": true,
            "use_message_database": true,
            "use_secret_chats": true,
            "api_id": self.bootstrap.api_id,
            "api_hash": self.bootstrap.api_hash,
            "system_language_code": std::env::var("LANG")
                .ok()
                .and_then(|l| l.split(['_', '.']).next().map(str::to_owned))
                .unwrap_or_else(|| "en".to_owned()),
            "device_model": "Desktop",
            "system_version": "Linux",
            "application_version": env!("CARGO_PKG_VERSION"),
        }));
    }
}

fn merge_positions(chat: &mut Chat, positions: &[ChatPosition]) {
    for position in positions {
        chat.positions.retain(|p| p.list != position.list);
        if position.order != 0 {
            chat.positions.push(*position);
        }
    }
}
