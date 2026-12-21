//! The per-session reducer task (ADR-2): sole writer of the `Store`, applies
//! every TDLib update, then publishes semantic invalidation events. The cache
//! is consistent before any event fires, and no subscriber code runs on the
//! receive thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use serde_json::{json, Value};
use td_client::TdHandle;
use tokio::sync::{mpsc, watch};

use crate::events::{ChatListChangeKind, EventHub, HistoryChange, SemanticEvent};
use crate::store::RecoverMutex;
use crate::store::StoreWriter;
use crate::types::*;

/// Bounded per-chat cache of messages seen in live updates, so event
/// consumers can re-read payloads from the store instead of round-tripping
/// to TDLib (ADR-2 "payload = re-read the store").
///
/// A best-effort mirror behind a `Mutex` that every reader takes through
/// [`RecoverMutex::lock_unpoisoned`]: a panic in an edit closure ends the
/// reducer either way, and must not also end every later reader of a cache.
#[derive(Default)]
pub struct MessageCache {
    by_id: HashMap<(ChatId, MessageId), Message>,
    /// Insertion order for eviction: exactly the keys of `by_id`, each
    /// once. A key left behind by a removal came round to the front later
    /// and evicted the *re-inserted* message under it, long before its time.
    order: VecDeque<(ChatId, MessageId)>,
}

const MESSAGE_CACHE_CAP: usize = 2048;

impl MessageCache {
    pub(crate) fn insert(&mut self, message: Message) {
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
        self.remove_all(chat_id, &[message_id]);
    }

    /// Drops messages and their places in the eviction order, in one pass
    /// over the order however many ids there are.
    fn remove_all(&mut self, chat_id: ChatId, message_ids: &[MessageId]) {
        let before = self.by_id.len();
        for id in message_ids {
            self.by_id.remove(&(chat_id, *id));
        }
        if self.by_id.len() != before {
            let by_id = &self.by_id;
            self.order.retain(|key| by_id.contains_key(key));
        }
    }

    pub fn get(&self, chat_id: ChatId, message_id: MessageId) -> Option<Message> {
        self.by_id.get(&(chat_id, message_id)).cloned()
    }

    /// Patches a cached message in place. Returns whether it was there. The
    /// clone-mutate-reinsert alternative copies the whole message — text,
    /// reactions and bot menu included — for every view count a channel post
    /// receives.
    fn update(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        f: impl FnOnce(&mut Message),
    ) -> bool {
        match self.by_id.get_mut(&(chat_id, message_id)) {
            Some(message) => {
                f(message);
                true
            }
            None => false,
        }
    }

    fn update_poll(&mut self, poll: &Poll) -> Vec<(ChatId, MessageId)> {
        let mut changed = Vec::new();
        for ((chat_id, message_id), message) in &mut self.by_id {
            let MessageContent::Poll(current) = &mut message.content else {
                continue;
            };
            if current.id == poll.id && current != poll {
                *current = poll.clone();
                changed.push((*chat_id, *message_id));
            }
        }
        changed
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
    /// Set once and never cleared when TDLib reports a log-out, so a later
    /// `Closed` can be told apart from an ordinary client shutdown.
    pub logged_out: Arc<std::sync::atomic::AtomicBool>,
}

/// Everything needed to answer `authorizationStateWaitTdlibParameters`.
/// Holds the api credentials; this struct is never logged.
#[derive(Clone)]
pub(crate) struct BootstrapConfig {
    pub api_id: i32,
    pub api_hash: String,
    pub database_directory: String,
    pub use_test_dc: bool,
    /// Published once the database's encryption state is settled.
    pub protection_tx: watch::Sender<StorageProtection>,
    /// Whether the database opened, and why not when it did not.
    pub database_tx: watch::Sender<DatabaseState>,
    /// Rung by the user's "Try again" after a refused open.
    pub retry: Arc<tokio::sync::Notify>,
    /// This client's authorization state. `setDatabaseEncryptionKey` is not
    /// one of TDLib's pre-authentication requests, so the migration in
    /// [`bootstrap_client`] cannot even be attempted until this reaches
    /// [`AuthState::Ready`].
    pub auth_rx: watch::Receiver<AuthState>,
}

pub(crate) async fn run(mut reducer: Reducer, mut updates: mpsc::UnboundedReceiver<Value>) {
    while let Some(update) = updates.recv().await {
        reducer.apply(&update);
        if *reducer.auth_tx.borrow() == AuthState::Closed {
            tracing::debug!("reducer task exited");
            return;
        }
    }
    // Every orderly end is `authorizationStateClosed`, above. A stream that
    // stops before it leaves the account frozen where it was, and nothing
    // else would ever say so.
    tracing::warn!(
        "the update stream ended before the client closed; this account receives no more updates"
    );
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
            "updateActiveNotifications" => self.apply_active_notifications(update),
            "updateNotificationGroup" => self.apply_notification_group(update),
            "updateNotification" => {
                let group_id = parse_int32(&update["notification_group_id"]);
                if let Some((chat_id, kind)) = self.writer.notification_group(group_id) {
                    let item =
                        NotificationItem::parse(group_id, chat_id, kind, &update["notification"]);
                    let key = item.key;
                    self.writer.upsert_notification(item);
                    self.hub.publish(SemanticEvent::NotificationChanged {
                        key,
                        removed: false,
                    });
                }
            }
            "updateOption" => {
                let name = update["name"].as_str().unwrap_or("");
                self.writer.set_option(name, &update["value"]);
            }
            // TDLib's whole folder list, sent at start-up and after every
            // change; there is no request that returns it.
            "updateChatFolders" => {
                self.writer.set_chat_folders(crate::types::parse_list(
                    &update["chat_folders"],
                    crate::account::ChatFolder::parse,
                ));
                self.hub.publish(SemanticEvent::ChatFoldersChanged);
            }
            "updateNewChat" => {
                let chat = Chat::parse(&update["chat"]);
                let chat_id = chat.id;
                let positions = chat.positions.clone();
                self.writer.upsert_chat(chat);
                self.apply_positions(chat_id, &positions);
                // A newly discovered chat can have no list position yet
                // (Saved Messages before its first message is the common
                // case). Publish after the store write so a requester waiting
                // to open that chat can re-read a consistent object even
                // though there was no ChatListChanged event to emit.
                self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
            }
            "updateChatTitle" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                // Cleaned as `Chat::parse` cleans it (invariants 82 and 105):
                // a rename is how a remote party changes the name Orca reads.
                let title = crate::text::sanitize_spoken(update["title"].as_str().unwrap_or(""));
                if self.writer.with_chat_mut(chat_id, |c| c.title = title) {
                    self.publish_row_updated(chat_id);
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateChatPhoto" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let photo = crate::types::parse_chat_photo(&update["photo"]);
                if self.writer.with_chat_mut(chat_id, |c| c.photo = photo) {
                    self.publish_row_updated(chat_id);
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateChatPosition" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let position = ChatPosition::parse(&update["position"]);
                // A chat the store does not hold gets no list position: a
                // consumer told it moved would re-read nothing.
                if self.writer.with_chat_mut(chat_id, |c| {
                    merge_positions(c, std::slice::from_ref(&position));
                }) {
                    self.apply_positions(chat_id, std::slice::from_ref(&position));
                }
            }
            "updateChatLastMessage" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last = crate::types::object_field(update, "last_message").map(Message::parse);
                let positions = crate::types::parse_positions(&update["positions"]);
                if self.writer.with_chat_mut(chat_id, |c| {
                    c.last_message = last;
                    merge_positions(c, &positions);
                }) && !self.apply_positions(chat_id, &positions)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatDraftMessage" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let draft = crate::types::object_field(update, "draft_message").map(Draft::parse);
                let positions = crate::types::parse_positions(&update["positions"]);
                if self.writer.with_chat_mut(chat_id, |c| {
                    c.draft = draft;
                    merge_positions(c, &positions);
                }) {
                    if !self.apply_positions(chat_id, &positions) {
                        self.publish_row_updated(chat_id);
                    }
                    // Open-chat composer may need to apply the remote draft.
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateChatReadInbox" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last_read = update["last_read_inbox_message_id"].as_i64().unwrap_or(0);
                let unread = update["unread_count"].as_i64().unwrap_or(0);
                let changed = self.writer.update_chat(chat_id, |c| {
                    let changed =
                        (c.last_read_inbox_message_id, c.unread_count) != (last_read, unread);
                    c.last_read_inbox_message_id = last_read;
                    c.unread_count = unread;
                    changed
                });
                if changed == Some(true) {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatReadOutbox" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let last_read = update["last_read_outbox_message_id"].as_i64().unwrap_or(0);
                let previous = self.writer.update_chat(chat_id, |c| {
                    std::mem::replace(&mut c.last_read_outbox_message_id, last_read)
                });
                if let Some(previous) = previous.filter(|previous| *previous != last_read) {
                    self.hub.publish(SemanticEvent::HistoryChanged {
                        chat_id,
                        change: HistoryChange::OutboxReadStateChanged {
                            previous,
                            current: last_read,
                        },
                    });
                }
            }
            "updateChatUnreadMentionCount" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_mention_count"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.unread_mention_count = count)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatUnreadReactionCount" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_reaction_count"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.unread_reaction_count = count)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            // For a message this client has already been sent, TDLib reports
            // a mention or a reaction being read with these per-message
            // updates *instead of* the chat-level ones above; each carries
            // the chat's new count.
            "updateMessageMentionRead" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_mention_count"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.unread_mention_count = count)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateMessageUnreadReactions" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["unread_reaction_count"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.unread_reaction_count = count)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatNotificationSettings" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let setting = MuteSetting::parse(&update["notification_settings"]);
                if self.writer.set_mute_setting(chat_id, setting) {
                    self.publish_row_updated(chat_id);
                }
            }
            // A scope's mute is what every chat left on its default follows,
            // and TDLib says nothing per chat when it changes (or when its
            // mute runs out): the rows of those chats are told here.
            "updateScopeNotificationSettings" => {
                match crate::account::NotificationScope::parse(&update["scope"]) {
                    Some(scope) => {
                        let muted = update["notification_settings"]["mute_for"]
                            .as_i64()
                            .unwrap_or(0)
                            > 0;
                        for chat_id in self.writer.set_scope_muted(scope, muted) {
                            self.publish_row_updated(chat_id);
                        }
                    }
                    None => tracing::warn!(
                        update = %ty,
                        "a notification scope of an unknown kind was dropped"
                    ),
                }
            }
            "updateChatIsMarkedAsUnread" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let marked = update["is_marked_as_unread"].as_bool().unwrap_or(false);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.is_marked_as_unread = marked)
                {
                    self.publish_row_updated(chat_id);
                }
            }
            "updateChatPermissions" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let permissions = ChatPermissions::parse(&update["permissions"]);
                if self
                    .writer
                    .with_chat_mut(chat_id, |c| c.permissions = permissions)
                {
                    // The open conversation re-reads its send rights here:
                    // losing the right to write must take the message box
                    // away while the chat is on screen, not at the next open.
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            // Shown above the conversation, so the open chat re-reads it.
            "updateChatActionBar" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let bar = ChatActionBar::parse(&update["action_bar"]);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.action_bar = bar)
                {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            // Blocking is a per-sender request but TDLib answers on the
            // chat, so the whole app can key off the chat it already holds.
            // Both surfaces care: the row's menu flips between Block and
            // Unblock, and the open conversation swaps its message box for
            // the unblock.
            "updateChatBlockList" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let block_list = BlockList::parse(&update["block_list"]);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.block_list = block_list)
                {
                    self.publish_row_updated(chat_id);
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            // Both forum updates are published as one id-only invalidation.
            // `Store` does not mirror topics — it is the reducer's mirror of
            // chats and messages, and a forum's topic list is a surface that
            // pages its own rows — so the event says *which* topic changed
            // and the list re-reads that one from TDLib. No store write vets
            // the ids, so a missing one drops the update: the list would
            // otherwise go asking TDLib for topic 0.
            "updateForumTopicInfo" | "updateForumTopic" => {
                let ids = if ty == "updateForumTopicInfo" {
                    &update["info"]
                } else {
                    update
                };
                if let (Some(chat_id), Some(topic_id)) = (
                    event_key(ids, "chat_id", ty),
                    event_key(ids, "forum_topic_id", ty),
                ) {
                    self.hub
                        .publish(SemanticEvent::TopicUpdated { chat_id, topic_id });
                }
            }
            "updateChatViewAsTopics" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let view_as_topics = update["view_as_topics"].as_bool().unwrap_or(false);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.view_as_topics = view_as_topics)
                {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            // A secret chat's state, layer and key hash arrive here and
            // nowhere else. `updateSecretChat` names only the secret chat id,
            // so the chat it belongs to is resolved before publishing — the
            // chat row and the open conversation both key off the chat id.
            "updateSecretChat" => {
                let secret = SecretChat::parse(&update["secret_chat"]);
                let secret_chat_id = secret.id;
                if self.writer.upsert_secret_chat(secret) {
                    if let Some(chat_id) = self.writer.store.chat_id_for_secret_chat(secret_chat_id)
                    {
                        // Both surfaces: the row shows "Waiting for … to come
                        // online", and the conversation takes the message box
                        // away until the exchange is ready.
                        self.publish_row_updated(chat_id);
                        self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                    }
                }
            }
            "updateChatMessageAutoDeleteTime" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let seconds = update["message_auto_delete_time"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.message_auto_delete_time = seconds)
                {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateUser" => {
                let user = User::parse(&update["user"]);
                let user_id = user.id;
                self.writer.upsert_user(user);
                self.publish_user_chat_updated(user_id);
                // The contact list follows names and who is a contact from
                // here: TDLib has no update of its own for either.
                self.hub.publish(SemanticEvent::UserUpdated { user_id });
            }
            // Only the voice-note refusal is mirrored: it decides whether the
            // private chat offers a recorder, and nothing else on the full
            // info is read outside a surface that asks for it.
            "updateUserFullInfo" => {
                let user_id = update["user_id"].as_i64().unwrap_or(0);
                let refuses = update["user_full_info"]
                    ["has_restricted_voice_and_video_note_messages"]
                    .as_bool()
                    .unwrap_or(false);
                if user_id != 0 && self.writer.set_refuses_voice_notes(user_id, refuses) {
                    self.publish_user_chat_updated(user_id);
                }
            }
            // Groups arrive before the chats that refer to them, and carry the
            // member status "may I post here" is decided from.
            "updateSupergroup" => {
                let group = Supergroup::parse(&update["supergroup"]);
                let id = group.id;
                if self.writer.upsert_supergroup(group) {
                    self.publish_group_chat_updated(|c| {
                        matches!(c.kind, ChatKind::Supergroup { .. }) && c.supergroup_id == id
                    });
                }
            }
            "updateBasicGroup" => {
                let group = BasicGroup::parse(&update["basic_group"]);
                let id = group.id;
                if self.writer.upsert_basic_group(group) {
                    self.publish_group_chat_updated(|c| {
                        matches!(c.kind, ChatKind::BasicGroup) && c.basic_group_id == id
                    });
                }
            }
            "updateUserStatus" => {
                let user_id = update["user_id"].as_i64().unwrap_or(0);
                let presence = UserPresence::parse(&update["status"]);
                self.writer.with_user_mut(user_id, |user| {
                    user.is_online = presence == UserPresence::Online;
                    user.presence = presence;
                });
                self.publish_user_chat_updated(user_id);
                self.hub.publish(SemanticEvent::UserUpdated { user_id });
            }
            "updateChatOnlineMemberCount" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let count = update["online_member_count"].as_i64().unwrap_or(0);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.online_member_count = count)
                {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateChatAction" => {
                let Some(chat_id) = event_key(update, "chat_id", ty) else {
                    return;
                };
                // Lingram currently displays the chat-wide history rather
                // than a forum topic. Do not put another topic's activity in
                // this header.
                if !update["topic_id"].is_object() {
                    if let Some(sender) = MessageSender::parse(&update["sender_id"]) {
                        let action = ChatActionKind::parse(&update["action"]);
                        self.writer.set_chat_action(chat_id, sender, action);
                        self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                    }
                }
            }
            "updateFile" => {
                let file = FileRef::parse(&update["file"]);
                let file_id = file.id;
                self.writer.upsert_file(file);
                // Filtered file subscribers let progressive viewers update
                // in place without sending this high-frequency stream to
                // chat and history consumers.
                self.hub.publish(SemanticEvent::FileUpdated { file_id });
            }
            "updatePoll" => {
                let poll = Poll::parse(&update["poll"]);
                let changed = self.messages.lock_unpoisoned().update_poll(&poll);
                for (chat_id, message_id) in changed {
                    self.hub.publish(SemanticEvent::HistoryChanged {
                        chat_id,
                        change: HistoryChange::Edited(message_id),
                    });
                }
            }
            "updateCall" => {
                let call = Call::parse(&update["call"]);
                let call_id = call.id;
                self.writer.upsert_call(call);
                self.hub.publish(SemanticEvent::CallUpdated { call_id });
            }
            "updateGroupCall" => {
                let call = GroupCall::parse(&update["group_call"]);
                let group_call_id = call.id;
                // A call that has ended keeps no participants: leaving them
                // behind would let a re-opened window read a list of people
                // who are no longer anywhere.
                let ended = !call.is_active;
                self.writer.upsert_group_call(call);
                if ended {
                    self.writer
                        .set_group_call_participants(group_call_id, Vec::new());
                }
                self.hub
                    .publish(SemanticEvent::GroupCallUpdated { group_call_id });
                // The chat's header and row read the call through the chat,
                // so they are invalidated the way every other chat change is.
                if let Some(chat_id) = self.writer.store.chat_id_for_group_call(group_call_id) {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateGroupCallParticipant" => {
                let group_call_id: GroupCallId = parse_int32(&update["group_call_id"]);
                if let Some(participant) = GroupCallParticipant::parse(&update["participant"]) {
                    self.writer
                        .apply_group_call_participant(group_call_id, participant);
                    self.hub
                        .publish(SemanticEvent::GroupCallParticipantsChanged { group_call_id });
                }
            }
            "updateChatVideoChat" => {
                let chat_id = update["chat_id"].as_i64().unwrap_or(0);
                let video_chat = VideoChat::parse(&update["video_chat"]);
                if self
                    .writer
                    .with_chat_mut(chat_id, |chat| chat.video_chat = video_chat)
                {
                    self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
                }
            }
            "updateNewCallSignalingData" => {
                let call_id: CallId = parse_int32(&update["call_id"]);
                let data = crate::types::parse_bytes(&update["data"]);
                let sequence = self.writer.push_call_signal(call_id, data);
                self.hub
                    .publish(SemanticEvent::CallSignalingData { call_id, sequence });
            }
            "updateMessageIsPinned" => {
                let Some((chat_id, message_id)) = message_key(update, ty) else {
                    return;
                };
                let is_pinned = update["is_pinned"].as_bool().unwrap_or(false);
                self.edit_cached(chat_id, message_id, |cached| cached.is_pinned = is_pinned);
            }
            "updateMessageInteractionInfo" => {
                let Some((chat_id, message_id)) = message_key(update, ty) else {
                    return;
                };
                let reply_info = crate::types::MessageReplyInfo::parse(
                    &update["interaction_info"]["reply_info"],
                );
                let reactions = crate::types::parse_reactions(
                    &update["interaction_info"]["reactions"]["reactions"],
                );
                self.edit_cached(chat_id, message_id, |cached| {
                    cached.reply_info = reply_info;
                    cached.reactions = reactions;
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
                self.replace_cached(chat_id, old_id, message);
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
                self.replace_cached(chat_id, old_id, message);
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
                let Some((chat_id, message_id)) = message_key(update, ty) else {
                    return;
                };
                self.edit_cached(chat_id, message_id, |cached| {
                    if ty == "updateMessageContent" {
                        // The cached message knows whether it is a channel
                        // post; the update does not carry it.
                        cached.content = MessageContent::parse_in(
                            &update["new_content"],
                            cached.is_channel_post,
                        );
                        cached.content_type = update["new_content"]["@type"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        // A self-destructing photo or video that expires
                        // becomes a service message.
                        cached.is_service = crate::types::is_service_content(&cached.content_type);
                    } else {
                        cached.edit_date = update["edit_date"].as_i64().unwrap_or(0);
                        // A bot answers a button by editing its message, and
                        // the new keyboard comes only here; keeping the old
                        // one would send its stale callbacks.
                        cached.reply_markup =
                            crate::types::ReplyMarkup::parse(&update["reply_markup"]);
                    }
                });
            }
            // Playing a voice or round video message, here or on another
            // device, is reported only by this update.
            "updateMessageContentOpened" => {
                let Some((chat_id, message_id)) = message_key(update, ty) else {
                    return;
                };
                self.edit_cached(chat_id, message_id, |cached| match &mut cached.content {
                    MessageContent::VoiceNote { is_listened, .. }
                    | MessageContent::VideoNote { is_listened, .. } => *is_listened = true,
                    _ => {}
                });
            }
            "updateDeleteMessages" => {
                // Cache evictions (`from_cache == true`) never reach the UI.
                let from_cache = update["from_cache"].as_bool().unwrap_or(false);
                if from_cache {
                    return;
                }
                let Some(chat_id) = event_key(update, "chat_id", ty) else {
                    return;
                };
                let ids: Vec<MessageId> = update["message_ids"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                self.messages.lock_unpoisoned().remove_all(chat_id, &ids);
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

    /// Edits a cached message and tells the history that it changed.
    ///
    /// The cache lock is released before the event goes out, and the event is
    /// published whether or not this chat's message was cached: a consumer
    /// re-reads the store either way (ADR-2).
    fn edit_cached(&self, chat_id: ChatId, message_id: MessageId, edit: impl FnOnce(&mut Message)) {
        self.messages
            .lock_unpoisoned()
            .update(chat_id, message_id, edit);
        self.hub.publish(SemanticEvent::HistoryChanged {
            chat_id,
            change: HistoryChange::Edited(message_id),
        });
    }

    /// Replaces a message the server has given a new id, under one lock.
    fn replace_cached(&self, chat_id: ChatId, old_id: MessageId, message: Message) {
        let mut cache = self.messages.lock_unpoisoned();
        cache.remove(chat_id, old_id);
        cache.insert(message);
    }

    fn cache_message(&self, message: Message) {
        self.messages.lock_unpoisoned().insert(message);
    }

    fn apply_active_notifications(&self, update: &Value) {
        let old = self.writer.reset_notifications();
        let mut current = HashSet::new();
        if let Some(groups) = update["groups"].as_array() {
            for group in groups {
                let group_id = parse_int32(&group["id"]);
                let chat_id = group["chat_id"].as_i64().unwrap_or(0);
                let kind = NotificationGroupKind::parse(&group["type"]);
                self.writer.set_notification_group(group_id, chat_id, kind);
                if let Some(notifications) = group["notifications"].as_array() {
                    for notification in notifications {
                        let item = NotificationItem::parse(group_id, chat_id, kind, notification);
                        current.insert(item.key);
                        self.writer.upsert_notification(item);
                    }
                }
            }
        }
        let removed = old
            .into_iter()
            .filter(|key| !current.contains(key))
            .collect();
        self.writer.finish_notification_sync();
        self.hub.publish(SemanticEvent::NotificationsSynchronized {
            removed,
            active: current.into_iter().collect(),
        });
    }

    fn apply_notification_group(&self, update: &Value) {
        let group_id = parse_int32(&update["notification_group_id"]);
        let chat_id = update["chat_id"].as_i64().unwrap_or(0);
        let kind = NotificationGroupKind::parse(&update["type"]);
        self.writer.set_notification_group(group_id, chat_id, kind);

        if let Some(ids) = update["removed_notification_ids"].as_array() {
            for id in ids {
                let key = NotificationKey {
                    group_id,
                    id: parse_int32(id),
                };
                self.writer.remove_notification(key);
                self.hub
                    .publish(SemanticEvent::NotificationChanged { key, removed: true });
            }
        }
        if let Some(notifications) = update["added_notifications"].as_array() {
            for notification in notifications {
                let item = NotificationItem::parse(group_id, chat_id, kind, notification);
                let key = item.key;
                self.writer.upsert_notification(item);
                self.hub.publish(SemanticEvent::NotificationChanged {
                    key,
                    removed: false,
                });
            }
        }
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

    /// Tells every chat backed by a group whose status just changed to
    /// re-read it — the open conversation decides from it whether it may
    /// still show a message box.
    fn publish_group_chat_updated(&self, matches: impl Fn(&Chat) -> bool) {
        for chat_id in self.writer.chats_matching(matches) {
            self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
        }
    }

    /// Tells the private and secret chats with this person that they
    /// changed. One lookup, not a scan of every chat: this runs for every
    /// `updateUserStatus`, one of TDLib's busiest streams.
    fn publish_user_chat_updated(&self, user_id: UserId) {
        for chat_id in self.writer.store.chats_with_peer(user_id) {
            self.publish_row_updated(chat_id);
            self.hub.publish(SemanticEvent::ChatUpdated { chat_id });
        }
    }

    /// Publishes an in-place row refresh for every list the chat is in.
    fn publish_row_updated(&self, chat_id: ChatId) {
        for list in self.writer.store.chat_list_keys(chat_id) {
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
            AuthState::LoggingOut => self
                .logged_out
                .store(true, std::sync::atomic::Ordering::SeqCst),
            AuthState::Ready => {
                // InitializeReady warm-up: preload the main chat list.
                self.handle.send_detached(json!({
                    "@type": "loadChats",
                    "chat_list": {"@type": "chatListMain"},
                    "limit": 20,
                }));
            }
            AuthState::Closed => forget_mirrors(&self.writer, &self.messages),
            _ => {}
        }
        self.auth_tx.send_replace(auth);
    }

    fn send_tdlib_parameters(&self) {
        // One task, because the key lookup it waits on is asynchronous. The
        // options go out first, unawaited (see `send_initial_options`).
        let handle = self.handle.clone();
        let bootstrap = self.bootstrap.clone();
        crate::session::runtime().spawn(async move { bootstrap_client(handle, bootstrap).await });
    }
}

/// Answers `authorizationStateWaitTdlibParameters`, with the database
/// encryption key resolved from the platform secret store.
///
/// Three outcomes, and the migration is the interesting one:
///
/// * **A key is on record.** It opens the database. Should TDLib refuse it as
///   the wrong key — which happens when a previous run stored the key but did
///   not finish re-encrypting — the empty key is tried and the same key is
///   written again, so both halves of an interrupted migration converge.
/// * **No key on record.** The database opens with an empty key, which is how
///   every existing installation's already is, and
///   `setDatabaseEncryptionKey` then re-encrypts it in place — so this is
///   deployable without forcing anybody to sign in again.
/// * **No secret store.** Nothing changes and [`StorageProtection`] carries
///   the reason, because a client that quietly kept the key next to the data
///   it protects would be claiming a protection it does not have.
///
/// When none of that opens the database — it is encrypted and its key is
/// missing, wrong or unreadable — [`DatabaseState::Refused`] says why and
/// this waits for the user to try again (after unlocking the password
/// store, say) rather than leaving TDLib waiting in silence. TDLib keeps the
/// client at `authorizationStateWaitTdlibParameters` after a refused open
/// (`Td::init`), so the parameters can simply be sent again.
///
/// Both migrating outcomes then wait for `authorizationStateReady` before
/// touching the key, because TDLib refuses `setDatabaseEncryptionKey` from an
/// unauthorized client (see [`authorized`]). Until then [`StorageProtection`]
/// stays `Unknown` — "Checking…" — rather than claiming a verdict the client
/// is not yet in a position to have reached.
async fn bootstrap_client(handle: TdHandle, bootstrap: BootstrapConfig) {
    send_initial_options(&handle);
    send_language_options(&handle, &bootstrap);

    let directory = std::path::PathBuf::from(&bootstrap.database_directory);
    let pending = loop {
        let _ = bootstrap.database_tx.send(DatabaseState::Opening);
        // The directory is owner-only before TDLib is given it, every
        // attempt: TDLib would otherwise create it `0750` itself, and its
        // binlog holds the account's authorization key. One that cannot be
        // made so is refused like any other database that will not open.
        let opened = match crate::private_files::ensure_private_dir(&directory) {
            Ok(()) => open_database(&handle, &bootstrap, &directory).await,
            Err(e) => Err(DatabaseRefusal::Failed(e.to_string())),
        };
        match opened {
            Ok(pending) => break pending,
            Err(refusal) => {
                tracing::warn!(?refusal, "the message database could not be opened");
                // Listening starts before the refusal is published, so a
                // "Try again" made the moment the screen says why is heard.
                let retry = std::pin::pin!(bootstrap.retry.notified());
                let _ = bootstrap.database_tx.send(DatabaseState::Refused(refusal));
                if !retry_requested(&bootstrap, retry).await {
                    return;
                }
            }
        }
    };
    let _ = bootstrap.database_tx.send(DatabaseState::Open);
    let Some(key) = pending else {
        return;
    };
    // Re-encrypting the database is not something an unauthorized client may
    // do. `setDatabaseEncryptionKey` is absent from all three of TDLib's
    // exemptions — `Td::is_preinitialization_request`,
    // `Td::is_preauthentication_request` and `is_authentication_request` — so
    // `Td::request` answers it with 401 Unauthorized until
    // `auth_manager_->is_authorized()`, which is `authorizationStateReady`
    // (`Td.cpp:365`). Sending it straight after `setTdlibParameters` meant an
    // account that had not signed in yet could never encrypt its database,
    // and said so out loud: "Not encrypted: the database could not be
    // encrypted (TDLib error 401: Unauthorized)". It did not heal on the next
    // launch either, because the key was already in the store by then, so
    // every start re-ran the same refused migration.
    //
    // Waiting costs a signed-in account nothing — it is `Ready` within the
    // same breath — and costs a new account only the sign-in it was going to
    // do anyway. The key is still written to the store immediately before the
    // request, which is the recoverable order (`keystore::remember`).
    if !authorized(bootstrap.auth_rx.clone()).await {
        return;
    }
    if let Err(reason) = crate::keystore::remember(&directory, &key).await {
        report_unencrypted(&bootstrap, reason);
        return;
    }
    match handle
        .send_secret(json!({
            "@type": "setDatabaseEncryptionKey",
            "new_encryption_key": &*key.to_tdlib_bytes(),
        }))
        .await
    {
        Ok(_) => {
            let _ = bootstrap.protection_tx.send(StorageProtection::Encrypted);
            tracing::info!("the message database is encrypted with a key from the password store");
        }
        Err(e) => report_unencrypted(
            &bootstrap,
            tg_i18n::t!("core-database-not-encrypted", error = e.to_string()),
        ),
    }
}

/// One attempt at opening the database. `Ok` carries the key the database
/// is still to be encrypted with, when it opened unencrypted and a key is
/// ready for it.
async fn open_database(
    handle: &TdHandle,
    bootstrap: &BootstrapConfig,
    directory: &std::path::Path,
) -> Result<Option<crate::keystore::DatabaseKey>, DatabaseRefusal> {
    use crate::keystore::{refusal, KeySource, Lookup};

    match crate::keystore::lookup(directory).await {
        Lookup::Found(key) => match send_parameters(handle, bootstrap, &key.to_tdlib_bytes()).await
        {
            Ok(()) => {
                let _ = bootstrap.protection_tx.send(StorageProtection::Encrypted);
                Ok(None)
            }
            Err(e) if crate::keystore::is_wrong_key(&e) => {
                // The database predates the key that is on record: a
                // previous migration stored the key and then did not
                // finish. Open it as it actually is and redo the second
                // half with the very same key.
                tracing::warn!(error = %e, "the stored database key was refused; retrying unencrypted");
                send_parameters(handle, bootstrap, "")
                    .await
                    .map_err(|e| refusal(KeySource::Stored, &e))?;
                Ok(Some(key))
            }
            Err(e) => Err(refusal(KeySource::Stored, &e)),
        },
        Lookup::Absent => {
            send_parameters(handle, bootstrap, "")
                .await
                .map_err(|e| refusal(KeySource::Missing, &e))?;
            match crate::keystore::DatabaseKey::generate() {
                Ok(key) => Ok(Some(key)),
                Err(reason) => {
                    report_unencrypted(bootstrap, reason);
                    Ok(None)
                }
            }
        }
        Lookup::Unavailable(problem, reason) => {
            if let Err(e) = send_parameters(handle, bootstrap, "").await {
                tracing::warn!(%reason, "the password store could not give the database key");
                return Err(refusal(KeySource::Unreadable(problem), &e));
            }
            report_unencrypted(bootstrap, reason);
            Ok(None)
        }
    }
}

/// The user's "Try again" after a refused open, as the session rings it.
///
/// `notify_waiters`, which wakes the waiting [`retry_requested`] and stores
/// nothing. `notify_one` stored a permit whenever nobody was waiting — the
/// second click of a double click, or a click while an open was still in
/// flight — and the *next* refusal consumed it at once and retried with
/// nobody asking. Only a click made while a refusal stands answers it.
pub(crate) fn request_database_retry(retry: &tokio::sync::Notify) {
    retry.notify_waiters();
}

/// Waits for the user to ask for another attempt at opening the database.
/// `false` once the client has closed instead — the account was set aside,
/// or the application is quitting.
///
/// `retry` is created before the refusal is published, so a press the
/// moment the refusal is on screen is not missed: a `Notified` receives
/// [`request_database_retry`] from the moment it exists.
async fn retry_requested(
    bootstrap: &BootstrapConfig,
    mut retry: std::pin::Pin<&mut tokio::sync::futures::Notified<'_>>,
) -> bool {
    let mut auth = bootstrap.auth_rx.clone();
    loop {
        if *auth.borrow_and_update() == AuthState::Closed {
            return false;
        }
        tokio::select! {
            _ = retry.as_mut() => return true,
            changed = auth.changed() => {
                if changed.is_err() {
                    return false;
                }
            }
        }
    }
}

/// The options every client starts with, sent before the parameters.
///
/// Sent, never awaited. Until `setTdlibParameters` has opened the database,
/// TDLib parks a `setOption` unanswered (`Td::run_request` queues it as a
/// pre-authentication request; `Td::init` runs it), so waiting for these
/// answers first waits forever — every account stuck before sign-in, with
/// nothing logged. They must still *arrive* first: `Td::init` applies the
/// queued options before the managers and the MTProto header are built, while
/// one arriving after the parameters waits until those exist.
/// `send_detached` puts each on the wire before it returns, so the order of
/// these calls is the order TDLib sees.
fn send_initial_options(handle: &TdHandle) {
    for (name, value) in [
        (
            "online",
            json!({"@type": "optionValueBoolean", "value": false}),
        ),
        (
            "use_pfs",
            json!({"@type": "optionValueBoolean", "value": true}),
        ),
        (
            "notification_group_count_max",
            json!({"@type": "optionValueInteger", "value": 25}),
        ),
    ] {
        handle.send_detached(json!({"@type": "setOption", "name": name, "value": value}));
    }
}

/// Tells Telegram which language the user reads: the one Lingram's own
/// interface is in (`tg_i18n::current`).
///
/// TDLib puts `lang_pack` and `lang_code` into `initConnection` only once
/// `localization_target` is set (`MtprotoHeader.cpp`); without them the
/// server has nothing but `system_language_code`. With them, bots are told
/// the user's language, and country names, emoji keyword search and
/// Telegram's own service texts follow it.
///
/// The target is `tdesktop`, Telegram Desktop's language pack: the official
/// desktop client, on the same platform as this one, with a pack for every
/// language `tg-i18n` has. TDLib checks only that the name is letters and
/// underscores. Setting it makes TDLib fetch that target's string table for
/// the language once; Lingram never reads those strings (its own are
/// `tg-i18n`'s), so the table is kept in one database file shared by every
/// account rather than fetched again at every start. TDLib reads all
/// three options when it is initialized, so they go before
/// `setTdlibParameters`, and like every request before it they are sent,
/// never awaited.
fn send_language_options(handle: &TdHandle, bootstrap: &BootstrapConfig) {
    let database = std::path::Path::new(&bootstrap.database_directory)
        .parent()
        .map(|base| {
            base.join("language-packs.sqlite")
                .to_string_lossy()
                .into_owned()
        });
    let options = [
        ("language_pack_database_path", database),
        ("localization_target", Some("tdesktop".to_owned())),
        ("language_pack_id", Some(tg_i18n::current().to_owned())),
    ];
    for (name, value) in options {
        let Some(value) = value else { continue };
        handle.send_detached(json!({
            "@type": "setOption",
            "name": name,
            "value": {"@type": "optionValueString", "value": value},
        }));
    }
}

/// The language code TDLib is given, from `LANG` (`tr_TR.UTF-8` gives `tr`).
/// TDLib refuses an empty one, which would read as a database that will not
/// open, so `LANG` set but empty, or of a shape with no language in front
/// (`.UTF-8`, `C`, `POSIX`), falls back to English like an unset one.
fn system_language_code(lang: Option<&str>) -> String {
    lang.and_then(|lang| lang.split(['_', '.', '@']).next())
        .filter(|code| !code.is_empty() && *code != "C" && *code != "POSIX")
        .unwrap_or("en")
        .to_owned()
}

async fn send_parameters(
    handle: &TdHandle,
    bootstrap: &BootstrapConfig,
    encryption_key: &str,
) -> Result<(), td_client::TdError> {
    // The database key and the API hash travel in this request: it is
    // serialized into a wiped buffer, as passwords are (invariant 86).
    handle
        .send_secret(json!({
            "@type": "setTdlibParameters",
            "use_test_dc": bootstrap.use_test_dc,
            "database_directory": bootstrap.database_directory,
            "files_directory": "",
            "database_encryption_key": encryption_key,
            "use_file_database": true,
            "use_chat_info_database": true,
            "use_message_database": true,
            "use_secret_chats": true,
            "api_id": bootstrap.api_id,
            "api_hash": bootstrap.api_hash,
            "system_language_code": system_language_code(std::env::var("LANG").ok().as_deref()),
            "device_model": "Desktop",
            "system_version": "Linux",
            "application_version": env!("CARGO_PKG_VERSION"),
        }))
        .await
        .map(drop)
}

/// Waits for this client to reach [`AuthState::Ready`].
///
/// `false` means it never will: the client closed, or its reducer is gone.
/// Every other state is a step on the way there, including the sign-in
/// screen, which is where a newly added account sits for as long as the user
/// takes to type a phone number.
async fn authorized(mut auth: watch::Receiver<AuthState>) -> bool {
    loop {
        // Scoped: the borrow must not be held across the await below.
        let state = auth.borrow_and_update().clone();
        match state {
            AuthState::Ready => return true,
            AuthState::Closed => return false,
            _ => {}
        }
        if auth.changed().await.is_err() {
            return false;
        }
    }
}

fn report_unencrypted(bootstrap: &BootstrapConfig, reason: String) {
    tracing::warn!(%reason, "the message database is not encrypted at rest");
    let _ = bootstrap
        .protection_tx
        .send(StorageProtection::Unencrypted(reason));
}

/// Forgets everything a closed client's session mirrored: the store and the
/// message cache with it. The cache holds whole messages, secret-chat
/// bodies included, and `Session::cached_message` keeps answering from it
/// for as long as the session object lives.
fn forget_mirrors(writer: &StoreWriter, messages: &std::sync::Mutex<MessageCache>) {
    writer.clear();
    *messages.lock_unpoisoned() = MessageCache::default();
}

/// The identifier an update's event is keyed by, when no store write vets
/// it first. TDLib serializes every field, so a missing or zero one is an
/// update of a shape this client does not know: named in the log and
/// dropped, rather than published as news about chat, message or topic 0.
fn event_key(update: &Value, field: &str, ty: &str) -> Option<i64> {
    let key = update[field].as_i64().filter(|key| *key != 0);
    if key.is_none() {
        tracing::warn!(update = %ty, field, "an update without its identifier was dropped");
    }
    key
}

/// The chat and message an update about one message names, as
/// [`event_key`]s: the history event it becomes is keyed by both.
fn message_key(update: &Value, ty: &str) -> Option<(ChatId, MessageId)> {
    Some((
        event_key(update, "chat_id", ty)?,
        event_key(update, "message_id", ty)?,
    ))
}

fn merge_positions(chat: &mut Chat, positions: &[ChatPosition]) {
    for position in positions {
        chat.positions.retain(|p| p.list != position.list);
        if position.order != 0 {
            chat.positions.push(*position);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use td_client::TdRuntime;

    use super::*;
    use crate::events::{EventFilter, Subscription};
    use crate::store::Store;

    /// Everything below is answered locally by TDLib; opening an empty
    /// database takes milliseconds. Past this, a request is stuck.
    const PATIENCE: Duration = Duration::from_secs(15);

    /// The sign-in screen is not a failure to authorize, it is the wait. A
    /// newly added account sits there for as long as the user takes to type a
    /// phone number, and the migration has to still be there afterwards —
    /// giving up would leave that account's database unencrypted for good.
    #[tokio::test]
    async fn the_migration_waits_through_the_sign_in_screen() {
        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitPhoneNumber);
        let waiting = tokio::spawn(authorized(auth_rx));

        auth_tx.send_replace(AuthState::WaitRegistration);
        tokio::task::yield_now().await;
        assert!(
            !waiting.is_finished(),
            "it gave up before the user signed in"
        );

        auth_tx.send_replace(AuthState::Ready);
        assert!(
            tokio::time::timeout(PATIENCE, waiting)
                .await
                .expect("the wait never ended")
                .expect("the wait task panicked"),
            "signing in did not release the migration"
        );
    }

    /// Both ways a client can stop existing. Waiting forever on either would
    /// hold the bootstrap task — and the key it is carrying — for the life of
    /// the process.
    #[tokio::test]
    async fn a_client_that_goes_away_never_migrates() {
        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitPhoneNumber);
        auth_tx.send_replace(AuthState::Closed);
        assert!(!authorized(auth_rx).await);

        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitPhoneNumber);
        drop(auth_tx);
        assert!(!authorized(auth_rx).await);
    }

    /// A message dropped and cached again — a re-delivered update, a retried
    /// send — keeps one place in the eviction order. Its old place used to
    /// stay behind and, reaching the front, evict the new copy early.
    #[test]
    fn a_message_cached_again_is_evicted_in_its_own_turn() {
        let mut cache = MessageCache::default();
        cache.insert(test_message(1, 0, 7, false));
        cache.remove(1, 1);
        cache.insert(test_message(1, 0, 7, false));
        for id in 2..=MESSAGE_CACHE_CAP as MessageId {
            cache.insert(test_message(id, 0, 7, false));
        }
        assert!(
            cache.get(1, 1).is_some(),
            "evicted by the place it held before"
        );

        // Now it is the oldest, and the next one in takes its place.
        cache.insert(test_message(
            MESSAGE_CACHE_CAP as MessageId + 1,
            0,
            7,
            false,
        ));
        assert!(cache.get(1, 1).is_none());
        assert!(cache.get(1, 2).is_some());

        // The same for a removal of several at once: one of them cached
        // again keeps its turn while two newer ones arrive behind it.
        cache.remove_all(1, &[2, 3, 4]);
        assert!(cache.get(1, 3).is_none());
        cache.insert(test_message(3, 0, 7, false));
        for id in [5000, 5001] {
            cache.insert(test_message(id, 0, 7, false));
        }
        assert!(
            cache.get(1, 3).is_some(),
            "evicted by the place it held before the removal"
        );
    }

    /// A closed client's messages go with its store: the cache holds whole
    /// payloads, secret-chat bodies included, and the session keeps
    /// answering from it while the object lives.
    #[test]
    fn a_closed_client_forgets_its_cached_messages() {
        let (_, writer) = StoreWriter::for_test();
        let messages = std::sync::Mutex::new(MessageCache::default());
        messages
            .lock_unpoisoned()
            .insert(test_message(1, 0, 7, false));
        writer.upsert_chat(Chat::parse(&json!({
            "@type": "chat",
            "id": 1,
            "type": {"@type": "chatTypePrivate", "user_id": 7},
            "title": "Alice",
        })));

        forget_mirrors(&writer, &messages);

        let mut cache = messages.lock_unpoisoned();
        assert!(cache.get(1, 1).is_none());
        // Nothing of the old cache is left to take a turn from what the next
        // session caches: a full cache's worth keeps its first message.
        for id in 1..=MESSAGE_CACHE_CAP as MessageId {
            cache.insert(test_message(id, 0, 7, false));
        }
        assert!(cache.get(1, 1).is_some(), "evicted by a forgotten message");
        assert!(writer.store.chat(1).is_none());
    }

    /// TDLib refuses an empty language code, which reads as a database that
    /// will not open.
    #[test]
    fn the_language_code_is_never_empty() {
        assert_eq!(system_language_code(Some("tr_TR.UTF-8")), "tr");
        assert_eq!(system_language_code(Some("de")), "de");
        assert_eq!(system_language_code(Some("sr@latin")), "sr");
        for odd in [
            None,
            Some(""),
            Some(".UTF-8"),
            Some("_US"),
            Some("C"),
            Some("POSIX"),
        ] {
            assert_eq!(system_language_code(odd), "en", "{odd:?}");
        }
    }

    /// An update whose identifiers are missing is not news about chat,
    /// message or topic 0.
    #[test]
    fn an_update_without_its_identifiers_is_keyed_by_nothing() {
        let topic = json!({"chat_id": 5, "forum_topic_id": 3});
        assert_eq!(event_key(&topic, "chat_id", "updateForumTopic"), Some(5));
        assert_eq!(
            event_key(&topic, "forum_topic_id", "updateForumTopic"),
            Some(3)
        );
        assert_eq!(
            event_key(&json!({"chat_id": 5}), "forum_topic_id", "updateForumTopic"),
            None
        );
        assert_eq!(
            event_key(&json!({"chat_id": 0}), "chat_id", "updateChatAction"),
            None
        );

        assert_eq!(
            message_key(
                &json!({"chat_id": 5, "message_id": 9}),
                "updateMessageEdited"
            ),
            Some((5, 9))
        );
        assert_eq!(
            message_key(&json!({"chat_id": 5}), "updateMessageEdited"),
            None
        );
        assert_eq!(
            message_key(&json!({"message_id": 9}), "updateMessageEdited"),
            None
        );
    }

    /// A reducer whose requests never reach TDLib (each is refused at
    /// once), with a subscriber to every event it publishes.
    struct Harness {
        reducer: Reducer,
        events: Subscription,
        auth_rx: watch::Receiver<AuthState>,
    }

    fn harness() -> Harness {
        let (_, writer) = StoreWriter::for_test();
        let hub = EventHub::default();
        let events = hub.subscribe(EventFilter::All);
        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitPhoneNumber);
        let reducer = Reducer {
            writer,
            hub,
            auth_tx,
            connection_tx: watch::channel(ConnectionState::Connecting).0,
            handle: TdHandle::refusing(),
            bootstrap: bootstrap(auth_rx.clone()),
            messages: Arc::default(),
            logged_out: Arc::default(),
        };
        Harness {
            reducer,
            events,
            auth_rx,
        }
    }

    impl Harness {
        /// Applies one update and returns what it published, in order.
        fn apply(&mut self, update: Value) -> Vec<SemanticEvent> {
            self.reducer.apply(&update);
            std::iter::from_fn(|| self.events.try_recv().ok()).collect()
        }

        fn store(&self) -> &Store {
            &self.reducer.writer.store
        }
    }

    fn secret_chat_row(chat_id: ChatId, secret_chat_id: i32) -> Value {
        json!({
            "@type": "updateNewChat",
            "chat": {
                "@type": "chat",
                "id": chat_id,
                "type": {"@type": "chatTypeSecret", "secret_chat_id": secret_chat_id, "user_id": 7},
                "title": "Bob",
                "positions": [{
                    "@type": "chatPosition",
                    "list": {"@type": "chatListMain"},
                    "order": "100",
                    "is_pinned": false,
                }],
            },
        })
    }

    fn secret_chat_update(id: i32, state: &str) -> Value {
        json!({
            "@type": "updateSecretChat",
            "secret_chat": {
                "@type": "secretChat",
                "id": id,
                "user_id": 7,
                "state": {"@type": state},
                "is_outbound": true,
                "key_hash": "",
                "layer": 0,
            },
        })
    }

    /// `updateSecretChat` names a secret chat, which no consumer knows: what
    /// is published names the chat, after the store holds the new state.
    #[test]
    fn a_secret_chat_update_is_published_under_its_chat() {
        let mut harness = harness();
        harness.apply(secret_chat_row(-40, 9));

        let events = harness.apply(secret_chat_update(9, "secretChatStateReady"));
        assert!(
            events.contains(&SemanticEvent::ChatUpdated { chat_id: -40 }),
            "{events:?}"
        );
        assert!(
            events.iter().any(|event| matches!(
                event,
                SemanticEvent::ChatListChanged {
                    chat_id: -40,
                    kind: ChatListChangeKind::Updated,
                    ..
                }
            )),
            "{events:?}"
        );
        assert!(
            events.iter().all(|event| event.chat_id() == Some(-40)),
            "{events:?}"
        );
        assert_eq!(
            harness.store().secret_chat(9).map(|secret| secret.state),
            Some(SecretChatState::Ready)
        );

        // The same state again changes nothing, and says nothing.
        assert_eq!(
            harness.apply(secret_chat_update(9, "secretChatStateReady")),
            []
        );
        // A secret chat whose chat is not known yet is kept, and announced
        // to nobody: there is no chat to name.
        assert_eq!(
            harness.apply(secret_chat_update(10, "secretChatStatePending")),
            []
        );
        assert!(harness.store().secret_chat(10).is_some());
    }

    fn notification(id: i32) -> Value {
        json!({"@type": "notification", "id": id, "date": 0, "is_silent": false,
               "type": {"@type": "notificationTypeNewSecretChat"}})
    }

    /// The notification mirror follows TDLib's groups: added and removed
    /// ones are published one by one, a notification of a group the reducer
    /// does not know is dropped, and a full snapshot replaces the mirror and
    /// says which ones went.
    #[test]
    fn notifications_follow_their_groups_and_snapshots() {
        let mut harness = harness();
        let key = |id| NotificationKey { group_id: 5, id };
        let events = harness.apply(json!({
            "@type": "updateNotificationGroup",
            "notification_group_id": 5,
            "type": {"@type": "notificationGroupTypeSecretChat"},
            "chat_id": -40,
            "added_notifications": [notification(1), notification(2)],
            "removed_notification_ids": [],
        }));
        assert_eq!(
            events,
            [1, 2].map(|id| SemanticEvent::NotificationChanged {
                key: key(id),
                removed: false
            })
        );
        assert!(harness.store().notification(key(2)).is_some());

        let events = harness.apply(json!({
            "@type": "updateNotificationGroup",
            "notification_group_id": 5,
            "type": {"@type": "notificationGroupTypeSecretChat"},
            "chat_id": -40,
            "added_notifications": [],
            "removed_notification_ids": [1],
        }));
        assert_eq!(
            events,
            [SemanticEvent::NotificationChanged {
                key: key(1),
                removed: true
            }]
        );
        assert!(harness.store().notification(key(1)).is_none());

        // A notification of a group nobody reported is dropped.
        let events = harness.apply(json!({
            "@type": "updateNotification",
            "notification_group_id": 6,
            "notification": notification(9),
        }));
        assert_eq!(events, []);
        assert!(harness
            .store()
            .notification(NotificationKey { group_id: 6, id: 9 })
            .is_none());

        // The snapshot holds only notification 3: 2 went, 3 is active.
        let events = harness.apply(json!({
            "@type": "updateActiveNotifications",
            "groups": [{
                "@type": "notificationGroup",
                "id": 5,
                "type": {"@type": "notificationGroupTypeSecretChat"},
                "chat_id": -40,
                "total_count": 1,
                "notifications": [notification(3)],
            }],
        }));
        assert_eq!(
            events,
            [SemanticEvent::NotificationsSynchronized {
                removed: vec![key(2)],
                active: vec![key(3)],
            }]
        );
        assert!(harness.store().notification(key(2)).is_none());
        assert!(harness.store().notification(key(3)).is_some());
        assert!(harness.store().notifications_synchronized());
    }

    fn auth(state: &str) -> Value {
        json!({"@type": "updateAuthorizationState", "authorization_state": {"@type": state}})
    }

    /// A sign-out is the one `Closed` that came after `LoggingOut`. The auth
    /// watch keeps only its latest value, so the reducer, which sees every
    /// state, records it for good; and a closed client forgets what it
    /// mirrored either way.
    #[test]
    fn a_log_out_is_remembered_past_the_close_that_follows_it() {
        let mut harness = harness();
        harness.apply(secret_chat_row(-40, 9));
        harness
            .reducer
            .messages
            .lock_unpoisoned()
            .insert(test_message(1, 0, 7, false));

        harness.apply(auth("authorizationStateLoggingOut"));
        harness.apply(auth("authorizationStateClosed"));
        assert!(harness
            .reducer
            .logged_out
            .load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(*harness.auth_rx.borrow(), AuthState::Closed);
        assert!(harness.store().chat(-40).is_none());
        assert!(harness
            .reducer
            .messages
            .lock_unpoisoned()
            .get(1, 1)
            .is_none());

        // A close with no log-out before it is the client stopping.
        let mut harness = self::harness();
        harness.apply(auth("authorizationStateClosing"));
        harness.apply(auth("authorizationStateClosed"));
        assert!(!harness
            .reducer
            .logged_out
            .load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(*harness.auth_rx.borrow(), AuthState::Closed);
    }

    /// The reducer's task ends at `Closed`, whatever follows it.
    #[tokio::test]
    async fn the_reducer_stops_at_the_close() {
        let harness = harness();
        let (updates_tx, updates) = mpsc::unbounded_channel();
        updates_tx
            .send(auth("authorizationStateClosed"))
            .expect("queued");
        updates_tx.send(secret_chat_row(-40, 9)).expect("queued");
        let store = Arc::clone(&harness.reducer.writer.store);
        tokio::time::timeout(PATIENCE, run(harness.reducer, updates))
            .await
            .expect("the reducer kept running after the close");
        assert!(
            store.chat(-40).is_none(),
            "an update after the close was applied"
        );
    }

    /// Consumers re-read the store when an event arrives, so every event
    /// must find the store already holding what it announces.
    #[test]
    fn every_event_finds_the_store_already_written() {
        let mut harness = harness();
        let events = harness.apply(json!({
            "@type": "updateNewChat",
            "chat": {"@type": "chat", "id": 3, "type": {"@type": "chatTypePrivate", "user_id": 3},
                     "title": "Ann"},
        }));
        assert_eq!(events, [SemanticEvent::ChatUpdated { chat_id: 3 }]);
        assert!(harness.store().chat(3).is_some());

        let events =
            harness.apply(json!({"@type": "updateChatTitle", "chat_id": 3, "title": "Anna"}));
        assert!(
            events.contains(&SemanticEvent::ChatUpdated { chat_id: 3 }),
            "{events:?}"
        );
        assert_eq!(
            harness.store().chat(3).map(|chat| chat.title),
            Some("Anna".to_owned())
        );

        let events = harness.apply(json!({
            "@type": "updateUser",
            "user": {"@type": "user", "id": 3, "first_name": "Anna", "last_name": "",
                     "type": {"@type": "userTypeRegular"}, "status": {"@type": "userStatusEmpty"}},
        }));
        assert!(
            events.contains(&SemanticEvent::UserUpdated { user_id: 3 }),
            "{events:?}"
        );
        assert_eq!(
            harness.store().user(3).map(|user| user.first_name),
            Some("Anna".to_owned())
        );

        // A deletion TDLib makes only from its cache is no news and leaves
        // the message cache alone.
        harness.reducer.messages.lock_unpoisoned().insert(Message {
            chat_id: 3,
            ..test_message(5, 0, 3, false)
        });
        let events = harness.apply(json!({
            "@type": "updateDeleteMessages", "chat_id": 3, "message_ids": [5],
            "is_permanent": false, "from_cache": true,
        }));
        assert_eq!(events, []);
        assert!(harness
            .reducer
            .messages
            .lock_unpoisoned()
            .get(3, 5)
            .is_some());
        let events = harness.apply(json!({
            "@type": "updateDeleteMessages", "chat_id": 3, "message_ids": [5],
            "is_permanent": true, "from_cache": false,
        }));
        assert_eq!(
            events,
            [SemanticEvent::HistoryChanged {
                chat_id: 3,
                change: HistoryChange::Deleted(vec![5])
            }]
        );
        assert!(harness
            .reducer
            .messages
            .lock_unpoisoned()
            .get(3, 5)
            .is_none());
    }

    fn text_message(chat_id: ChatId, id: MessageId) -> Value {
        json!({
            "@type": "message", "id": id, "chat_id": chat_id,
            "sender_id": {"@type": "messageSenderUser", "user_id": 3},
            "date": 1_700_000_000, "is_outgoing": false,
            "content": {"@type": "messageText",
                        "text": {"@type": "formattedText", "text": "hi", "entities": []}},
        })
    }

    /// Every update the reducer handles reaches the store and is published:
    /// none is dropped on the way, which a consumer re-reading the store
    /// would never notice.
    #[test]
    fn every_update_kind_is_written_and_published() {
        let mut harness = harness();
        harness.apply(json!({
            "@type": "updateNewChat",
            "chat": {"@type": "chat", "id": 3, "type": {"@type": "chatTypePrivate", "user_id": 3},
                     "title": "Ann"},
        }));
        harness.apply(json!({
            "@type": "updateNewChat",
            "chat": {"@type": "chat", "id": -100,
                     "type": {"@type": "chatTypeSupergroup", "supergroup_id": 11, "is_channel": false},
                     "title": "Club"},
        }));
        harness.apply(json!({
            "@type": "updateNewChat",
            "chat": {"@type": "chat", "id": -12,
                     "type": {"@type": "chatTypeBasicGroup", "basic_group_id": 12},
                     "title": "Team"},
        }));
        harness.apply(json!({
            "@type": "updateUser",
            "user": {"@type": "user", "id": 3, "first_name": "Ann", "last_name": "",
                     "type": {"@type": "userTypeRegular"}, "status": {"@type": "userStatusEmpty"}},
        }));
        harness.apply(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup", "id": 11,
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0}}}),
        );
        harness.apply(
            json!({"@type": "updateBasicGroup", "basic_group": {"@type": "basicGroup", "id": 12,
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0}}}),
        );
        harness.apply(
            json!({"@type": "updateNotificationGroup", "notification_group_id": 16,
            "type": {"@type": "notificationGroupTypeMessages"}, "chat_id": 3,
            "notification_settings_chat_id": 3, "notification_sound_id": "0", "total_count": 0,
            "added_notifications": [], "removed_notification_ids": []}),
        );
        let main = json!({"@type": "chatPosition", "list": {"@type": "chatListMain"},
                          "order": "10", "is_pinned": false});
        let mut failed = text_message(3, 62);
        failed["sending_state"] = json!({"@type": "messageSendingStateFailed",
            "error": {"@type": "error", "code": 420, "message": "FLOOD"}, "can_retry": false});
        let updates = [
            json!({"@type": "updateNotification", "notification_group_id": 16,
                   "notification": {"@type": "notification", "id": 1, "date": 0, "is_silent": false,
                                    "type": {"@type": "notificationTypeNewSecretChat"}}}),
            json!({"@type": "updateChatFolders", "chat_folders": [], "main_chat_list_position": 0,
                   "are_tags_enabled": false}),
            json!({"@type": "updateChatPhoto", "chat_id": 3, "photo": {"@type": "chatPhotoInfo",
                   "small": {"@type": "file", "id": 40}, "big": {"@type": "file", "id": 41}}}),
            json!({"@type": "updateChatPosition", "chat_id": 3, "position": main}),
            json!({"@type": "updateChatLastMessage", "chat_id": 3,
                   "last_message": text_message(3, 50), "positions": [main]}),
            json!({"@type": "updateChatDraftMessage", "chat_id": 3, "positions": [main],
                   "draft_message": {"@type": "draftMessage", "date": 1,
                       "input_message_text": {"@type": "inputMessageText",
                           "text": {"@type": "formattedText", "text": "draft", "entities": []}}}}),
            json!({"@type": "updateChatReadInbox", "chat_id": 3, "last_read_inbox_message_id": 50,
                   "unread_count": 2}),
            json!({"@type": "updateChatReadOutbox", "chat_id": 3, "last_read_outbox_message_id": 50}),
            json!({"@type": "updateChatUnreadMentionCount", "chat_id": 3, "unread_mention_count": 2}),
            json!({"@type": "updateChatUnreadReactionCount", "chat_id": 3, "unread_reaction_count": 2}),
            json!({"@type": "updateMessageMentionRead", "chat_id": 3, "message_id": 50,
                   "unread_mention_count": 1}),
            json!({"@type": "updateMessageUnreadReactions", "chat_id": 3, "message_id": 50,
                   "unread_reactions": [], "unread_reaction_count": 1}),
            json!({"@type": "updateChatNotificationSettings", "chat_id": 3,
                   "notification_settings": {"@type": "chatNotificationSettings",
                       "use_default_mute_for": false, "mute_for": 3600}}),
            json!({"@type": "updateScopeNotificationSettings",
                   "scope": {"@type": "notificationSettingsScopeGroupChats"},
                   "notification_settings": {"@type": "scopeNotificationSettings", "mute_for": 3600}}),
            json!({"@type": "updateChatIsMarkedAsUnread", "chat_id": 3, "is_marked_as_unread": true}),
            json!({"@type": "updateChatPermissions", "chat_id": -100,
                   "permissions": {"@type": "chatPermissions", "can_send_basic_messages": false}}),
            json!({"@type": "updateChatActionBar", "chat_id": 3,
                   "action_bar": {"@type": "chatActionBarReportSpam", "can_unarchive": false}}),
            json!({"@type": "updateChatBlockList", "chat_id": 3,
                   "block_list": {"@type": "blockListMain"}}),
            json!({"@type": "updateForumTopicInfo", "info": {"@type": "forumTopicInfo",
                   "chat_id": -100, "forum_topic_id": 7, "name": "News"}}),
            json!({"@type": "updateChatViewAsTopics", "chat_id": -100, "view_as_topics": true}),
            json!({"@type": "updateChatMessageAutoDeleteTime", "chat_id": 3,
                   "message_auto_delete_time": 86400}),
            json!({"@type": "updateUserFullInfo", "user_id": 3, "user_full_info": {
                   "@type": "userFullInfo", "has_restricted_voice_and_video_note_messages": true}}),
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup", "id": 11,
                   "status": {"@type": "chatMemberStatusLeft"}}}),
            json!({"@type": "updateBasicGroup", "basic_group": {"@type": "basicGroup", "id": 12,
                   "status": {"@type": "chatMemberStatusLeft"}}}),
            json!({"@type": "updateUserStatus", "user_id": 3,
                   "status": {"@type": "userStatusOnline", "expires": 1}}),
            json!({"@type": "updateChatOnlineMemberCount", "chat_id": -100, "online_member_count": 4}),
            json!({"@type": "updateChatAction", "chat_id": 3,
                   "sender_id": {"@type": "messageSenderUser", "user_id": 3},
                   "action": {"@type": "chatActionTyping"}}),
            json!({"@type": "updateFile", "file": {"@type": "file", "id": 40, "size": 10}}),
            json!({"@type": "updateCall", "call": {"@type": "call", "id": 14, "user_id": 3,
                   "state": {"@type": "callStateReady"}}}),
            json!({"@type": "updateGroupCall", "group_call": {"@type": "groupCall", "id": 15}}),
            json!({"@type": "updateGroupCallParticipant", "group_call_id": 15,
                   "participant": {"@type": "groupCallParticipant",
                       "participant_id": {"@type": "messageSenderUser", "user_id": 3}, "order": "1"}}),
            json!({"@type": "updateChatVideoChat", "chat_id": -100,
                   "video_chat": {"@type": "videoChat", "group_call_id": 15, "has_participants": true}}),
            json!({"@type": "updateNewCallSignalingData", "call_id": 14, "data": "AQ=="}),
            json!({"@type": "updateNewMessage", "message": text_message(3, 60)}),
            json!({"@type": "updateMessageIsPinned", "chat_id": 3, "message_id": 60, "is_pinned": true}),
            json!({"@type": "updateMessageInteractionInfo", "chat_id": 3, "message_id": 60,
                   "interaction_info": {"@type": "messageInteractionInfo", "view_count": 5}}),
            json!({"@type": "updateMessageSendSucceeded", "message": text_message(3, 70),
                   "old_message_id": 61}),
            json!({"@type": "updateMessageSendFailed", "message": failed,
                   "old_message_id": 61, "error": {"@type": "error", "code": 400, "message": "NO"}}),
            json!({"@type": "updateMessageContent", "chat_id": 3, "message_id": 60,
                   "new_content": {"@type": "messageText",
                       "text": {"@type": "formattedText", "text": "edited", "entities": []}}}),
            json!({"@type": "updateMessageContentOpened", "chat_id": 3, "message_id": 60}),
        ];
        use crate::events::{ChatListChangeKind, HistoryChange as Change};
        use crate::types::{ChatListKey, NotificationKey};
        use SemanticEvent::*;
        let row = |chat_id| ChatListChanged {
            list: ChatListKey::Main,
            chat_id,
            kind: ChatListChangeKind::Updated,
        };
        let chat = |chat_id| ChatUpdated { chat_id };
        let history = |change| HistoryChanged { chat_id: 3, change };
        let expected: [Vec<SemanticEvent>; 40] = [
            vec![NotificationChanged {
                key: NotificationKey {
                    group_id: 16,
                    id: 1,
                },
                removed: false,
            }],
            vec![ChatFoldersChanged],
            vec![chat(3)],
            vec![ChatListChanged {
                list: ChatListKey::Main,
                chat_id: 3,
                kind: ChatListChangeKind::Moved,
            }],
            vec![row(3)],
            vec![row(3), chat(3)],
            vec![row(3)],
            vec![history(Change::OutboxReadStateChanged {
                previous: 0,
                current: 50,
            })],
            vec![row(3)],
            vec![row(3)],
            vec![row(3)],
            vec![row(3)],
            vec![row(3)],
            // The group scope's chats are in no list here: nothing to redraw.
            vec![],
            vec![row(3)],
            vec![chat(-100)],
            vec![chat(3)],
            vec![row(3), chat(3)],
            vec![TopicUpdated {
                chat_id: -100,
                topic_id: 7,
            }],
            vec![chat(-100)],
            vec![chat(3)],
            vec![row(3), chat(3)],
            vec![chat(-100)],
            vec![chat(-12)],
            vec![row(3), chat(3), UserUpdated { user_id: 3 }],
            vec![chat(-100)],
            vec![chat(3)],
            vec![FileUpdated { file_id: 40 }],
            vec![CallUpdated { call_id: 14 }],
            vec![GroupCallUpdated { group_call_id: 15 }],
            vec![GroupCallParticipantsChanged { group_call_id: 15 }],
            vec![chat(-100)],
            vec![CallSignalingData {
                call_id: 14,
                sequence: 1,
            }],
            vec![history(Change::NewMessage(60))],
            vec![history(Change::Edited(60))],
            vec![history(Change::Edited(60))],
            vec![history(Change::SendSucceeded {
                old_id: 61,
                new_id: 70,
            })],
            // The message's own failure, not the update's summary, is told.
            vec![history(Change::SendFailed {
                old_id: 61,
                new_id: 62,
                error: "FLOOD".into(),
                can_retry: false,
            })],
            vec![history(Change::Edited(60))],
            vec![history(Change::Edited(60))],
        ];
        for (update, expected) in updates.into_iter().zip(expected) {
            let kind = update["@type"].as_str().unwrap_or("").to_owned();
            assert_eq!(harness.apply(update), expected, "{kind}");
        }
        // Two kinds publish nothing and are read where they are kept.
        harness.apply(json!({"@type": "updateConnectionState",
                             "state": {"@type": "connectionStateReady"}}));
        assert_eq!(
            *harness.reducer.connection_tx.borrow(),
            ConnectionState::Ready
        );
        harness.apply(json!({"@type": "updateOption", "name": "my_id",
                             "value": {"@type": "optionValueInteger", "value": "777"}}));
        let store = harness.store();
        assert_eq!(store.my_id(), 777);
        assert!(store.scope_is_muted(crate::account::NotificationScope::Group));
        assert_eq!(store.file(40).map(|file| file.size), Some(10));
        assert!(store.call(14).is_some() && store.group_call(15).is_some());
        assert_eq!(store.group_call_participants(15).len(), 1);
        assert_eq!(store.chat_id_for_group_call(15), Some(-100));
        let ann = store.chat(3).expect("the chat");
        assert_eq!(ann.last_read_inbox_message_id, 50);
        assert_eq!(ann.unread_count, 2);
        assert!(ann.is_marked_as_unread && ann.is_blocked());
        assert_eq!(ann.message_auto_delete_time, 86400);
        assert!(!store.send_rights(-100).text);
        assert!(harness
            .reducer
            .messages
            .lock_unpoisoned()
            .get(3, 60)
            .is_some());
    }

    fn bootstrap(auth_rx: watch::Receiver<AuthState>) -> BootstrapConfig {
        BootstrapConfig {
            api_id: 1,
            api_hash: "test".to_owned(),
            database_directory: String::new(),
            use_test_dc: true,
            protection_tx: watch::channel(StorageProtection::Unknown).0,
            database_tx: watch::channel(DatabaseState::Opening).0,
            retry: Arc::default(),
            auth_rx,
        }
    }

    /// The double click on "Try again": the first press answers the
    /// refusal, and the second — which finds nobody waiting — must not be
    /// kept to answer the next refusal before the user has heard it.
    #[tokio::test]
    async fn a_press_with_nobody_waiting_is_not_kept_for_the_next_refusal() {
        let (_auth_tx, auth_rx) = watch::channel(AuthState::WaitTdlibParameters);
        let bootstrap = bootstrap(auth_rx);

        let first = std::pin::pin!(bootstrap.retry.notified());
        let mut waiting = std::pin::pin!(retry_requested(&bootstrap, first));
        // Polled once, so it is parked on the press the way the reducer is.
        assert!(
            poll_once(waiting.as_mut()).await.is_pending(),
            "it retried before anyone pressed"
        );
        request_database_retry(&bootstrap.retry);
        request_database_retry(&bootstrap.retry);
        assert!(waiting.await, "the press was not heard");

        // `notify_waiters` stores no permit for a waiter that came later,
        // so one poll settles it.
        let second = std::pin::pin!(bootstrap.retry.notified());
        let stale = std::pin::pin!(retry_requested(&bootstrap, second));
        assert!(
            poll_once(stale).await.is_pending(),
            "a press from before the refusal retried it"
        );
    }

    /// Polls `future` once and gives back what that poll said.
    async fn poll_once<F: std::future::Future>(
        mut future: std::pin::Pin<&mut F>,
    ) -> std::task::Poll<F::Output> {
        std::future::poll_fn(|context| std::task::Poll::Ready(future.as_mut().poll(context))).await
    }

    /// A press the moment the refusal is published is heard: the wait is
    /// registered before the screen can say why.
    #[tokio::test]
    async fn a_press_right_after_the_refusal_is_heard() {
        let (_auth_tx, auth_rx) = watch::channel(AuthState::WaitTdlibParameters);
        let bootstrap = bootstrap(auth_rx);
        let retry = std::pin::pin!(bootstrap.retry.notified());
        request_database_retry(&bootstrap.retry);
        assert!(
            tokio::time::timeout(PATIENCE, retry_requested(&bootstrap, retry))
                .await
                .expect("the press was lost")
        );
    }

    /// Joins the process-global receive thread and removes the test database
    /// however the test ends. A failed assertion unwinds past anything written
    /// after it, and a failure is exactly when a client is likely still open;
    /// `shutdown_global` closes any such client before it joins.
    struct Teardown {
        /// Dropped after `drop` below has run, so the directory goes once
        /// TDLib has let go of it.
        directory: crate::private_files::Scratch,
    }

    impl Drop for Teardown {
        fn drop(&mut self) {
            TdRuntime::shutdown_global();
        }
    }

    /// A real TDLib client, because the failure is TDLib's queueing rule and
    /// no stand-in would reproduce it: before `setTdlibParameters`, a
    /// `setOption` is held unanswered until the database is open. Waiting for
    /// that answer before sending the parameters is how every account once
    /// sat at start-up forever, with a window and nothing in it.
    ///
    /// The only test in this binary that touches TDLib, so it can end by
    /// joining the process-global receive thread — leaving it running while
    /// the process exits races TDLib's own teardown.
    #[test]
    fn the_start_up_options_do_not_hold_back_the_parameters() {
        let _ = td_client::execute(&json!({
            "@type": "setLogVerbosityLevel",
            "new_verbosity_level": 0,
        }));
        // Declared before the Tokio runtime so it drops after it, with no
        // task left holding a handle when the receive thread is joined.
        let teardown = Teardown {
            directory: crate::private_files::Scratch::new("bootstrap"),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("test runtime");

        runtime.block_on(async {
            let (handle, mut updates) = TdRuntime::global().create_client();
            let (protection_tx, _protection) = watch::channel(StorageProtection::Unknown);
            let (_auth_tx, auth_rx) = watch::channel(AuthState::WaitTdlibParameters);
            let bootstrap = BootstrapConfig {
                api_id: 1,
                api_hash: "test".to_owned(),
                database_directory: teardown.directory.to_string_lossy().into_owned(),
                use_test_dc: true,
                protection_tx,
                database_tx: watch::channel(DatabaseState::Opening).0,
                retry: Arc::default(),
                auth_rx,
            };

            send_initial_options(&handle);
            let opened = tokio::time::timeout(PATIENCE, send_parameters(&handle, &bootstrap, ""))
                .await
                .expect("setTdlibParameters was never answered: something waited for TDLib first");
            opened.expect("TDLib refused the parameters");

            // Sent early is not enough; they have to have been applied.
            let option = tokio::time::timeout(
                PATIENCE,
                handle.send_raw(json!({
                    "@type": "getOption",
                    "name": "notification_group_count_max",
                })),
            )
            .await
            .expect("getOption was never answered")
            .expect("getOption failed");
            let value = &option["value"];
            let count = value
                .as_str()
                .and_then(|text| text.parse::<i64>().ok())
                .or_else(|| value.as_i64());
            assert_eq!(count, Some(25), "the start-up options were not applied");

            // The same client, still unauthorized, pins the other half of the
            // bootstrap's contract: TDLib refuses to re-encrypt the database
            // of a client that has not signed in. This is why
            // `bootstrap_client` waits for `AuthState::Ready` before it sends
            // the request, and it is asserted against a real TDLib because it
            // is TDLib's rule, not this crate's — the exemption lists in
            // `Td.cpp` are the only place it is written down.
            let refused = tokio::time::timeout(
                PATIENCE,
                handle.send_raw(json!({
                    "@type": "setDatabaseEncryptionKey",
                    "new_encryption_key": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
                })),
            )
            .await
            .expect("setDatabaseEncryptionKey was never answered")
            .expect_err("an unauthorized client must not be able to change the database key");
            assert!(
                refused.to_string().contains("401"),
                "expected 401 Unauthorized, got: {refused}"
            );

            close(&handle, &mut updates).await;

            // A database created with a key, then opened without it: the
            // refusal the sign-in screen has to explain, and the retry that
            // `bootstrap_client` offers instead of leaving TDLib waiting. Both
            // are TDLib's behaviour — the exact answer (`TdDb.cpp`) and that a
            // refused client still takes the parameters again (`Td::init`) —
            // so they are pinned against the real thing.
            let encrypted = BootstrapConfig {
                database_directory: teardown
                    .directory
                    .join("encrypted")
                    .to_string_lossy()
                    .into_owned(),
                ..bootstrap.clone()
            };
            let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
            let (handle, mut updates) = TdRuntime::global().create_client();
            tokio::time::timeout(PATIENCE, send_parameters(&handle, &encrypted, key))
                .await
                .expect("setTdlibParameters was never answered")
                .expect("TDLib refused to create an encrypted database");
            close(&handle, &mut updates).await;

            let (handle, mut updates) = TdRuntime::global().create_client();
            let refused = tokio::time::timeout(PATIENCE, send_parameters(&handle, &encrypted, ""))
                .await
                .expect("setTdlibParameters was never answered")
                .expect_err("an encrypted database must not open without its key");
            assert!(
                crate::keystore::is_wrong_key(&refused),
                "expected the wrong-key answer, got: {refused}"
            );
            tokio::time::timeout(PATIENCE, send_parameters(&handle, &encrypted, key))
                .await
                .expect("the second setTdlibParameters was never answered")
                .expect("a refused client must take the parameters again");
            close(&handle, &mut updates).await;
        });
    }

    async fn close(handle: &TdHandle, updates: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) {
        handle
            .send_raw(json!({"@type": "close"}))
            .await
            .expect("close");
        tokio::time::timeout(PATIENCE, async {
            while let Some(update) = updates.recv().await {
                if update["authorization_state"]["@type"] == "authorizationStateClosed" {
                    break;
                }
            }
        })
        .await
        .expect("TDLib never reported the client closed");
    }
}
