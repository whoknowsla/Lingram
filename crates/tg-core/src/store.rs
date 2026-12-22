//! Authoritative per-session state (ADR-3): single writer (the reducer),
//! lock-cheap readers, owned clones out. No lock is ever held across an
//! `.await`; write methods live on `StoreWriter`, which only the reducer owns.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::account::NotificationScope;
use crate::types::*;

/// Lock access that outlives a panic somewhere else.
///
/// A panic while a lock is held poisons it, and `.expect` on every later
/// access then turns that one panic into a panic on every thread that reads
/// the store — the GTK main loop included, where it ends the whole
/// application, every other account with it. The panic itself still ends
/// whatever it happened in (the reducer task, typically); what this keeps is
/// everything that merely *reads* this session's mirror. Every value behind
/// these locks is a plain map of owned clones, so a write cut short leaves a
/// stale entry, never a broken one.
pub(crate) trait RecoverRwLock<T> {
    fn read_unpoisoned(&self) -> RwLockReadGuard<'_, T>;
    fn write_unpoisoned(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T> RecoverRwLock<T> for RwLock<T> {
    fn read_unpoisoned(&self) -> RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_unpoisoned(&self) -> RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// [`RecoverRwLock`] for a `Mutex`, for the best-effort mirrors beside the
/// store (the reducer's message cache).
pub(crate) trait RecoverMutex<T> {
    fn lock_unpoisoned(&self) -> MutexGuard<'_, T>;
}

impl<T> RecoverMutex<T> for Mutex<T> {
    fn lock_unpoisoned(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The ids an update names a chat by, other than the chat's own: the person
/// on the other side, the secret chat, the video chat. Zero is TDLib's
/// "none" and is never indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinkKeys {
    peer: Option<UserId>,
    secret_chat: Option<SecretChatId>,
    group_call: Option<GroupCallId>,
}

impl LinkKeys {
    fn of(chat: &Chat) -> LinkKeys {
        LinkKeys {
            peer: chat.kind.peer_user_id().filter(|id| *id != 0),
            secret_chat: chat.kind.secret_chat_id().filter(|id| *id != 0),
            group_call: chat
                .video_chat
                .map(|video_chat| video_chat.group_call_id)
                .filter(|id| *id != 0),
        }
    }
}

/// Reverse lookups from what an update names to the chats it concerns.
///
/// `updateUserStatus` — one of TDLib's busiest streams — `updateUser`,
/// `updateSecretChat` and `updateGroupCall` name a user, a secret chat or a
/// call, while every consumer keys off the chat. Answering that by scanning
/// every chat ran once per update on the reducer, the one task applying the
/// whole stream. Kept beside `chats` and changed under its write lock, so
/// the two never disagree for the reducer that reads both.
#[derive(Default)]
pub(crate) struct ChatLinks {
    /// Private and secret chats with each person.
    by_peer: HashMap<UserId, Vec<ChatId>>,
    by_secret_chat: HashMap<SecretChatId, ChatId>,
    by_group_call: HashMap<GroupCallId, ChatId>,
}

impl ChatLinks {
    fn relink(&mut self, chat_id: ChatId, old: Option<LinkKeys>, new: LinkKeys) {
        if old == Some(new) {
            return;
        }
        if let Some(old) = old {
            if let Some(peer) = old.peer {
                if let Some(chats) = self.by_peer.get_mut(&peer) {
                    chats.retain(|id| *id != chat_id);
                    if chats.is_empty() {
                        self.by_peer.remove(&peer);
                    }
                }
            }
            if let Some(secret) = old.secret_chat {
                if self.by_secret_chat.get(&secret) == Some(&chat_id) {
                    self.by_secret_chat.remove(&secret);
                }
            }
            if let Some(call) = old.group_call {
                if self.by_group_call.get(&call) == Some(&chat_id) {
                    self.by_group_call.remove(&call);
                }
            }
        }
        if let Some(peer) = new.peer {
            let chats = self.by_peer.entry(peer).or_default();
            if !chats.contains(&chat_id) {
                chats.push(chat_id);
            }
        }
        if let Some(secret) = new.secret_chat {
            self.by_secret_chat.insert(secret, chat_id);
        }
        if let Some(call) = new.group_call {
            self.by_group_call.insert(call, chat_id);
        }
    }
}

/// Ordered chat-list mirror: descending `(order, chat_id)`.
/// `BTreeSet<(i64, i64)>` iterated in reverse
/// gives exactly that: `order` descending, ties broken by chat id descending.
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

    /// 0-based position of a chat in the ordered list.
    pub fn position_of(&self, chat_id: ChatId) -> Option<usize> {
        let order = *self.orders.get(&chat_id)?;
        self.entries
            .iter()
            .rev()
            .position(|&e| e == (order, chat_id))
    }
}

/// The few fields of a chat that send and attach rights are decided from,
/// copied out under the read lock: the rest of a `Chat` — title, photo,
/// draft, last message — is owned data those questions never read.
#[derive(Clone, Copy)]
struct RightsFacts {
    kind: ChatKind,
    supergroup_id: i64,
    basic_group_id: i64,
    permissions: ChatPermissions,
    block_list: Option<BlockList>,
}

impl RightsFacts {
    fn of(chat: &Chat) -> RightsFacts {
        RightsFacts {
            kind: chat.kind,
            supergroup_id: chat.supergroup_id,
            basic_group_id: chat.basic_group_id,
            permissions: chat.permissions,
            block_list: chat.block_list,
        }
    }
}

/// Typed cache of TDLib options that arrive as `updateOption`.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub my_id: UserId,
    pub message_text_length_max: i64,
    pub poll_answer_count_max: i64,
    pub message_caption_length_max: i64,
}

#[derive(Default)]
pub struct Store {
    pub(crate) chats: RwLock<HashMap<ChatId, Chat>>,
    /// Reverse lookups into `chats`; written only under its write lock.
    pub(crate) links: RwLock<ChatLinks>,
    pub(crate) users: RwLock<HashMap<UserId, User>>,
    /// Groups and channels, kept for the member status that decides who may
    /// post (`permissions::send_rights`).
    pub(crate) supergroups: RwLock<HashMap<i64, Supergroup>>,
    pub(crate) basic_groups: RwLock<HashMap<i64, BasicGroup>>,
    /// Secret chats by `secretChat.id`. TDLib keeps these separate from
    /// `Chat`, and the state, layer and key hash only ever arrive here.
    pub(crate) secret_chats: RwLock<HashMap<SecretChatId, SecretChat>>,
    /// Transient actions in each open chat, in first-seen sender order.
    pub(crate) chat_actions: RwLock<HashMap<ChatId, Vec<ChatAction>>>,
    pub(crate) chat_lists: RwLock<HashMap<ChatListKey, ChatListIndex>>,
    pub(crate) options: RwLock<Options>,
    /// Latest known state per file id. TDLib treats files as process-wide
    /// singletons keyed by id; this mirror lets a
    /// viewer skip the round trip when the file is already cached.
    pub(crate) files: RwLock<HashMap<FileId, FileRef>>,
    pub(crate) calls: RwLock<HashMap<CallId, Call>>,
    /// Group calls (video chats) by `groupCall.id`. A chat names its call in
    /// `chat.video_chat`; everything about the call itself arrives here.
    pub(crate) group_calls: RwLock<HashMap<GroupCallId, GroupCall>>,
    /// Participants per group call, kept in TDLib's own display order so a
    /// consumer can read the list without re-sorting it.
    pub(crate) group_call_participants: RwLock<HashMap<GroupCallId, Vec<GroupCallParticipant>>>,
    pub(crate) call_signals: RwLock<HashMap<CallId, VecDeque<CallSignal>>>,
    /// The last signaling sequence handed out; only ever counts up, and is
    /// advanced only under the `call_signals` write lock.
    pub(crate) next_call_signal_sequence: AtomicU64,
    pub(crate) notification_groups: RwLock<HashMap<i32, (ChatId, NotificationGroupKind)>>,
    pub(crate) notifications: RwLock<HashMap<NotificationKey, NotificationItem>>,
    pub(crate) notifications_synchronized: AtomicBool,
    /// The account's chat folders, in TDLib's order, from the latest
    /// `updateChatFolders` — TDLib's only source for the whole list. `None`
    /// until the first one arrives.
    pub(crate) chat_folders: RwLock<Option<Vec<crate::account::ChatFolder>>>,
    /// The notification scopes whose `mute_for` is above 0, from the latest
    /// `updateScopeNotificationSettings` of each. A chat on its default mute
    /// setting is muted exactly when its scope is here.
    pub(crate) muted_scopes: RwLock<HashSet<NotificationScope>>,
    /// People whose `userFullInfo.has_restricted_voice_and_video_note_messages`
    /// is set: TDLib refuses to send them voice and video notes. Known only
    /// once their full info has been loaded (`updateUserFullInfo`).
    pub(crate) voice_note_refusers: RwLock<HashSet<UserId>>,
}

impl Store {
    /// Whether a chat of this kind with this own setting has its
    /// notifications off: the chat's choice, or its scope's when it follows
    /// the scope. For a chat read straight from TDLib rather than from the
    /// store, whose `is_muted` cannot have been resolved yet.
    pub fn resolve_mute(&self, kind: &ChatKind, setting: MuteSetting) -> bool {
        setting.resolve(self.scope_is_muted(NotificationScope::of(kind)))
    }

    /// Whether TDLib last reported this scope as muted.
    pub fn scope_is_muted(&self, scope: NotificationScope) -> bool {
        self.muted_scopes.read_unpoisoned().contains(&scope)
    }

    pub fn chat(&self, id: ChatId) -> Option<Chat> {
        self.chats.read_unpoisoned().get(&id).cloned()
    }

    /// Reads a chat without copying it. `Chat` owns its title, photo, draft
    /// and last message, so the cloning [`Store::chat`] is the wrong tool
    /// wherever only a field or two is wanted — which is most of the update
    /// pipeline. The closure runs under the read lock, so it must not block
    /// and must not read the store again.
    pub fn with_chat<R>(&self, id: ChatId, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        self.chats.read_unpoisoned().get(&id).map(f)
    }

    /// Every chat list the chat currently holds a position in.
    pub fn chat_list_keys(&self, id: ChatId) -> Vec<ChatListKey> {
        self.with_chat(id, |chat| chat.positions.iter().map(|p| p.list).collect())
            .unwrap_or_default()
    }

    pub fn file(&self, id: FileId) -> Option<FileRef> {
        self.files.read_unpoisoned().get(&id).cloned()
    }

    pub fn user(&self, id: UserId) -> Option<User> {
        self.users.read_unpoisoned().get(&id).cloned()
    }

    /// Reads a user without copying it — the borrowing counterpart of
    /// [`Store::user`], for the row and narration paths that only want a
    /// name or a flag. The closure runs under the read lock, so it must not
    /// block and must not read the store again.
    pub fn with_user<R>(&self, id: UserId, f: impl FnOnce(&User) -> R) -> Option<R> {
        self.users.read_unpoisoned().get(&id).map(f)
    }

    pub fn secret_chat(&self, id: SecretChatId) -> Option<SecretChat> {
        self.secret_chats.read_unpoisoned().get(&id).cloned()
    }

    /// The chat carrying a given secret chat. `updateSecretChat` names only
    /// the secret chat id, but every consumer keys off the chat id, so the
    /// reducer resolves it here before publishing.
    pub fn chat_id_for_secret_chat(&self, secret_chat_id: SecretChatId) -> Option<ChatId> {
        self.links
            .read_unpoisoned()
            .by_secret_chat
            .get(&secret_chat_id)
            .copied()
    }

    /// The private chat and every secret chat with one person — the chats
    /// whose row and header name them.
    pub fn chats_with_peer(&self, user_id: UserId) -> Vec<ChatId> {
        self.links
            .read_unpoisoned()
            .by_peer
            .get(&user_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn call(&self, id: CallId) -> Option<Call> {
        self.calls.read_unpoisoned().get(&id).cloned()
    }

    pub fn group_call(&self, id: GroupCallId) -> Option<GroupCall> {
        self.group_calls.read_unpoisoned().get(&id).cloned()
    }

    /// The chat a group call belongs to. `updateGroupCall` names only the
    /// call, but the surface keys off the chat, so the reducer resolves it
    /// here before publishing — the same rule secret chats follow.
    pub fn chat_id_for_group_call(&self, group_call_id: GroupCallId) -> Option<ChatId> {
        self.links
            .read_unpoisoned()
            .by_group_call
            .get(&group_call_id)
            .copied()
    }

    pub fn group_call_participants(&self, id: GroupCallId) -> Vec<GroupCallParticipant> {
        self.group_call_participants
            .read_unpoisoned()
            .get(&id)
            .cloned()
            .unwrap_or_default()
    }

    /// This user's own record in a call, which decides the mute button.
    pub fn group_call_self(&self, id: GroupCallId) -> Option<GroupCallParticipant> {
        self.group_call_participants
            .read_unpoisoned()
            .get(&id)?
            .iter()
            .find(|participant| participant.is_current_user)
            .cloned()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.read_unpoisoned().values().cloned().collect()
    }

    pub fn notification(&self, key: NotificationKey) -> Option<NotificationItem> {
        self.notifications.read_unpoisoned().get(&key).cloned()
    }

    pub fn notifications(&self) -> Vec<NotificationItem> {
        self.notifications
            .read_unpoisoned()
            .values()
            .cloned()
            .collect()
    }

    pub fn notifications_synchronized(&self) -> bool {
        self.notifications_synchronized.load(Ordering::Acquire)
    }

    pub fn call_signals_after(&self, id: CallId, sequence: u64) -> Vec<CallSignal> {
        self.call_signals
            .read_unpoisoned()
            .get(&id)
            .map(|signals| {
                signals
                    .iter()
                    .filter(|signal| signal.sequence > sequence)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn supergroup(&self, id: i64) -> Option<Supergroup> {
        self.supergroups.read_unpoisoned().get(&id).cloned()
    }

    pub fn basic_group(&self, id: i64) -> Option<BasicGroup> {
        self.basic_groups.read_unpoisoned().get(&id).cloned()
    }

    pub fn chat_actions(&self, chat_id: ChatId) -> Vec<ChatAction> {
        self.chat_actions
            .read_unpoisoned()
            .get(&chat_id)
            .cloned()
            .unwrap_or_default()
    }

    /// The user's own standing in a chat, or `None` for private and secret
    /// chats (and for a group that has not reached the store yet).
    pub fn member_status(&self, chat: &Chat) -> Option<ChatMemberStatus> {
        self.member_status_in(RightsFacts::of(chat))
    }

    fn member_status_in(&self, chat: RightsFacts) -> Option<ChatMemberStatus> {
        match chat.kind {
            ChatKind::Supergroup { .. } => self
                .supergroups
                .read_unpoisoned()
                .get(&chat.supergroup_id)
                .map(|group| group.status),
            ChatKind::BasicGroup => self
                .basic_groups
                .read_unpoisoned()
                .get(&chat.basic_group_id)
                .map(|group| group.status),
            ChatKind::Private { .. } | ChatKind::Secret { .. } => None,
        }
    }

    /// Whether the user is a bot, read without copying the user out.
    fn is_bot(&self, user_id: UserId) -> bool {
        self.with_user(user_id, |user| user.kind == crate::types::UserKind::Bot)
            .unwrap_or(false)
    }

    /// Whether the user's account was deleted. TDLib has no write access to
    /// a deleted user (`have_input_peer_user`), whatever the chat's
    /// permissions say.
    fn is_deleted(&self, user_id: UserId) -> bool {
        self.with_user(user_id, |user| user.kind == crate::types::UserKind::Deleted)
            .unwrap_or(false)
    }

    /// What decides whether TDLib takes an auto-delete timer in this chat,
    /// if it is a one-to-one chat (`permissions::can_change_auto_delete`).
    pub fn one_to_one(&self, chat: &Chat) -> crate::permissions::OneToOne {
        let peer = chat.kind.peer_user_id();
        crate::permissions::OneToOne {
            is_saved_messages: chat.is_saved_messages(self.my_id()),
            is_service_notifications: chat.is_service_notifications(),
            peer_deleted: peer.is_some_and(|user_id| self.is_deleted(user_id)),
            secret_not_ready: chat.kind.secret_chat_id().is_some_and(|id| {
                !crate::secret::can_send_in_secret_chat(
                    self.secret_chat(id).map(|secret| secret.state),
                )
            }),
        }
    }

    /// What the user may send in a chat. Unknown chat → nothing is offered,
    /// because there is no conversation to write into.
    pub fn send_rights(&self, chat_id: ChatId) -> crate::permissions::SendRights {
        match self.with_chat(chat_id, RightsFacts::of) {
            Some(chat) => {
                // A deleted account takes nothing, and nothing the user could
                // do changes that, so it answers before the block below.
                if chat
                    .kind
                    .peer_user_id()
                    .is_some_and(|user_id| self.is_deleted(user_id))
                {
                    return crate::permissions::SendRights {
                        text: false,
                        voice: false,
                        restriction: Some(crate::permissions::SendRestriction::DeletedAccount),
                    };
                }
                // A blocked peer answers before anything else a private chat
                // could say: Telegram takes the message box away and offers
                // the unblock in its place, and that remedy is the same
                // whatever the chat's other state is.
                if crate::block::blocks_messaging(chat.block_list) {
                    if let Some(user_id) = chat.kind.peer_user_id() {
                        let bot = self.is_bot(user_id);
                        return crate::permissions::SendRights {
                            text: false,
                            voice: false,
                            restriction: Some(crate::permissions::SendRestriction::Blocked { bot }),
                        };
                    }
                }
                // A secret chat that is not `Ready` has no key yet, so it
                // cannot carry anything regardless of chat permissions. The
                // conversation then builds no message box at all rather than
                // a tab stop whose send would fail.
                if let Some(secret_chat_id) = chat.kind.secret_chat_id() {
                    let state = self.secret_chat(secret_chat_id).map(|secret| secret.state);
                    if !crate::secret::can_send_in_secret_chat(state) {
                        return crate::permissions::SendRights {
                            text: false,
                            voice: false,
                            restriction: Some(match state {
                                Some(SecretChatState::Closed) => {
                                    crate::permissions::SendRestriction::SecretChatClosed
                                }
                                _ => crate::permissions::SendRestriction::SecretChatPending,
                            }),
                        };
                    }
                }
                let status = self.member_status_in(chat);
                let mut rights =
                    crate::permissions::send_rights(&chat.kind, chat.permissions, status);
                // A person may refuse voice notes in their privacy settings,
                // which a user chat's permissions never show; TDLib then
                // refuses the note ("User restricted receiving of voice note
                // messages"). Only in the private chat: TDLib checks it for
                // user chats, not secret ones.
                if let ChatKind::Private { user_id } = chat.kind {
                    if self
                        .voice_note_refusers
                        .read_unpoisoned()
                        .contains(&user_id)
                    {
                        rights.voice = false;
                    }
                }
                rights
            }
            None => crate::permissions::SendRights {
                text: false,
                voice: false,
                restriction: None,
            },
        }
    }

    /// What the user may send in a channel post's comments, which are a
    /// thread in the linked discussion group `chat_id`: the group's own
    /// rules, except that some groups take comments from people outside them
    /// (`permissions::discussion_member_status`). Never the block list or a
    /// secret chat's state, which no group has.
    pub fn discussion_send_rights(&self, chat_id: ChatId) -> crate::permissions::SendRights {
        let Some(chat) = self.with_chat(chat_id, RightsFacts::of) else {
            return crate::permissions::SendRights {
                text: false,
                voice: false,
                restriction: None,
            };
        };
        let status = self.supergroup(chat.supergroup_id).map(|group| {
            crate::permissions::discussion_member_status(group.status, group.join_to_send_messages)
        });
        crate::permissions::send_rights(&chat.kind, chat.permissions, status)
    }

    /// How to join the discussion group behind a channel post's comments,
    /// where it takes comments only from its members and the user is not one.
    pub fn discussion_join(&self, chat_id: ChatId) -> Option<crate::permissions::DiscussionJoin> {
        let chat = self.with_chat(chat_id, RightsFacts::of)?;
        let group = self.supergroup(chat.supergroup_id)?;
        crate::permissions::discussion_join(
            group.status,
            group.join_to_send_messages,
            group.join_by_request,
        )
    }

    /// What the Attach menu may offer here. The poll rule needs to know who
    /// the other party in a private chat is, so it is resolved from the user
    /// cache rather than guessed.
    pub fn attach_rights(&self, chat_id: ChatId) -> crate::permissions::AttachRights {
        let Some(chat) = self.with_chat(chat_id, RightsFacts::of) else {
            return crate::permissions::AttachRights::default();
        };
        let peer = chat.kind.peer_user_id().map_or_else(
            crate::permissions::PrivatePeer::default,
            |user_id| crate::permissions::PrivatePeer {
                is_bot: self.is_bot(user_id),
                is_self: user_id == self.my_id(),
            },
        );
        let status = self.member_status_in(chat);
        crate::permissions::attach_rights(&chat.kind, chat.permissions, status, peer)
    }

    pub fn options(&self) -> Options {
        self.options.read_unpoisoned().clone()
    }

    /// The chat folders TDLib last reported; `None` before it has.
    pub fn chat_folders(&self) -> Option<Vec<crate::account::ChatFolder>> {
        self.chat_folders.read_unpoisoned().clone()
    }

    pub fn my_id(&self) -> UserId {
        self.options.read_unpoisoned().my_id
    }

    /// Max message length in UTF-16 code units; TDLib default 4096 until the
    /// option arrives.
    pub fn message_text_length_max(&self) -> usize {
        self.positive_option(|options| options.message_text_length_max, 4096)
    }

    /// Maximum answers TDLib will accept in one poll; the Telegram default
    /// until `updateOption` says otherwise.
    pub fn poll_answer_count_max(&self) -> usize {
        self.positive_option(
            |options| options.poll_answer_count_max,
            crate::poll::MAX_OPTIONS,
        )
    }

    /// Max attachment caption length in UTF-16 code units; TDLib's
    /// non-premium default until the option arrives.
    pub fn message_caption_length_max(&self) -> usize {
        self.positive_option(|options| options.message_caption_length_max, 1024)
    }

    /// A TDLib limit, or the documented default until `updateOption` brings
    /// the real one. An option this client has not been told is 0.
    fn positive_option(&self, pick: fn(&Options) -> i64, default: usize) -> usize {
        let value = pick(&self.options.read_unpoisoned());
        if value > 0 {
            value as usize
        } else {
            default
        }
    }

    /// Reads one chat list's index. The closure runs under the read lock, so
    /// it must not block and must not read the store again.
    pub fn with_chat_list<R>(&self, key: ChatListKey, f: impl FnOnce(&ChatListIndex) -> R) -> R {
        let lists = self.chat_lists.read_unpoisoned();
        static EMPTY: std::sync::OnceLock<ChatListIndex> = std::sync::OnceLock::new();
        match lists.get(&key) {
            Some(index) => f(index),
            None => f(EMPTY.get_or_init(ChatListIndex::default)),
        }
    }

    /// Display name for a message sender, resolved from the cache.
    ///
    /// Borrowing rather than cloning: this runs once per visible chat row and
    /// again for every message row, and the answer is one owned string, not a
    /// whole `User` or `Chat`.
    pub fn sender_name(&self, msg: &Message) -> String {
        if let Some(name) = msg
            .sender_user_id
            .and_then(|id| self.with_user(id, User::full_name))
        {
            return name;
        }
        msg.sender_chat_id
            .and_then(|id| self.with_chat(id, |chat| chat.title.clone()))
            .unwrap_or_default()
    }

    /// The name of the person or chat a forwarded message first came from;
    /// empty when the store does not know them. A hidden user's name is the
    /// one the origin carries.
    pub fn forward_source_name(&self, origin: &ForwardOrigin) -> String {
        match origin {
            ForwardOrigin::User(user_id) => self.with_user(*user_id, User::full_name),
            ForwardOrigin::Chat { chat_id, .. } => {
                self.with_chat(*chat_id, |chat| chat.title.clone())
            }
            ForwardOrigin::HiddenUser { name } => Some(name.clone()),
        }
        .unwrap_or_default()
    }
}

/// Write facade owned exclusively by the reducer task (ADR-3 mitigation:
/// no writer can exist outside it).
pub struct StoreWriter {
    pub(crate) store: std::sync::Arc<Store>,
}

impl StoreWriter {
    /// A writer over an empty store, and the store, for tests that write the
    /// way the reducer does and read the way consumers do.
    #[cfg(test)]
    pub(crate) fn for_test() -> (std::sync::Arc<Store>, StoreWriter) {
        let store = std::sync::Arc::new(Store::default());
        let writer = StoreWriter {
            store: std::sync::Arc::clone(&store),
        };
        (store, writer)
    }

    /// Stores a chat, its muted flag resolved against its scope: a parsed
    /// chat that follows its scope cannot know whether the scope is muted.
    pub(crate) fn upsert_chat(&self, mut chat: Chat) {
        chat.is_muted = self.store.resolve_mute(&chat.kind, chat.mute_setting);
        let id = chat.id;
        let new = LinkKeys::of(&chat);
        let mut chats = self.store.chats.write_unpoisoned();
        let old = chats.insert(id, chat).map(|old| LinkKeys::of(&old));
        self.store.links.write_unpoisoned().relink(id, old, new);
    }

    /// Applies a chat's new own mute setting (`updateChatNotificationSettings`).
    /// Returns whether the chat's muted flag changed; `false` too for a chat
    /// the store does not hold.
    pub(crate) fn set_mute_setting(&self, id: ChatId, setting: MuteSetting) -> bool {
        // Read before the chats lock is taken: nothing takes the two the
        // other way round, and none of them is held while the other is.
        let muted_scopes = self.store.muted_scopes.read_unpoisoned().clone();
        self.update_chat(id, |chat| {
            let muted = setting.resolve(muted_scopes.contains(&NotificationScope::of(&chat.kind)));
            chat.mute_setting = setting;
            std::mem::replace(&mut chat.is_muted, muted) != muted
        })
        .unwrap_or(false)
    }

    /// Applies one scope's new mute state (`updateScopeNotificationSettings`)
    /// to the scope and to every chat that follows it, and returns the chats
    /// whose muted flag changed. TDLib sends nothing per chat when a scope
    /// changes, so this is the only way a chat on its default hears of it.
    pub(crate) fn set_scope_muted(&self, scope: NotificationScope, muted: bool) -> Vec<ChatId> {
        let changed = {
            let mut scopes = self.store.muted_scopes.write_unpoisoned();
            if muted {
                scopes.insert(scope)
            } else {
                scopes.remove(&scope)
            }
        };
        if !changed {
            return Vec::new();
        }
        // The muted flag is no link key, so the chats can be written in place
        // without bringing the reverse lookups along.
        let mut chats = self.store.chats.write_unpoisoned();
        chats
            .values_mut()
            .filter(|chat| {
                chat.mute_setting.follows_default
                    && NotificationScope::of(&chat.kind) == scope
                    && chat.is_muted != muted
            })
            .map(|chat| {
                chat.is_muted = muted;
                chat.id
            })
            .collect()
    }

    /// [`StoreWriter::update_chat`] for a closure with nothing to report;
    /// the same rules for the closure apply.
    pub(crate) fn with_chat_mut(&self, id: ChatId, f: impl FnOnce(&mut Chat)) -> bool {
        self.update_chat(id, f).is_some()
    }

    /// Mutates a chat and returns whatever the closure reports. Lets a caller
    /// compare the previous value against the new one inside the single write
    /// lock, instead of cloning the whole chat first just to read two fields.
    ///
    /// The closure runs under the chats write lock, so it must not block and
    /// must not read the store: std's `RwLock` is not reentrant, so reading
    /// any chat from inside it — `Store::chat`, `send_rights`, a sender's
    /// name — deadlocks this thread. It should change fields and nothing
    /// more.
    ///
    /// The closure may change what the chat is linked by (its video chat,
    /// say), so the reverse lookups are brought along before the lock goes.
    /// That nests `links` inside `chats`, the order [`StoreWriter::upsert_chat`]
    /// takes them in too; nothing takes `chats` while holding `links`.
    pub(crate) fn update_chat<R>(&self, id: ChatId, f: impl FnOnce(&mut Chat) -> R) -> Option<R> {
        let mut chats = self.store.chats.write_unpoisoned();
        let chat = chats.get_mut(&id)?;
        let before = LinkKeys::of(chat);
        let result = f(chat);
        let after = LinkKeys::of(chat);
        self.store
            .links
            .write_unpoisoned()
            .relink(id, Some(before), after);
        Some(result)
    }

    pub(crate) fn upsert_user(&self, user: User) {
        self.store.users.write_unpoisoned().insert(user.id, user);
    }

    /// Records whether a person refuses voice and video notes; returns
    /// whether that changed.
    pub(crate) fn set_refuses_voice_notes(&self, user_id: UserId, refuses: bool) -> bool {
        let mut refusers = self.store.voice_note_refusers.write_unpoisoned();
        if refuses {
            refusers.insert(user_id)
        } else {
            refusers.remove(&user_id)
        }
    }

    /// Returns whether a *known* group's member status changed. The first
    /// sighting reports `false`: nothing is watching a group it has not seen,
    /// and the alternative — a chat scan per group at start-up — is
    /// quadratic in the size of the account.
    pub(crate) fn upsert_supergroup(&self, group: Supergroup) -> bool {
        let mut groups = self.store.supergroups.write_unpoisoned();
        let changed = groups
            .get(&group.id)
            .is_some_and(|previous| previous != &group);
        groups.insert(group.id, group);
        changed
    }

    /// Returns whether anything changed. Unlike a group, a first sighting
    /// counts: the chat row and the conversation header render the secret
    /// chat's state, so they have to be told about it once it exists.
    pub(crate) fn upsert_secret_chat(&self, secret: SecretChat) -> bool {
        let mut chats = self.store.secret_chats.write_unpoisoned();
        let changed = chats.get(&secret.id) != Some(&secret);
        chats.insert(secret.id, secret);
        changed
    }

    pub(crate) fn upsert_basic_group(&self, group: BasicGroup) -> bool {
        let mut groups = self.store.basic_groups.write_unpoisoned();
        let changed = groups
            .get(&group.id)
            .is_some_and(|previous| previous != &group);
        groups.insert(group.id, group);
        changed
    }

    /// Chats matching a predicate, for the rare fan-out from a group change.
    /// The predicate runs under the chats read lock, so it must not block
    /// and must not read the store again: std's `RwLock` is not reentrant,
    /// and a second read queued behind a waiting writer deadlocks.
    pub(crate) fn chats_matching(&self, f: impl Fn(&Chat) -> bool) -> Vec<ChatId> {
        self.store
            .chats
            .read_unpoisoned()
            .values()
            .filter(|chat| f(chat))
            .map(|chat| chat.id)
            .collect()
    }

    pub(crate) fn with_user_mut(&self, id: UserId, f: impl FnOnce(&mut User)) {
        if let Some(user) = self.store.users.write_unpoisoned().get_mut(&id) {
            f(user);
        }
    }

    /// Applies one `updateChatAction`. `None` is TDLib's cancel constructor.
    pub(crate) fn set_chat_action(
        &self,
        chat_id: ChatId,
        sender: MessageSender,
        action: Option<ChatActionKind>,
    ) {
        let mut by_chat = self.store.chat_actions.write_unpoisoned();
        let actions = by_chat.entry(chat_id).or_default();
        if let Some(index) = actions.iter().position(|entry| entry.sender == sender) {
            match action {
                Some(kind) => actions[index].kind = kind,
                None => {
                    actions.remove(index);
                }
            }
        } else if let Some(kind) = action {
            actions.push(ChatAction { sender, kind });
        }
        if actions.is_empty() {
            by_chat.remove(&chat_id);
        }
    }

    /// Applies one chat position; returns whether the ordered index changed.
    pub(crate) fn set_position(&self, chat_id: ChatId, position: &ChatPosition) -> bool {
        let mut lists = self.store.chat_lists.write_unpoisoned();
        lists
            .entry(position.list)
            .or_default()
            .set_order(chat_id, position.order)
    }

    pub(crate) fn upsert_file(&self, file: FileRef) {
        self.store.files.write_unpoisoned().insert(file.id, file);
    }

    /// A call that has ended takes its signaling queue with it: nothing
    /// reads a finished call's packets, and otherwise each call would keep
    /// up to a full queue of them for the rest of the session.
    pub(crate) fn upsert_call(&self, call: Call) {
        if call.state.is_terminal() {
            self.store.call_signals.write_unpoisoned().remove(&call.id);
        }
        self.store.calls.write_unpoisoned().insert(call.id, call);
    }

    pub(crate) fn upsert_group_call(&self, call: GroupCall) {
        self.store
            .group_calls
            .write_unpoisoned()
            .insert(call.id, call);
    }

    /// Applies one participant update, dropping a participant whose `order`
    /// TDLib has emptied. Nothing is handed back: the event that follows is
    /// id-only, and its consumers re-read the list.
    pub(crate) fn apply_group_call_participant(
        &self,
        group_call_id: GroupCallId,
        participant: GroupCallParticipant,
    ) {
        let mut all = self.store.group_call_participants.write_unpoisoned();
        let existing = all.entry(group_call_id).or_default();
        *existing = crate::group_call::merge_participant(existing, participant);
    }

    /// Replaces a call's participant list wholesale, for the reply to
    /// `getGroupCallParticipants` and for leaving a call.
    pub(crate) fn set_group_call_participants(
        &self,
        group_call_id: GroupCallId,
        mut participants: Vec<GroupCallParticipant>,
    ) {
        crate::group_call::sort_participants(&mut participants);
        self.store
            .group_call_participants
            .write_unpoisoned()
            .insert(group_call_id, participants);
    }

    /// Queues one signaling packet and returns its sequence number.
    ///
    /// The number is taken under the queue's own lock, so the queue is in
    /// sequence order whoever pushes — the consumer's `sequence > cursor`
    /// filter could not recover from two pushes landing the other way round.
    /// A `u64` counted up once per packet never wraps in practice: at a
    /// million packets a second it would take over half a million years.
    pub(crate) fn push_call_signal(&self, call_id: CallId, data: Vec<u8>) -> u64 {
        const CAP: usize = 256;
        let mut all = self.store.call_signals.write_unpoisoned();
        let sequence = self
            .store
            .next_call_signal_sequence
            .fetch_add(1, Ordering::Relaxed)
            + 1;
        let signals = all.entry(call_id).or_default();
        signals.push_back(CallSignal { sequence, data });
        while signals.len() > CAP {
            signals.pop_front();
        }
        sequence
    }

    pub(crate) fn set_notification_group(
        &self,
        group_id: i32,
        chat_id: ChatId,
        kind: NotificationGroupKind,
    ) {
        self.store
            .notification_groups
            .write_unpoisoned()
            .insert(group_id, (chat_id, kind));
    }

    pub(crate) fn notification_group(
        &self,
        group_id: i32,
    ) -> Option<(ChatId, NotificationGroupKind)> {
        self.store
            .notification_groups
            .read_unpoisoned()
            .get(&group_id)
            .copied()
    }

    pub(crate) fn upsert_notification(&self, item: NotificationItem) {
        self.store
            .notifications
            .write_unpoisoned()
            .insert(item.key, item);
    }

    pub(crate) fn remove_notification(&self, key: NotificationKey) {
        self.store.notifications.write_unpoisoned().remove(&key);
    }

    /// Empties the notification mirror for a new `updateActiveNotifications`
    /// snapshot and returns what was in it.
    ///
    /// Both maps are cleared under both locks, so no reader sees groups gone
    /// and their notifications still there. And the mirror stops claiming to
    /// be synchronized until [`StoreWriter::finish_notification_sync`] says
    /// the new snapshot is in: an empty mirror mid-resync is not a complete
    /// one.
    pub(crate) fn reset_notifications(&self) -> Vec<NotificationKey> {
        let mut groups = self.store.notification_groups.write_unpoisoned();
        let mut notifications = self.store.notifications.write_unpoisoned();
        self.store
            .notifications_synchronized
            .store(false, Ordering::Release);
        groups.clear();
        let keys = notifications.keys().copied().collect();
        notifications.clear();
        keys
    }

    pub(crate) fn finish_notification_sync(&self) {
        self.store
            .notifications_synchronized
            .store(true, Ordering::Release);
    }

    pub(crate) fn set_chat_folders(&self, folders: Vec<crate::account::ChatFolder>) {
        *self.store.chat_folders.write_unpoisoned() = Some(folders);
    }

    pub(crate) fn set_option(&self, name: &str, value: &serde_json::Value) {
        let mut options = self.store.options.write_unpoisoned();
        let as_i64 = || crate::types::parse_int64(&value["value"]);
        match name {
            "my_id" => options.my_id = as_i64(),
            "message_text_length_max" => options.message_text_length_max = as_i64(),
            "poll_answer_count_max" => options.poll_answer_count_max = as_i64(),
            "message_caption_length_max" => options.message_caption_length_max = as_i64(),
            _ => {}
        }
    }

    /// Forgets everything the session mirrored, for a client that closed.
    ///
    /// Every map goes, the secret chats with their key hashes included —
    /// leaving those would answer `secret_chat` and the send rights of a
    /// reused id with the previous session's state. The signaling sequence
    /// is the one thing kept: it only ever counts up, so a cursor a call
    /// consumer saved before this can never skip the packets after it.
    pub(crate) fn clear(&self) {
        self.store.chats.write_unpoisoned().clear();
        *self.store.links.write_unpoisoned() = ChatLinks::default();
        self.store.secret_chats.write_unpoisoned().clear();
        self.store.muted_scopes.write_unpoisoned().clear();
        self.store.voice_note_refusers.write_unpoisoned().clear();
        self.store.users.write_unpoisoned().clear();
        self.store.supergroups.write_unpoisoned().clear();
        self.store.basic_groups.write_unpoisoned().clear();
        self.store.chat_actions.write_unpoisoned().clear();
        self.store.chat_lists.write_unpoisoned().clear();
        self.store.files.write_unpoisoned().clear();
        self.store.calls.write_unpoisoned().clear();
        self.store.group_calls.write_unpoisoned().clear();
        self.store
            .group_call_participants
            .write_unpoisoned()
            .clear();
        self.store.call_signals.write_unpoisoned().clear();
        self.store.notification_groups.write_unpoisoned().clear();
        self.store.notifications.write_unpoisoned().clear();
        self.store
            .notifications_synchronized
            .store(false, Ordering::Release);
        *self.store.options.write_unpoisoned() = Options::default();
        *self.store.chat_folders.write_unpoisoned() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_folders_are_unknown_until_reported_and_forgotten_on_clear() {
        let (_, writer) = StoreWriter::for_test();
        assert_eq!(writer.store.chat_folders(), None);
        writer.set_chat_folders(Vec::new());
        // Reported and empty is an answer, unlike unknown.
        assert_eq!(writer.store.chat_folders(), Some(Vec::new()));
        let work = crate::account::ChatFolder {
            id: 2,
            title: "Work".to_owned(),
        };
        writer.set_chat_folders(vec![work.clone()]);
        assert_eq!(writer.store.chat_folders(), Some(vec![work]));
        writer.clear();
        assert_eq!(writer.store.chat_folders(), None);
    }

    #[test]
    fn index_orders_descending_with_id_tiebreak() {
        let mut idx = ChatListIndex::default();
        idx.set_order(1, 100);
        idx.set_order(2, 300);
        idx.set_order(3, 100); // tie with chat 1 → higher id first
        assert_eq!(idx.range(0, idx.len()), vec![2, 3, 1]);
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
        assert_eq!(idx.range(0, idx.len()), vec![2, 1]);
        assert!(idx.set_order(1, 300));
        assert_eq!(idx.range(0, idx.len()), vec![1, 2]);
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

    #[test]
    fn call_signaling_queue_is_bounded_and_monotonic() {
        let (store, writer) = StoreWriter::for_test();
        for value in 0..300_u16 {
            writer.push_call_signal(7, value.to_le_bytes().to_vec());
        }
        let signals = store.call_signals_after(7, 0);
        assert_eq!(signals.len(), 256);
        assert_eq!(signals.first().unwrap().sequence, 45);
        assert_eq!(signals.last().unwrap().sequence, 300);
        assert_eq!(store.call_signals_after(7, 298).len(), 2);
    }

    /// TDLib gives a deleted account's chat all-allowed permissions but has
    /// no write access to it, so every send there is refused.
    #[test]
    fn a_deleted_account_gets_no_message_box() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_user(User::parse(&serde_json::json!({
            "id": 3,
            "first_name": "",
            "type": {"@type": "userTypeDeleted"},
        })));
        writer.upsert_chat(chat_with_person_3(
            "Deleted Account",
            serde_json::Value::Null,
        ));
        let rights = store.send_rights(7);
        assert!(!rights.text);
        assert!(!rights.voice);
        assert_eq!(
            rights.restriction,
            Some(crate::permissions::SendRestriction::DeletedAccount)
        );
    }

    /// A person who refuses voice notes can still be written to, but gets no
    /// recorder: TDLib refuses the note after it has been recorded.
    #[test]
    fn a_person_who_refuses_voice_notes_gets_no_recorder() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_chat(chat_with_person_3("Alice", serde_json::Value::Null));
        assert!(store.send_rights(7).voice);
        assert!(writer.set_refuses_voice_notes(3, true));
        assert!(!writer.set_refuses_voice_notes(3, true));
        let rights = store.send_rights(7);
        assert!(rights.text);
        assert!(!rights.voice);
        assert!(writer.set_refuses_voice_notes(3, false));
        assert!(store.send_rights(7).voice);
    }

    /// A discussion group's comments follow the group's own rules, but a
    /// group that does not ask for membership takes them from outside.
    #[test]
    fn a_discussion_answers_for_comments_not_for_the_group() {
        use crate::permissions::{DiscussionJoin, SendRestriction};
        let (store, writer) = StoreWriter::for_test();
        let group = |members_only: bool, by_request: bool| {
            Supergroup::parse(&serde_json::json!({
                "id": 9,
                "status": {"@type": "chatMemberStatusLeft"},
                "join_to_send_messages": members_only,
                "join_by_request": by_request,
            }))
        };
        let chat = |can_send: bool| {
            Chat::parse(&serde_json::json!({
                "id": -1009,
                "title": "Discussion",
                "type": {
                    "@type": "chatTypeSupergroup",
                    "supergroup_id": 9,
                    "is_channel": false,
                },
                "permissions": {"can_send_basic_messages": can_send},
            }))
        };

        // Not in the store: nothing to write into, and nothing to join.
        assert!(!store.discussion_send_rights(-1009).text);
        assert_eq!(store.discussion_join(-1009), None);

        writer.upsert_chat(chat(true));
        writer.upsert_supergroup(group(false, false));
        assert!(!store.send_rights(-1009).text);
        assert!(store.discussion_send_rights(-1009).text);
        assert_eq!(store.discussion_join(-1009), None);

        writer.upsert_supergroup(group(true, false));
        assert_eq!(
            store.discussion_send_rights(-1009).restriction,
            Some(SendRestriction::NotMember)
        );
        assert_eq!(store.discussion_join(-1009), Some(DiscussionJoin::Join));
        writer.upsert_supergroup(group(true, true));
        assert_eq!(store.discussion_join(-1009), Some(DiscussionJoin::Request));

        // Nobody may write: outside the group or not, and joining is no way
        // round it.
        writer.upsert_chat(chat(false));
        writer.upsert_supergroup(group(false, false));
        assert_eq!(
            store.discussion_send_rights(-1009).restriction,
            Some(SendRestriction::GroupMuted)
        );
        assert_eq!(store.discussion_join(-1009), None);
    }

    #[test]
    fn a_blocked_person_gets_no_message_box_and_a_named_reason() {
        let (store, writer) = StoreWriter::for_test();
        let chat = |block_list| chat_with_person_3("Alice", block_list);
        writer.upsert_chat(chat(serde_json::json!({"@type": "blockListMain"})));
        let rights = store.send_rights(7);
        assert!(!rights.text);
        assert!(!rights.voice);
        assert_eq!(
            rights.restriction,
            Some(crate::permissions::SendRestriction::Blocked { bot: false })
        );

        // Blocking someone's stories is not blocking them.
        writer.upsert_chat(chat(serde_json::json!({"@type": "blockListStories"})));
        assert!(store.send_rights(7).text);

        // The bot wording follows the peer, so the surface can say "bot".
        writer.upsert_user(User::parse(&serde_json::json!({
            "id": 3,
            "first_name": "Helper",
            "type": {"@type": "userTypeBot"},
        })));
        writer.upsert_chat(chat(serde_json::json!({"@type": "blockListMain"})));
        assert_eq!(
            store.send_rights(7).restriction,
            Some(crate::permissions::SendRestriction::Blocked { bot: true })
        );
    }

    /// A chat left on its default is as muted as its scope: TDLib reports
    /// the chat's own `mute_for` (0) even then, and says nothing per chat
    /// when the scope changes.
    #[test]
    fn a_chat_on_its_default_follows_its_scopes_mute() {
        let (store, writer) = StoreWriter::for_test();
        let chat = |id: ChatId, kind: serde_json::Value, follows: bool, mute_for: i64| {
            Chat::parse(&serde_json::json!({
                "id": id,
                "type": kind,
                "title": "Chat",
                "notification_settings": {
                    "@type": "chatNotificationSettings",
                    "use_default_mute_for": follows,
                    "mute_for": mute_for,
                },
            }))
        };
        let channel = || serde_json::json!({"@type": "chatTypeSupergroup", "is_channel": true});
        let group = || serde_json::json!({"@type": "chatTypeSupergroup", "is_channel": false});

        // The scope is muted before the chats arrive.
        assert!(writer
            .set_scope_muted(NotificationScope::Channel, true)
            .is_empty());
        writer.upsert_chat(chat(1, channel(), true, 0));
        writer.upsert_chat(chat(2, channel(), false, 0));
        writer.upsert_chat(chat(3, group(), true, 0));
        let muted = |id| store.chat(id).is_some_and(|chat| chat.is_muted);
        assert!(muted(1), "a channel on its default follows the muted scope");
        assert!(!muted(2), "a channel unmuted by itself stays unmuted");
        assert!(
            !muted(3),
            "a group follows the group scope, not the channel one"
        );

        // Unmuting the scope reaches exactly the chats that follow it.
        assert_eq!(
            writer.set_scope_muted(NotificationScope::Channel, false),
            vec![1]
        );
        assert!(!muted(1));
        // Nothing changed, so nothing is reported.
        assert!(writer
            .set_scope_muted(NotificationScope::Channel, false)
            .is_empty());
        let mut changed = writer.set_scope_muted(NotificationScope::Group, true);
        changed.sort_unstable();
        assert_eq!(changed, vec![3]);
        assert!(muted(3));

        // A chat's own setting is resolved against its scope too.
        assert!(writer.set_mute_setting(
            3,
            MuteSetting {
                follows_default: false,
                muted: false
            }
        ));
        assert!(!muted(3));
        assert!(writer.set_mute_setting(
            3,
            MuteSetting {
                follows_default: true,
                muted: false
            }
        ));
        assert!(muted(3));
        assert!(!writer.set_mute_setting(
            3,
            MuteSetting {
                follows_default: true,
                muted: false
            }
        ));
        assert!(!writer.set_mute_setting(99, MuteSetting::default()));

        // A chat read straight from TDLib is resolved the same way.
        let fetched = chat(4, group(), true, 0);
        assert!(!fetched.is_muted);
        assert!(store.resolve_mute(&fetched.kind, fetched.mute_setting));
    }

    #[test]
    fn chat_actions_update_in_place_and_cancel_cleanly() {
        let (store, writer) = StoreWriter::for_test();
        let alice = MessageSender::User(1);
        let bob = MessageSender::User(2);
        writer.set_chat_action(7, alice, Some(ChatActionKind::Typing));
        writer.set_chat_action(7, bob, Some(ChatActionKind::Typing));
        writer.set_chat_action(7, alice, Some(ChatActionKind::UploadingPhoto));
        assert_eq!(
            store.chat_actions(7),
            vec![
                ChatAction {
                    sender: alice,
                    kind: ChatActionKind::UploadingPhoto,
                },
                ChatAction {
                    sender: bob,
                    kind: ChatActionKind::Typing,
                },
            ]
        );
        writer.set_chat_action(7, alice, None);
        writer.set_chat_action(7, bob, None);
        assert!(store.chat_actions(7).is_empty());
    }

    fn secret(id: SecretChatId) -> SecretChat {
        SecretChat::parse(&serde_json::json!({
            "id": id,
            "user_id": 3,
            "state": {"@type": "secretChatStateReady"},
            "key_hash": "AQID",
            "layer": 144,
        }))
    }

    /// A closed session's secret chats — state and key hash — must not
    /// answer for a reused id afterwards.
    #[test]
    fn clearing_forgets_secret_chats() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_secret_chat(secret(5));
        assert!(store.secret_chat(5).is_some());
        writer.clear();
        assert!(store.secret_chat(5).is_none());
    }

    /// A finished call's packets are read by nobody, so they do not stay for
    /// the rest of the session; a call still going keeps its own.
    #[test]
    fn an_ended_call_takes_its_signaling_queue_with_it() {
        let (store, writer) = StoreWriter::for_test();
        let call = |id: CallId, state: &str| {
            Call::parse(&serde_json::json!({
                "id": id,
                "user_id": 3,
                "state": {"@type": state},
            }))
        };
        writer.push_call_signal(7, vec![1]);
        writer.push_call_signal(8, vec![2]);
        writer.upsert_call(call(7, "callStateExchangingKeys"));
        assert_eq!(store.call_signals_after(7, 0).len(), 1);
        writer.upsert_call(call(7, "callStateDiscarded"));
        assert!(store.call_signals_after(7, 0).is_empty());
        writer.upsert_call(call(8, "callStateError"));
        assert!(store.call_signals_after(8, 0).is_empty());
        // The count goes on, so a later call's packets are still after any
        // cursor an earlier one left behind.
        assert_eq!(writer.push_call_signal(9, vec![3]), 3);
    }

    /// A closed account's data must not still be answered for: after a
    /// clear every mirror reads as it did before anything arrived. Only the
    /// signaling sequence keeps counting (the test after this one).
    #[test]
    fn a_closed_session_forgets_every_mirror() {
        use crate::types::{
            BasicGroup, Call, ChatActionKind, ChatPosition, GroupCall, GroupCallParticipant,
            MessageSender, NotificationGroupKind, NotificationItem, NotificationKey, Supergroup,
        };
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_chat(chat_with_person_3("Alice", serde_json::Value::Null));
        writer.set_position(
            7,
            &ChatPosition::parse(&serde_json::json!({
                "list": {"@type": "chatListMain"}, "order": "10", "is_pinned": false,
            })),
        );
        writer.upsert_user(crate::types::test_user(3, "Alice", ""));
        writer.set_refuses_voice_notes(3, true);
        writer.set_scope_muted(NotificationScope::Channel, true);
        writer.upsert_supergroup(Supergroup::parse(&serde_json::json!({"id": 11})));
        writer.upsert_basic_group(BasicGroup::parse(&serde_json::json!({"id": 12})));
        writer.upsert_secret_chat(secret(9));
        writer.set_chat_action(7, MessageSender::User(3), Some(ChatActionKind::Typing));
        writer.upsert_file(crate::types::FileRef {
            id: 13,
            ..Default::default()
        });
        writer.upsert_call(Call::parse(&serde_json::json!({
            "id": 14, "user_id": 3, "state": {"@type": "callStateReady"},
        })));
        writer.push_call_signal(14, vec![1]);
        writer.upsert_group_call(GroupCall::parse(&serde_json::json!({"id": 15})));
        writer.set_group_call_participants(
            15,
            GroupCallParticipant::parse(&serde_json::json!({
                "participant_id": {"@type": "messageSenderUser", "user_id": 3}, "order": "1",
            }))
            .into_iter()
            .collect(),
        );
        writer.set_notification_group(16, 7, NotificationGroupKind::Messages);
        let key = NotificationKey {
            group_id: 16,
            id: 1,
        };
        writer.upsert_notification(NotificationItem::parse(
            16,
            7,
            NotificationGroupKind::Messages,
            &serde_json::json!({"id": 1, "type": {"@type": "notificationTypeNewSecretChat"}}),
        ));
        writer.finish_notification_sync();
        writer.set_option("my_id", &serde_json::json!({"value": "777"}));
        writer.set_option("message_text_length_max", &serde_json::json!({"value": 99}));
        writer.set_chat_folders(Vec::new());
        // Everything above is there to be forgotten — and is there first.
        assert!(store.chat(7).is_some() && store.call_signals_after(14, 0).len() == 1);
        assert!(store.notification(key).is_some() && store.my_id() == 777);
        assert_eq!(store.chats_with_peer(3), [7]);
        assert!(writer.notification_group(16).is_some());
        assert!(store.with_chat_list(ChatListKey::Main, |list| {
            !list.is_empty() && list.contains(7) && list.position_of(7) == Some(0)
        }));
        assert!(store.supergroup(11).is_some() && store.basic_group(12).is_some());
        assert!(store.file(13).is_some());
        assert!(store.call(14).is_some() && store.calls().len() == 1);
        assert!(store.group_call(15).is_some());
        assert_eq!(store.group_call_participants(15).len(), 1);
        assert_eq!(store.notifications().len(), 1);

        writer.clear();

        assert!(store.chat(7).is_none());
        assert!(store.chats_with_peer(3).is_empty());
        assert!(writer.notification_group(16).is_none());
        assert!(store.with_chat_list(ChatListKey::Main, |list| list.range(0, 10).is_empty()));
        assert!(store.user(3).is_none());
        assert!(!store.scope_is_muted(NotificationScope::Channel));
        assert!(store.supergroup(11).is_none());
        assert!(store.basic_group(12).is_none());
        assert!(store.secret_chat(9).is_none());
        assert!(store.chat_actions(7).is_empty());
        assert!(store.file(13).is_none());
        assert!(store.call(14).is_none() && store.calls().is_empty());
        assert!(store.call_signals_after(14, 0).is_empty());
        assert!(store.group_call(15).is_none());
        assert!(store.group_call_participants(15).is_empty());
        assert!(store.notification(key).is_none() && store.notifications().is_empty());
        assert!(!store.notifications_synchronized());
        assert_eq!(store.my_id(), 0);
        assert_eq!(store.message_text_length_max(), 4096);
        assert_eq!(store.chat_folders(), None);
        // The person's refusal went too: the same chat, back, records again.
        writer.upsert_chat(chat_with_person_3("Alice", serde_json::Value::Null));
        assert!(store.send_rights(7).voice);
    }

    /// A group seen before reports a change of its own; the first sighting
    /// does not, as nothing watches a group it has not seen. A position
    /// reports whether it moved the chat in its list.
    #[test]
    fn writers_report_only_real_changes() {
        use crate::types::{BasicGroup, ChatPosition, Supergroup};
        let (_store, writer) = StoreWriter::for_test();
        let group = |status: &str| {
            Supergroup::parse(&serde_json::json!({"id": 11, "status": {"@type": status}}))
        };
        assert!(!writer.upsert_supergroup(group("chatMemberStatusMember")));
        assert!(!writer.upsert_supergroup(group("chatMemberStatusMember")));
        assert!(writer.upsert_supergroup(group("chatMemberStatusLeft")));
        let basic = |status: &str| {
            BasicGroup::parse(&serde_json::json!({"id": 12, "status": {"@type": status}}))
        };
        assert!(!writer.upsert_basic_group(basic("chatMemberStatusMember")));
        assert!(!writer.upsert_basic_group(basic("chatMemberStatusMember")));
        assert!(writer.upsert_basic_group(basic("chatMemberStatusLeft")));
        let at = |order: &str| {
            ChatPosition::parse(&serde_json::json!({
                "list": {"@type": "chatListMain"}, "order": order, "is_pinned": false,
            }))
        };
        assert!(writer.set_position(7, &at("10")));
        assert!(!writer.set_position(7, &at("10")));
        assert!(writer.set_position(7, &at("0")));
    }

    /// A sender is named from the store: a person by name, a chat posting
    /// as itself by title; a forward by its origin, a hidden user by the
    /// name the origin carries.
    #[test]
    fn senders_and_forward_origins_are_named_from_the_store() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_user(crate::types::test_user(3, "Alice", "Lee"));
        writer.upsert_chat(crate::types::test_chat(-100, "News"));
        let mut message = crate::types::test_message(1, 0, 3, false);
        assert_eq!(store.sender_name(&message), "Alice Lee");
        message.sender_user_id = None;
        message.sender_chat_id = Some(-100);
        assert_eq!(store.sender_name(&message), "News");
        assert_eq!(
            store.forward_source_name(&ForwardOrigin::User(3)),
            "Alice Lee"
        );
        assert_eq!(
            store.forward_source_name(&ForwardOrigin::HiddenUser {
                name: "Anon".into()
            }),
            "Anon"
        );
    }

    /// `my_id` is an int64, which TDLib writes as a JSON string; the limits
    /// have their documented defaults until a positive value arrives.
    #[test]
    fn options_are_read_from_tdlibs_shapes_and_limits_keep_their_defaults() {
        let (store, writer) = StoreWriter::for_test();
        assert_eq!(store.message_text_length_max(), 4096);
        assert_eq!(store.poll_answer_count_max(), crate::poll::MAX_OPTIONS);
        assert_eq!(store.message_caption_length_max(), 1024);
        writer.set_option(
            "my_id",
            &serde_json::json!({"@type": "optionValueInteger", "value": "777000123"}),
        );
        assert_eq!(store.my_id(), 777_000_123);
        for name in [
            "message_text_length_max",
            "poll_answer_count_max",
            "message_caption_length_max",
        ] {
            writer.set_option(
                name,
                &serde_json::json!({"@type": "optionValueInteger", "value": 0}),
            );
        }
        assert_eq!(store.message_text_length_max(), 4096);
        assert_eq!(store.poll_answer_count_max(), crate::poll::MAX_OPTIONS);
        assert_eq!(store.message_caption_length_max(), 1024);
        writer.set_option(
            "message_text_length_max",
            &serde_json::json!({"value": "5000"}),
        );
        writer.set_option("poll_answer_count_max", &serde_json::json!({"value": 12}));
        writer.set_option(
            "message_caption_length_max",
            &serde_json::json!({"value": 2048}),
        );
        assert_eq!(store.message_text_length_max(), 5000);
        assert_eq!(store.poll_answer_count_max(), 12);
        assert_eq!(store.message_caption_length_max(), 2048);
    }

    /// A call consumer's cursor is a sequence number; restarting the count
    /// would hide every packet until it passed the old cursor again.
    #[test]
    fn the_signaling_sequence_keeps_counting_across_a_clear() {
        let (store, writer) = StoreWriter::for_test();
        let before = writer.push_call_signal(7, vec![1]);
        writer.clear();
        let after = writer.push_call_signal(7, vec![2]);
        assert!(after > before);
        assert_eq!(store.call_signals_after(7, before).len(), 1);
    }

    #[test]
    fn a_notification_resync_is_not_synchronized_until_it_finishes() {
        let (store, writer) = StoreWriter::for_test();
        writer.finish_notification_sync();
        writer.set_notification_group(1, 7, NotificationGroupKind::Messages);
        assert!(store.notifications_synchronized());
        writer.reset_notifications();
        assert!(
            !store.notifications_synchronized(),
            "an empty mirror mid-resync read as complete"
        );
        assert!(writer.notification_group(1).is_none());
        writer.finish_notification_sync();
        assert!(store.notifications_synchronized());
    }

    /// Chat 7 with person 3, whose permissions allow text and voice notes,
    /// so that only the person and the store decide what may be sent.
    fn chat_with_person_3(title: &str, block_list: serde_json::Value) -> Chat {
        Chat::parse(&serde_json::json!({
            "id": 7,
            "type": {"@type": "chatTypePrivate", "user_id": 3},
            "title": title,
            "permissions": {"can_send_basic_messages": true, "can_send_voice_notes": true},
            "block_list": block_list,
        }))
    }

    fn private_chat(id: ChatId, user_id: UserId) -> Chat {
        Chat::parse(&serde_json::json!({
            "id": id,
            "type": {"@type": "chatTypePrivate", "user_id": user_id},
            "title": "Alice",
        }))
    }

    fn secret_chat(id: ChatId, user_id: UserId, secret_chat_id: SecretChatId) -> Chat {
        Chat::parse(&serde_json::json!({
            "id": id,
            "type": {
                "@type": "chatTypeSecret",
                "user_id": user_id,
                "secret_chat_id": secret_chat_id,
            },
            "title": "Alice",
        }))
    }

    /// The lookups the reducer makes per update, answered without a scan —
    /// and kept right as chats arrive, change and go.
    #[test]
    fn reverse_lookups_follow_every_chat_write() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_chat(private_chat(3, 3));
        writer.upsert_chat(secret_chat(-40, 3, 9));
        let mut peers = store.chats_with_peer(3);
        peers.sort_unstable();
        assert_eq!(peers, vec![-40, 3]);
        assert_eq!(store.chat_id_for_secret_chat(9), Some(-40));
        assert!(store.chats_with_peer(4).is_empty());

        // A video chat starts, then moves to another call.
        let call = |id: GroupCallId| {
            VideoChat::parse(&serde_json::json!({"group_call_id": id, "has_participants": true}))
        };
        assert!(writer.with_chat_mut(3, |chat| chat.video_chat = call(21)));
        assert_eq!(store.chat_id_for_group_call(21), Some(3));
        assert!(writer.with_chat_mut(3, |chat| chat.video_chat = call(22)));
        assert_eq!(store.chat_id_for_group_call(21), None);
        assert_eq!(store.chat_id_for_group_call(22), Some(3));

        // A chat replaced wholesale by one about someone else.
        writer.upsert_chat(private_chat(-40, 5));
        assert_eq!(store.chats_with_peer(3), vec![3]);
        assert_eq!(store.chats_with_peer(5), vec![-40]);
        assert_eq!(store.chat_id_for_secret_chat(9), None);

        writer.clear();
        assert!(store.chats_with_peer(3).is_empty());
        assert_eq!(store.chat_id_for_group_call(22), None);
    }

    /// One reader's panic, or the reducer's, must not become a panic in
    /// every later reader.
    #[test]
    fn a_poisoned_lock_is_still_readable() {
        let (store, writer) = StoreWriter::for_test();
        writer.upsert_chat(private_chat(3, 3));
        // The way a reducer closure poisons it: a panic while it holds the
        // write lock.
        std::thread::scope(|scope| {
            let panicked = scope
                .spawn(|| writer.with_chat_mut(3, |_| panic!("a reducer closure panicked")))
                .join();
            assert!(panicked.is_err());
        });
        assert!(store.chats.is_poisoned(), "the panic poisoned the lock");
        assert_eq!(store.chat(3).map(|chat| chat.id), Some(3));
        assert!(writer.with_chat_mut(3, |chat| chat.title = "Bob".into()));
    }

    #[test]
    fn notification_sync_distinguishes_an_empty_snapshot_from_not_started() {
        let (store, writer) = StoreWriter::for_test();
        assert!(!store.notifications_synchronized());
        writer.finish_notification_sync();
        assert!(store.notifications_synchronized());
        writer.clear();
        assert!(!store.notifications_synchronized());
    }
}
