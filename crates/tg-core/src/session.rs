//! Per-account session: TDLib client + store + reducer task + typed
//! operation API. The GTK layer talks only to this facade; it never sees raw
//! TDLib updates (ADR-2).

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use td_client::{TdError, TdHandle, TdResult, TdRuntime};
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::account::{
    ActiveSession, AutoDownload, BlockedSender, ChatFolder, Language, NetworkKind, NetworkStats,
    NotificationScope, PasswordState, PrivacyRules, PrivacySetting, ProxyEntry, ProxyKind,
    ScopeSettings, StickerSet, StorageStats, WebSession,
};
use crate::commands::BotCommand;
use crate::config::ApiCredentials;
use crate::events::{EventFilter, EventHub, SemanticEvent};
use crate::links::{ChatInvite, ChatJoin, MessageLinkTarget, TelegramLink};
use crate::loader::HistoryRequest;
use crate::mentions::MentionCandidate;
use crate::payment;
use crate::reducer::{self, BootstrapConfig, MessageCache, Reducer};
use crate::store::{Store, StoreWriter};
use crate::types::*;

/// Global tokio runtime backing all sessions. The GTK main loop awaits
/// session futures directly (they are runtime-agnostic); anything needing
/// timers or detached spawning runs here.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("tg-core")
            .build()
            .expect("tokio runtime")
    })
}

/// How long [`Session::close`] waits for `authorizationStateClosed` before
/// giving up on a tidy shutdown.
const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub struct Session {
    pub store: Arc<Store>,
    pub hub: EventHub,
    auth_rx: watch::Receiver<AuthState>,
    connection_rx: watch::Receiver<ConnectionState>,
    handle: TdHandle,
    messages: Arc<Mutex<MessageCache>>,
}

impl Session {
    /// Creates the TDLib client, spawns the reducer, and nudges TDLib so the
    /// authorization state machine starts (first request triggers
    /// `authorizationStateWaitTdlibParameters`).
    pub fn start(credentials: &ApiCredentials, session_dir: std::path::PathBuf) -> Arc<Session> {
        std::fs::create_dir_all(&session_dir).ok();
        let (handle, updates) = TdRuntime::global().create_client();
        let store = Arc::new(Store::default());
        let hub = EventHub::default();
        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitTdlibParameters);
        let (connection_tx, connection_rx) = watch::channel(ConnectionState::Connecting);
        let messages = Arc::new(Mutex::new(MessageCache::default()));

        let reducer = Reducer {
            writer: StoreWriter {
                store: Arc::clone(&store),
            },
            hub: hub.clone(),
            auth_tx,
            connection_tx,
            handle: handle.clone(),
            bootstrap: BootstrapConfig {
                api_id: credentials.api_id,
                api_hash: credentials.api_hash.clone(),
                database_directory: session_dir.to_string_lossy().into_owned(),
                use_test_dc: std::env::var_os("LINGRAM_TEST_DC").is_some(),
            },
            messages: Arc::clone(&messages),
        };
        runtime().spawn(reducer::run(reducer, updates));

        let session = Arc::new(Session {
            store,
            hub,
            auth_rx,
            connection_rx,
            handle,
            messages,
        });
        session.spawn_send(json!({"@type": "getOption", "name": "version"}));
        session
    }

    pub fn auth_state(&self) -> watch::Receiver<AuthState> {
        self.auth_rx.clone()
    }

    pub fn connection_state(&self) -> watch::Receiver<ConnectionState> {
        self.connection_rx.clone()
    }

    pub fn subscribe(
        &self,
        filter: EventFilter,
    ) -> tokio::sync::mpsc::UnboundedReceiver<SemanticEvent> {
        self.hub.subscribe(filter)
    }

    /// Live-update message payload cache (ADR-2 store re-read).
    pub fn cached_message(&self, chat_id: ChatId, message_id: MessageId) -> Option<Message> {
        self.messages
            .lock()
            .expect("message cache lock")
            .get(chat_id, message_id)
    }

    /// Fire-and-forget request from any thread.
    fn spawn_send(&self, request: Value) {
        let handle = self.handle.clone();
        runtime().spawn(async move {
            let ty = request["@type"].as_str().unwrap_or("?").to_owned();
            if let Err(e) = handle.send_raw(request).await {
                tracing::debug!(request = %ty, error = %e, "background request failed");
            }
        });
    }

    // -- Authentication --------------------------------------------------

    pub async fn submit_phone(&self, phone: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAuthenticationPhoneNumber",
                "phone_number": phone,
            }))
            .await
            .map(drop)
    }

    pub async fn submit_code(&self, code: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "checkAuthenticationCode", "code": code}))
            .await
            .map(drop)
    }

    pub async fn request_qr_authentication(&self, other_user_ids: &[UserId]) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "requestQrCodeAuthentication",
                "other_user_ids": other_user_ids,
            }))
            .await
            .map(drop)
    }

    pub async fn submit_email_address(&self, email_address: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAuthenticationEmailAddress",
                "email_address": email_address,
            }))
            .await
            .map(drop)
    }

    pub async fn submit_email_code(&self, code: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "checkAuthenticationEmailCode",
                "code": {
                    "@type": "emailAddressAuthenticationCode",
                    "code": code,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn resend_authentication_code(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "resendAuthenticationCode", "reason": null}))
            .await
            .map(drop)
    }

    pub async fn submit_password(&self, password: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "checkAuthenticationPassword",
                "password": &*password,
            }))
            .await
            .map(drop)
    }

    pub async fn request_password_recovery(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "requestAuthenticationPasswordRecovery"}))
            .await
            .map(drop)
    }

    pub async fn check_password_recovery_code(
        &self,
        recovery_code: Zeroizing<String>,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "checkAuthenticationPasswordRecoveryCode",
                "recovery_code": &*recovery_code,
            }))
            .await
            .map(drop)
    }

    pub async fn recover_password(
        &self,
        recovery_code: Zeroizing<String>,
        new_password: Zeroizing<String>,
        new_hint: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "recoverAuthenticationPassword",
                "recovery_code": &*recovery_code,
                "new_password": &*new_password,
                "new_hint": new_hint,
            }))
            .await
            .map(drop)
    }

    pub async fn register(&self, first_name: &str, last_name: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "registerUser",
                "first_name": first_name,
                "last_name": last_name,
                "disable_notification": false,
            }))
            .await
            .map(drop)
    }

    pub fn logout(&self) {
        self.spawn_send(json!({"@type": "logOut"}));
    }

    /// Shuts the TDLib client down and waits for it to let go of the
    /// database, then drops its update route.
    ///
    /// Deleting an account directory before this resolves corrupts the
    /// database TDLib still has open, so account removal must await it. The
    /// wait is bounded: a client that never reports `Closed` must not wedge
    /// the account switch, and the worst case of giving up early is a stale
    /// directory, not a crash.
    ///
    /// The returned future is runtime-agnostic — the work runs on the tg-core
    /// runtime, so the GTK main loop can await it directly.
    pub fn close(&self) -> impl std::future::Future<Output = ()> + 'static {
        let handle = self.handle.clone();
        let mut auth = self.auth_rx.clone();
        let task = runtime().spawn(async move {
            if *auth.borrow_and_update() != AuthState::Closed {
                if let Err(e) = handle.send_raw(json!({"@type": "close"})).await {
                    tracing::debug!(error = %e, "close request failed");
                }
                let closed = async {
                    while *auth.borrow_and_update() != AuthState::Closed {
                        if auth.changed().await.is_err() {
                            break;
                        }
                    }
                };
                if tokio::time::timeout(CLOSE_TIMEOUT, closed).await.is_err() {
                    tracing::warn!("TDLib client did not report closed in time");
                }
            }
            TdRuntime::global().unregister_client(handle.client_id());
        });
        async move {
            if let Err(e) = task.await {
                tracing::warn!(error = %e, "close task failed");
            }
        }
    }

    /// Window-activation mirror: TDLib "online" follows window focus
    /// (`interaction-invariants.md §11`).
    pub fn set_online(&self, online: bool) {
        self.spawn_send(json!({
            "@type": "setOption",
            "name": "online",
            "value": {"@type": "optionValueBoolean", "value": online},
        }));
    }

    /// Removes one TDLib notification after it has become too old to present.
    /// Normal desktop dismissal is handled by the shell and does not clear
    /// Telegram's notification state.
    pub fn remove_notification(&self, key: NotificationKey) {
        self.spawn_send(json!({
            "@type": "removeNotification",
            "notification_group_id": key.group_id,
            "notification_id": key.id,
        }));
    }

    // -- Chat list -------------------------------------------------------

    /// The `loadChats` contract (`shared-architecture.md §4`): ask TDLib to
    /// extend the ordered index when it is short; chats arrive as updates
    /// (the response is only a completion signal); error 404 = end of list.
    pub async fn ensure_chat_list(&self, list: ChatListKey, target_len: usize) {
        let (have, full) = self
            .store
            .with_chat_list(list, |idx| (idx.len(), idx.have_full));
        if full || have >= target_len {
            return;
        }
        let missing = (target_len - have).max(20) as i64;
        let result = self
            .handle
            .send_raw(json!({
                "@type": "loadChats",
                "chat_list": list.to_json(),
                "limit": missing,
            }))
            .await;
        match result {
            Ok(_) => {}
            Err(e) if e.is_not_found() => self.store.mark_list_full_readside(list),
            Err(e) => tracing::debug!(error = %e, "loadChats failed"),
        }
    }

    // -- Search ----------------------------------------------------------

    /// Runs the three chat searches Unigram issues and returns them grouped
    /// (`SearchChatsViewModel.LoadChatsAndContacts*`, `LoadGlobalSearch`).
    /// Errors in one section never blank the others — a failed global lookup
    /// still leaves the local matches usable.
    pub async fn search_chats(&self, query: &str) -> crate::search::RawResults {
        let query = crate::search::normalize_query(query);
        if query.is_empty() {
            return crate::search::RawResults::default();
        }
        let (local, on_server, public) = tokio::join!(
            self.search_call(json!({
                "@type": "searchChats", "query": query, "limit": 50
            })),
            self.search_call(json!({
                "@type": "searchChatsOnServer", "query": query, "limit": 50
            })),
            self.search_call(json!({"@type": "searchPublicChats", "query": query})),
        );
        crate::search::RawResults {
            local,
            on_server,
            public,
        }
    }

    async fn search_call(&self, request: Value) -> Vec<Chat> {
        let name = request["@type"].as_str().unwrap_or("?").to_owned();
        match self.handle.send_raw(request).await {
            Ok(response) => self.resolve_chats(&response).await,
            Err(e) => {
                tracing::debug!(request = %name, error = %e, "chat search failed");
                Vec::new()
            }
        }
    }

    /// Turns a TDLib `chats` response into chat objects.
    ///
    /// The ids may name chats the reducer has not applied yet: TDLib sends
    /// `updateNewChat` before the response, but the update travels through
    /// the reducer's queue while the response resolves here, so a store miss
    /// is expected rather than exceptional — fall back to `getChat`.
    async fn resolve_chats(&self, response: &Value) -> Vec<Chat> {
        let ids: Vec<ChatId> = response["chat_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let mut chats = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(chat) = self.store.chat(id) {
                chats.push(chat);
            } else if let Ok(chat) = self.get_chat(id).await {
                chats.push(chat);
            }
        }
        chats
    }

    pub async fn get_chat(&self, chat_id: ChatId) -> TdResult<Chat> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        Ok(Chat::parse(&v))
    }

    /// Resolves an exact `@username` to a chat, creating the private chat if
    /// needed so it can be opened and written to.
    pub async fn search_public_chat(&self, username: &str) -> TdResult<Chat> {
        let username = crate::search::normalize_query(username);
        // TDLib promises `updateNewChat` before returning the chat, but the
        // reducer consumes that update on another task. Subscribe first and
        // do not hand GTK an id until the Store can actually open it.
        let mut events = self.subscribe(EventFilter::ChatList);
        let v = self
            .handle
            .send_raw(json!({"@type": "searchPublicChat", "username": username}))
            .await?;
        let chat = Chat::parse(&v);
        self.wait_for_chat(chat.id, &mut events).await?;
        Ok(chat)
    }

    /// Resolves a Telegram application link through TDLib. The caller only
    /// receives the internal kinds Lingram implements; every other kind stays
    /// typed as unsupported instead of falling through to a web browser.
    pub async fn telegram_link(&self, link: &str) -> TdResult<TelegramLink> {
        let response = self.handle.send_raw(telegram_link_request(link)).await?;
        Ok(TelegramLink::parse(&response))
    }

    /// Loads the title, type, size and join policy behind a private invite.
    pub async fn check_chat_invite(&self, invite_link: &str) -> TdResult<ChatInvite> {
        let response = self
            .handle
            .send_raw(check_chat_invite_request(invite_link))
            .await?;
        Ok(ChatInvite::parse(&response))
    }

    /// Resolves a public/private message permalink and waits until its chat
    /// can be opened from the Store.
    pub async fn resolve_message_link(&self, url: &str) -> TdResult<MessageLinkTarget> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(message_link_info_request(url)).await?;
        let target = MessageLinkTarget::parse(&response);
        self.wait_for_chat(target.chat_id, &mut events).await?;
        Ok(target)
    }

    /// Joins a public group or channel that has already been resolved by
    /// username.
    pub async fn join_chat(&self, chat_id: ChatId) -> TdResult<ChatJoin> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(join_chat_request(chat_id)).await?;
        let result = ChatJoin::parse(&response);
        if let ChatJoin::Joined(joined_id) = result {
            self.wait_for_chat(joined_id, &mut events).await?;
            Ok(ChatJoin::Joined(joined_id))
        } else {
            Ok(result)
        }
    }

    /// Joins through the exact invite string TDLib returned from
    /// `getInternalLinkType`; reassembling its hash would lose subscription
    /// and join-request semantics.
    pub async fn join_chat_by_invite(&self, invite_link: &str) -> TdResult<ChatJoin> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(join_chat_by_invite_request(invite_link))
            .await?;
        let result = ChatJoin::parse(&response);
        if let ChatJoin::Joined(chat_id) = result {
            self.wait_for_chat(chat_id, &mut events).await?;
            Ok(ChatJoin::Joined(chat_id))
        } else {
            Ok(result)
        }
    }

    /// Creates or retrieves the ordinary private chat for an id-based
    /// mention, waiting for the reducer before returning its id.
    pub async fn private_chat_id(&self, user_id: UserId) -> TdResult<ChatId> {
        if user_id == 0 {
            return Err(TdError::Decode(
                "cannot create a private chat without a user".into(),
            ));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(create_private_chat_request(user_id))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createPrivateChat returned no chat identifier".into())
            })?;
        self.wait_for_chat(chat_id, &mut events).await?;
        Ok(chat_id)
    }

    async fn wait_for_chat(
        &self,
        chat_id: ChatId,
        events: &mut tokio::sync::mpsc::UnboundedReceiver<SemanticEvent>,
    ) -> TdResult<()> {
        if chat_id == 0 {
            return Err(TdError::Decode("TDLib returned no chat identifier".into()));
        }
        while self.store.chat(chat_id).is_none() {
            match events.recv().await {
                Some(event) if event.chat_id() == Some(chat_id) => {}
                Some(_) => continue,
                None => return Err(TdError::ClientClosed),
            }
        }
        Ok(())
    }

    /// Loads the server-owned information behind the clickable conversation
    /// title. This mirrors Unigram's profile navigation while keeping raw
    /// TDLib objects below the GTK boundary.
    pub async fn chat_profile(&self, chat_id: ChatId) -> TdResult<ChatProfile> {
        let chat = match self.store.chat(chat_id) {
            Some(chat) => chat,
            None => self.get_chat(chat_id).await?,
        };
        let is_saved_messages = match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                user_id != 0 && user_id == self.store.my_id()
            }
            _ => false,
        };
        // Needs the member status, which the profile itself does not carry.
        let can_set_auto_delete = crate::permissions::can_change_auto_delete(
            &chat.kind,
            self.store.member_status(&chat),
            is_saved_messages,
        );

        match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                let (raw_user, full) = tokio::join!(
                    self.handle
                        .send_raw(json!({"@type": "getUser", "user_id": user_id})),
                    self.handle
                        .send_raw(json!({"@type": "getUserFullInfo", "user_id": user_id})),
                );
                let raw_user = raw_user?;
                let full = full?;
                let user = User::parse(&raw_user);
                // The store already carries this from `updateSecretChat`; ask
                // TDLib only if the profile is opened before that landed.
                let secret_chat = match chat.kind.secret_chat_id() {
                    Some(id) => match self.store.secret_chat(id) {
                        Some(secret) => Some(secret),
                        None => self
                            .handle
                            .send_raw(json!({"@type": "getSecretChat", "secret_chat_id": id}))
                            .await
                            .ok()
                            .map(|raw| SecretChat::parse(&raw)),
                    },
                    None => None,
                };
                Ok(ChatProfile {
                    title: if chat.title.trim().is_empty() {
                        user.full_name()
                    } else {
                        chat.title.clone()
                    },
                    kind: chat.kind,
                    user_kind: Some(user.kind),
                    is_saved_messages,
                    username: primary_username(&raw_user),
                    phone_number: user.phone_number,
                    about: full["bio"]["text"].as_str().unwrap_or("").to_owned(),
                    presence: Some(UserPresence::parse(&raw_user["status"])),
                    is_premium: user.is_premium,
                    member_count: None,
                    invite_link: String::new(),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    secret_chat,
                })
            }
            ChatKind::BasicGroup => {
                let (group, full) = tokio::join!(
                    self.handle.send_raw(json!({
                        "@type": "getBasicGroup",
                        "basic_group_id": chat.basic_group_id,
                    })),
                    self.handle.send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    })),
                );
                let group = group?;
                let full = full?;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: String::new(),
                    phone_number: String::new(),
                    about: full["description"].as_str().unwrap_or("").to_owned(),
                    presence: None,
                    is_premium: false,
                    member_count: group["member_count"].as_i64(),
                    invite_link: invite_link(&full),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    secret_chat: None,
                })
            }
            ChatKind::Supergroup { .. } => {
                let (group, full) = tokio::join!(
                    self.handle.send_raw(json!({
                        "@type": "getSupergroup",
                        "supergroup_id": chat.supergroup_id,
                    })),
                    self.handle.send_raw(json!({
                        "@type": "getSupergroupFullInfo",
                        "supergroup_id": chat.supergroup_id,
                    })),
                );
                let group = group?;
                let full = full?;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: primary_username(&group),
                    phone_number: String::new(),
                    about: full["description"].as_str().unwrap_or("").to_owned(),
                    presence: None,
                    is_premium: false,
                    member_count: full["member_count"]
                        .as_i64()
                        .or_else(|| group["member_count"].as_i64()),
                    invite_link: invite_link(&full),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    secret_chat: None,
                })
            }
        }
    }

    /// Searches one conversation with TDLib-owned pagination. Secret chats
    /// use their dedicated string-offset request; every other chat uses the
    /// `next_from_message_id` returned by `searchChatMessages`.
    pub async fn search_chat_messages(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
        next: Option<&ChatMessageSearchOffset>,
        limit: i64,
    ) -> TdResult<ChatMessageSearchPage> {
        let chat = match self.store.chat(chat_id) {
            Some(chat) => chat,
            None => self.get_chat(chat_id).await?,
        };
        let secret = matches!(chat.kind, ChatKind::Secret { .. });
        let request = chat_message_search_request(chat_id, topic, query, secret, next, limit);
        let response = self.handle.send_raw(request).await?;
        Ok(parse_chat_message_search_page(&response, secret))
    }

    // -- History ---------------------------------------------------------

    /// Resolves the discussion attached to a channel post. TDLib places a
    /// channel thread in the linked supergroup, so subscribe before the
    /// request and wait until the reducer has made that returned chat usable.
    pub async fn message_thread(
        &self,
        source_chat_id: ChatId,
        source_message_id: MessageId,
    ) -> TdResult<MessageThreadInfo> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getMessageThread",
                "chat_id": source_chat_id,
                "message_id": source_message_id,
            }))
            .await?;
        let info = MessageThreadInfo::parse(&response)
            .ok_or_else(|| TdError::Decode("getMessageThread returned no thread".into()))?;
        self.wait_for_chat(info.chat_id, &mut events).await?;
        {
            let mut cache = self.messages.lock().expect("message cache lock");
            for message in &info.messages {
                cache.insert(message.clone());
            }
        }
        Ok(info)
    }

    /// Executes one scoped `HistoryRequest` from the loader. Returns messages
    /// in TDLib order (newest first).
    pub async fn fetch_history(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        request: &HistoryRequest,
    ) -> TdResult<Vec<Message>> {
        let request = history_request(chat_id, topic, request);
        let response = self.handle.send_raw(request).await?;
        let messages = parse_messages(&response);
        {
            let mut cache = self.messages.lock().expect("message cache lock");
            for message in &messages {
                cache.insert(message.clone());
            }
        }
        Ok(messages)
    }

    pub async fn get_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<Message> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessage",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await?;
        let message = Message::parse(&v);
        self.messages
            .lock()
            .expect("message cache lock")
            .insert(message.clone());
        Ok(message)
    }

    pub async fn set_poll_answer(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        option_ids: &[i32],
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setPollAnswer",
                "chat_id": chat_id,
                "message_id": message_id,
                "option_ids": option_ids,
            }))
            .await
            .map(drop)
    }

    pub async fn get_message_properties(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<MessageProperties> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageProperties",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await?;
        Ok(MessageProperties::parse(&v))
    }

    /// Available reactions are message-specific and server-controlled. This
    /// mirrors Unigram's `GetMessageAvailableReactions` flow instead of
    /// hardcoding Telegram's changing emoji set.
    pub async fn message_available_reactions(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<Vec<AvailableReaction>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageAvailableReactions",
                "chat_id": chat_id,
                "message_id": message_id,
                "row_size": 8,
            }))
            .await?;
        let mut reactions = parse_available_reactions(&v);

        // TDLib includes Premium-only entries so clients can advertise them.
        // Lingram has no promotional purchase surface, therefore this picker
        // shows only reactions the signed-in account can actually send.
        if reactions.iter().any(|reaction| reaction.needs_premium) {
            let premium = match self.store.user(self.store.my_id()) {
                Some(me) => me.is_premium,
                None => self.get_me().await.map(|me| me.is_premium).unwrap_or(false),
            };
            if !premium {
                reactions.retain(|reaction| !reaction.needs_premium);
            }
        }

        let custom_ids: Vec<i64> = reactions
            .iter()
            .filter_map(|reaction| reaction.reaction_type.custom_emoji_id())
            .collect();
        if !custom_ids.is_empty() {
            let labels = self
                .custom_emoji_labels(custom_ids)
                .await
                .unwrap_or_default();
            for reaction in &mut reactions {
                if let Some(id) = reaction.reaction_type.custom_emoji_id() {
                    if let Some(label) = labels.get(&id).filter(|label| !label.is_empty()) {
                        reaction.label.clone_from(label);
                    }
                }
            }
        }
        Ok(reactions)
    }

    /// Resolves custom reaction identifiers to the Unicode alternative text
    /// TDLib stores on their stickers.
    pub async fn custom_emoji_labels(
        &self,
        custom_emoji_ids: Vec<i64>,
    ) -> TdResult<std::collections::HashMap<i64, String>> {
        if custom_emoji_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getCustomEmojiStickers",
                "custom_emoji_ids": custom_emoji_ids,
            }))
            .await?;
        let mut labels = std::collections::HashMap::new();
        if let Some(stickers) = response["stickers"].as_array() {
            for sticker in stickers {
                let raw_id = &sticker["full_type"]["custom_emoji_id"];
                let id = raw_id
                    .as_i64()
                    .or_else(|| raw_id.as_str().and_then(|value| value.parse().ok()))
                    .unwrap_or(0);
                if id != 0 {
                    labels.insert(id, sticker["emoji"].as_str().unwrap_or("").to_owned());
                }
            }
        }
        Ok(labels)
    }

    pub async fn set_message_reaction(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        reaction_type: &ReactionType,
        remove: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(message_reaction_request(
                chat_id,
                message_id,
                reaction_type,
                remove,
            ))
            .await
            .map(drop)
    }

    /// TDLib decides read state; the client only reports visibility
    /// (`interaction-invariants.md §2`).
    pub fn view_messages(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        message_ids: Vec<MessageId>,
    ) {
        if message_ids.is_empty() {
            return;
        }
        self.spawn_send(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            "source": {
                "@type": if topic.is_some() {
                    "messageSourceMessageThreadHistory"
                } else {
                    "messageSourceChatHistory"
                }
            },
            "force_read": false,
        }));
    }

    pub fn open_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "openChat", "chat_id": chat_id}));
    }

    pub fn close_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "closeChat", "chat_id": chat_id}));
    }

    // -- One-to-one calls ------------------------------------------------

    pub async fn create_call(
        &self,
        user_id: UserId,
        protocol: &CallProtocol,
        is_video: bool,
    ) -> TdResult<CallId> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "createCall",
                "user_id": user_id,
                "protocol": protocol.to_json(),
                "is_video": is_video,
            }))
            .await?;
        Ok(response["id"].as_i64().unwrap_or(0) as CallId)
    }

    // ----------------------------------------------------------------
    // Group calls (video chats)
    // ----------------------------------------------------------------

    /// Creates a chat's video chat. `start_date` of 0 starts it now.
    pub async fn create_video_chat(
        &self,
        chat_id: ChatId,
        title: &str,
        start_date: i32,
    ) -> TdResult<GroupCallId> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "createVideoChat",
                "chat_id": chat_id,
                "title": title,
                "start_date": start_date,
                "is_rtmp_stream": false,
            }))
            .await?;
        Ok(response["id"].as_i64().unwrap_or(0) as GroupCallId)
    }

    pub async fn get_group_call(&self, group_call_id: GroupCallId) -> TdResult<GroupCall> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getGroupCall",
                "group_call_id": group_call_id,
            }))
            .await?;
        Ok(GroupCall::parse(&response))
    }

    /// Joins a chat-bound video chat. `payload` is the join payload the call
    /// engine produced; the reply is the response payload it needs back.
    pub async fn join_video_chat(
        &self,
        group_call_id: GroupCallId,
        participant_id: Option<MessageSender>,
        audio_source_id: i32,
        payload: &str,
        is_muted: bool,
    ) -> TdResult<String> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "joinVideoChat",
                "group_call_id": group_call_id,
                "participant_id": participant_id.map(MessageSender::to_json),
                "join_parameters": {
                    "@type": "groupCallJoinParameters",
                    "audio_source_id": audio_source_id,
                    "payload": payload,
                    "is_muted": is_muted,
                    "is_my_video_enabled": false,
                },
                "invite_hash": "",
            }))
            .await?;
        Ok(response["text"].as_str().unwrap_or("").to_owned())
    }

    pub async fn leave_group_call(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "leaveGroupCall",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    /// Ends the call for everyone. Requires `can_be_managed`.
    pub async fn end_group_call(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "endGroupCall",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    pub async fn start_scheduled_video_chat(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "startScheduledVideoChat",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_video_chat_start_notification(
        &self,
        group_call_id: GroupCallId,
        enabled: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleVideoChatEnabledStartNotification",
                "group_call_id": group_call_id,
                "enabled_start_notification": enabled,
            }))
            .await
            .map(drop)
    }

    /// Asks TDLib for more participants; they arrive as
    /// `updateGroupCallParticipant`, never as a reply.
    pub async fn load_group_call_participants(
        &self,
        group_call_id: GroupCallId,
        limit: i32,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "loadGroupCallParticipants",
                "group_call_id": group_call_id,
                "limit": limit,
            }))
            .await
            .map(drop)
    }

    /// Mutes or unmutes a participant. For oneself this is the server half of
    /// the mute button; for anyone else it needs `can_be_managed`.
    pub async fn toggle_group_call_participant_is_muted(
        &self,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
        is_muted: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleGroupCallParticipantIsMuted",
                "group_call_id": group_call_id,
                "participant_id": participant_id.to_json(),
                "is_muted": is_muted,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_group_call_participant_hand(
        &self,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
        is_hand_raised: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleGroupCallParticipantIsHandRaised",
                "group_call_id": group_call_id,
                "participant_id": participant_id.to_json(),
                "is_hand_raised": is_hand_raised,
            }))
            .await
            .map(drop)
    }

    /// Tells TDLib this source is speaking, which is what moves a participant
    /// up the list and fills `recent_speakers`.
    pub async fn set_group_call_participant_is_speaking(
        &self,
        group_call_id: GroupCallId,
        audio_source: i32,
        is_speaking: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setGroupCallParticipantIsSpeaking",
                "group_call_id": group_call_id,
                "audio_source": audio_source,
                "is_speaking": is_speaking,
            }))
            .await
            .map(drop)
    }

    pub async fn set_video_chat_title(
        &self,
        group_call_id: GroupCallId,
        title: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setVideoChatTitle",
                "group_call_id": group_call_id,
                "title": title,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_video_chat_mute_new_participants(
        &self,
        group_call_id: GroupCallId,
        mute_new_participants: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleVideoChatMuteNewParticipants",
                "group_call_id": group_call_id,
                "mute_new_participants": mute_new_participants,
            }))
            .await
            .map(drop)
    }

    pub async fn get_video_chat_invite_link(
        &self,
        group_call_id: GroupCallId,
        can_self_unmute: bool,
    ) -> TdResult<String> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getVideoChatInviteLink",
                "group_call_id": group_call_id,
                "can_self_unmute": can_self_unmute,
            }))
            .await?;
        Ok(response["url"].as_str().unwrap_or("").to_owned())
    }

    /// The identities this chat lets the user join a video chat as. A channel
    /// admin can appear as the channel; most chats answer with just oneself.
    pub async fn video_chat_available_participants(
        &self,
        chat_id: ChatId,
    ) -> TdResult<Vec<MessageSender>> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getVideoChatAvailableParticipants",
                "chat_id": chat_id,
            }))
            .await?;
        Ok(response["senders"]
            .as_array()
            .map(|items| items.iter().filter_map(MessageSender::parse).collect())
            .unwrap_or_default())
    }

    pub async fn set_video_chat_default_participant(
        &self,
        chat_id: ChatId,
        participant_id: MessageSender,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setVideoChatDefaultParticipant",
                "chat_id": chat_id,
                "default_participant_id": participant_id.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn accept_call(&self, call_id: CallId, protocol: &CallProtocol) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "acceptCall",
                "call_id": call_id,
                "protocol": protocol.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn send_call_signaling_data(&self, call_id: CallId, data: &[u8]) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "sendCallSignalingData",
                "call_id": call_id,
                "data": crate::waveform::base64(data),
            }))
            .await
            .map(drop)
    }

    pub async fn discard_call(
        &self,
        call_id: CallId,
        disconnected: bool,
        duration: i32,
        is_video: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "discardCall",
                "call_id": call_id,
                "is_disconnected": disconnected,
                "invite_link": "",
                "duration": duration,
                "is_video": is_video,
                "connection_id": 0,
            }))
            .await
            .map(drop)
    }

    pub async fn move_chat_to_list(&self, chat_id: ChatId, list: ChatListKey) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "addChatToList",
                "chat_id": chat_id,
                "chat_list": list.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn set_chat_pinned(
        &self,
        chat_id: ChatId,
        list: ChatListKey,
        pinned: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleChatIsPinned",
                "chat_list": list.to_json(),
                "chat_id": chat_id,
                "is_pinned": pinned,
            }))
            .await
            .map(drop)
    }

    /// Preserves every per-chat notification flag while changing only the
    /// mute duration, as Unigram's notification service does.
    pub async fn set_chat_muted(&self, chat_id: ChatId, muted: bool) -> TdResult<()> {
        let chat = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let mut settings = chat["notification_settings"].clone();
        if !settings.is_object() {
            return Err(TdError::Decode(
                "getChat returned no notification settings".into(),
            ));
        }
        settings["use_default_mute_for"] = Value::Bool(false);
        // Unigram uses this long-but-valid duration for "mute indefinitely".
        settings["mute_for"] = Value::from(if muted { 632_053_052_i64 } else { 0 });
        self.handle
            .send_raw(json!({
                "@type": "setChatNotificationSettings",
                "chat_id": chat_id,
                "notification_settings": settings,
            }))
            .await
            .map(drop)
    }

    /// Unigram's chat-list mark command: real unread counters are cleared
    /// with their dedicated requests; otherwise the manual unread flag is
    /// toggled.
    pub async fn toggle_chat_read(&self, chat: &Chat) -> TdResult<()> {
        let has_counters = chat.unread_count > 0
            || chat.unread_mention_count > 0
            || chat.unread_reaction_count > 0;
        if !has_counters {
            return self
                .handle
                .send_raw(json!({
                    "@type": "toggleChatIsMarkedAsUnread",
                    "chat_id": chat.id,
                    "is_marked_as_unread": !chat.is_marked_as_unread,
                }))
                .await
                .map(drop);
        }
        if chat.unread_count > 0 {
            if let Some(last) = &chat.last_message {
                self.handle
                    .send_raw(json!({
                        "@type": "viewMessages",
                        "chat_id": chat.id,
                        "message_ids": [last.id],
                        "source": {"@type": "messageSourceChatList"},
                        "force_read": true,
                    }))
                    .await?;
            }
        }
        if chat.unread_mention_count > 0 {
            self.handle
                .send_raw(json!({"@type": "readAllChatMentions", "chat_id": chat.id}))
                .await?;
        }
        if chat.unread_reaction_count > 0 {
            self.handle
                .send_raw(json!({"@type": "readAllChatReactions", "chat_id": chat.id}))
                .await?;
        }
        Ok(())
    }

    /// Delete/leave semantics ported from Unigram's `DeleteChat`: group and
    /// channel rows leave membership before removing history; private chats
    /// remove their history; secret chats use TDLib's dedicated deletion.
    ///
    /// `revoke` is the "Also delete for {name}" choice and only reaches
    /// TDLib on a private chat — the only shape where
    /// `permissions::delete_offers_revoke` lets it be asked. Leaving a group
    /// is not a revoke, and `deleteChat` has no such flag.
    pub async fn delete_chat(&self, chat: &Chat, revoke: bool) -> TdResult<()> {
        match chat.kind {
            ChatKind::BasicGroup | ChatKind::Supergroup { .. } => {
                self.handle
                    .send_raw(json!({"@type": "leaveChat", "chat_id": chat.id}))
                    .await?;
                self.handle
                    .send_raw(json!({
                        "@type": "deleteChatHistory",
                        "chat_id": chat.id,
                        "remove_from_chat_list": true,
                        "revoke": false,
                    }))
                    .await
                    .map(drop)
            }
            ChatKind::Secret { .. } => self
                .handle
                .send_raw(json!({"@type": "deleteChat", "chat_id": chat.id}))
                .await
                .map(drop),
            ChatKind::Private { .. } => self
                .handle
                .send_raw(json!({
                    "@type": "deleteChatHistory",
                    "chat_id": chat.id,
                    "remove_from_chat_list": true,
                    "revoke": revoke,
                }))
                .await
                .map(drop),
        }
    }

    /// Returns the private chat with the signed-in user: Telegram's Saved
    /// Messages. Subscribe before requesting it because TDLib guarantees
    /// `updateNewChat` before the response, and the reducer must apply that
    /// update before GTK is allowed to open the returned identifier.
    pub async fn saved_messages_chat_id(&self) -> TdResult<ChatId> {
        let me = self.get_me().await?;
        if me.id == 0 {
            return Err(TdError::Decode("getMe returned no user identifier".into()));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(create_private_chat_request(me.id))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createPrivateChat returned no chat identifier".into())
            })?;

        while self.store.chat(chat_id).is_none() {
            match events.recv().await {
                Some(event) if event.chat_id() == Some(chat_id) => {}
                Some(_) => continue,
                None => return Err(TdError::ClientClosed),
            }
        }
        Ok(chat_id)
    }

    // -- Secret chats ----------------------------------------------------

    /// Creates a secret chat with a user and returns the chat to open, the
    /// port of Unigram's `CreateSecretChat` (`ProfileViewModel.cs:918`). Like
    /// Saved Messages this subscribes *before* the request: TDLib emits
    /// `updateNewChat` (and `updateSecretChat`) ahead of the response, and
    /// opening the returned id before the reducer has applied them would find
    /// an empty store.
    ///
    /// A new secret chat starts in `SecretChatState::Pending` — the other
    /// device has to come online — so the conversation that opens is
    /// deliberately one with no message box yet.
    pub async fn create_secret_chat(&self, user_id: UserId) -> TdResult<ChatId> {
        if user_id == 0 {
            return Err(TdError::Decode(
                "cannot create a secret chat without a user".into(),
            ));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(json!({"@type": "createNewSecretChat", "user_id": user_id}))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createNewSecretChat returned no chat identifier".into())
            })?;

        while self.store.chat(chat_id).is_none() {
            match events.recv().await {
                Some(event) if event.chat_id() == Some(chat_id) => {}
                Some(_) => continue,
                None => return Err(TdError::ClientClosed),
            }
        }
        Ok(chat_id)
    }

    /// Cancels a secret chat. The chat itself stays in the list, in
    /// `SecretChatState::Closed`; removing it is `delete_chat`.
    pub async fn close_secret_chat(&self, secret_chat_id: SecretChatId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "closeSecretChat",
                "secret_chat_id": secret_chat_id,
            }))
            .await
            .map(drop)
    }

    /// Sets the self-destruct timer, in seconds; 0 turns it off. TDLib
    /// answers with `updateChatMessageAutoDeleteTime` plus a service message,
    /// so nothing is written locally here.
    pub async fn set_message_auto_delete_time(
        &self,
        chat_id: ChatId,
        seconds: i64,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatMessageAutoDeleteTime",
                "chat_id": chat_id,
                "message_auto_delete_time": seconds,
            }))
            .await
            .map(drop)
    }

    // -- Messaging -------------------------------------------------------

    /// Parses markdown via TDLib `execute` (local, synchronous — the Unigram
    /// pattern), splits at `message_text_length_max`, and sends one
    /// `sendMessage` per part; the first part carries the reply header. No
    /// optimistic UI: TDLib emits the pending message via `updateNewMessage`.
    pub async fn send_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &str,
    ) -> TdResult<()> {
        self.send_formatted_text(chat_id, topic, reply_to, &FormattedText::plain(text))
            .await
    }

    pub async fn send_formatted_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &FormattedText,
    ) -> TdResult<()> {
        let formatted = parse_markdown(text);
        let limit = self.store.message_text_length_max();
        let parts = crate::composer::split_formatted_text(&formatted, limit);
        let mut first = true;
        for part in parts {
            let mut request = json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
                "topic_id": topic.map(MessageTopic::to_json),
                "input_message_content": {
                    "@type": "inputMessageText",
                    "text": part.to_json(),
                    "clear_draft": first,
                },
            });
            if first {
                if let Some(id) = reply_to {
                    request["reply_to"] = json!({
                        "@type": "inputMessageReplyToMessage",
                        "message_id": id,
                    });
                }
            }
            self.handle.send_raw(request).await?;
            first = false;
        }
        Ok(())
    }

    /// Sends a recorded voice note from a local file. TDLib uploads from the
    /// path, so the file must outlive this call — the recorder keeps it in
    /// the cache directory rather than a temporary that could vanish first.
    pub async fn send_voice_note(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        duration: i64,
        waveform: &[u8],
    ) -> TdResult<()> {
        self.handle
            .send_raw(voice_note_request(
                chat_id, topic, reply_to, path, duration, waveform,
            ))
            .await
            .map(drop)
    }

    /// Sends a local image as a Telegram photo (compressed, shown inline).
    ///
    /// Dimensions are left at 0: TDLib reads them from the file, and guessing
    /// them here would only be a way to get them wrong.
    pub async fn send_photo(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        caption: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessagePhoto",
                    "photo": {
                        "@type": "inputPhoto",
                        "photo": {"@type": "inputFileLocal", "path": path},
                        "added_sticker_file_ids": [],
                        "width": 0,
                        "height": 0,
                    },
                    "caption": parse_markdown(&FormattedText::plain(caption)).to_json(),
                    "show_caption_above_media": false,
                    "has_spoiler": false,
                }),
            ))
            .await
            .map(drop)
    }

    /// Sends a local file as a document — the uncompressed path, which is
    /// what "File" in the attach menu promises even for an image.
    pub async fn send_document(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        caption: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessageDocument",
                    "document": {
                        "@type": "inputDocument",
                        "document": {"@type": "inputFileLocal", "path": path},
                        "disable_content_type_detection": false,
                    },
                    "caption": parse_markdown(&FormattedText::plain(caption)).to_json(),
                }),
            ))
            .await
            .map(drop)
    }

    /// Sends a regular poll. The draft is normalized first, so the blank
    /// spare option the dialog always keeps never reaches TDLib.
    pub async fn send_poll(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        draft: &crate::poll::PollDraft,
    ) -> TdResult<()> {
        let draft = draft.normalized();
        let options: Vec<Value> = draft
            .options
            .iter()
            .map(|text| {
                json!({
                    "@type": "inputPollOption",
                    "text": FormattedText::plain(text.clone()).to_json(),
                })
            })
            .collect();
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessagePoll",
                    "question": FormattedText::plain(draft.question).to_json(),
                    "options": options,
                    "is_anonymous": draft.anonymous,
                    "allows_multiple_answers": draft.multiple_answers,
                    // A regular poll whose answers the sender fixed: quizzes
                    // and user-added options are not offered by this client,
                    // so nothing here may claim they are.
                    "type": {"@type": "inputPollTypeRegular", "allow_adding_options": false},
                    "open_period": 0,
                    "close_date": 0,
                    "is_closed": false,
                }),
            ))
            .await
            .map(drop)
    }

    // -- Bots ------------------------------------------------------------

    /// The commands the bots in this chat advertise, for the composer's `/`
    /// completion.
    ///
    /// A private chat has one bot and its commands need no `@bot` qualifier.
    /// A group can have several, and TDLib groups the lists by bot, so each
    /// command is tagged with the username that disambiguates it — which is
    /// also what has to be typed for the right bot to receive it.
    pub async fn bot_commands(&self, chat_id: ChatId) -> TdResult<Vec<BotCommand>> {
        let Some(chat) = self.store.chat(chat_id) else {
            return Ok(Vec::new());
        };
        match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                if self.store.user(user_id).map(|u| u.kind) != Some(UserKind::Bot) {
                    return Ok(Vec::new());
                }
                let full = self
                    .handle
                    .send_raw(json!({"@type": "getUserFullInfo", "user_id": user_id}))
                    .await?;
                Ok(parse_bot_commands(&full["bot_info"]["commands"], ""))
            }
            ChatKind::BasicGroup => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    }))
                    .await?;
                self.group_bot_commands(&full["bot_commands"]).await
            }
            ChatKind::Supergroup { .. } => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getSupergroupFullInfo",
                        "supergroup_id": chat.supergroup_id,
                    }))
                    .await?;
                self.group_bot_commands(&full["bot_commands"]).await
            }
        }
    }

    /// Users offered by Unigram's `@` completion.
    ///
    /// Mentionable members are searched only in basic groups and ordinary
    /// supergroups. Private chats and broadcast channels can still offer the
    /// account's recently used guest bots; secret chats offer neither.
    pub async fn mention_candidates(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
    ) -> TdResult<Vec<MentionCandidate>> {
        let Some(chat) = self.store.chat(chat_id) else {
            return Ok(Vec::new());
        };
        let mut users = Vec::new();
        let mut seen = std::collections::HashSet::new();

        if !matches!(chat.kind, ChatKind::Secret { .. }) {
            let top = self
                .handle
                .send_raw(json!({
                    "@type": "getTopChats",
                    "category": {"@type": "topChatCategoryGuestBots"},
                    "limit": 10,
                }))
                .await;
            if let Ok(top) = top {
                if let Some(chat_ids) = top["chat_ids"].as_array() {
                    for id in chat_ids.iter().filter_map(Value::as_i64) {
                        let guest_chat = match self.store.chat(id) {
                            Some(chat) => chat,
                            None => match self.get_chat(id).await {
                                Ok(chat) => chat,
                                Err(_) => continue,
                            },
                        };
                        let user_id = match guest_chat.kind {
                            ChatKind::Private { user_id } => user_id,
                            _ => continue,
                        };
                        let Some(candidate) = self.mention_candidate(user_id).await else {
                            continue;
                        };
                        if candidate.is_bot
                            && candidate.matches_query(query)
                            && seen.insert(candidate.user_id)
                        {
                            users.push(candidate);
                        }
                    }
                }
            }
        }

        if matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false }
        ) {
            let response = self
                .handle
                .send_raw(json!({
                    "@type": "searchChatMembers",
                    "chat_id": chat_id,
                    "query": query,
                    "limit": 20,
                    "filter": {
                        "@type": "chatMembersFilterMention",
                        "topic_id": topic.map(MessageTopic::to_json),
                    },
                }))
                .await?;
            if let Some(members) = response["members"].as_array() {
                let my_id = self.store.my_id();
                for member in members {
                    let sender = &member["member_id"];
                    if sender["@type"] != "messageSenderUser" {
                        continue;
                    }
                    let user_id = sender["user_id"].as_i64().unwrap_or(0);
                    if user_id == 0 || user_id == my_id || !seen.insert(user_id) {
                        continue;
                    }
                    if let Some(candidate) = self.mention_candidate(user_id).await {
                        users.push(candidate);
                    }
                }
            }
        }
        Ok(users)
    }

    async fn mention_candidate(&self, user_id: UserId) -> Option<MentionCandidate> {
        let user = match self.store.user(user_id) {
            Some(user) => user,
            None => self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": user_id}))
                .await
                .ok()
                .map(|raw| User::parse(&raw))?,
        };
        Some(MentionCandidate::from(&user))
    }

    /// Flattens TDLib's per-bot command lists, resolving each bot's username
    /// so `/kick@moderator` can be typed for the right one.
    async fn group_bot_commands(&self, lists: &Value) -> TdResult<Vec<BotCommand>> {
        let Some(lists) = lists.as_array() else {
            return Ok(Vec::new());
        };
        let mut commands = Vec::new();
        for entry in lists {
            let bot_user_id = entry["bot_user_id"].as_i64().unwrap_or(0);
            if bot_user_id == 0 {
                continue;
            }
            // A bot without a resolvable username still gets its commands
            // listed; the completion simply omits the qualifier, which is
            // correct whenever it is the only bot offering that name.
            let username = self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": bot_user_id}))
                .await
                .ok()
                .and_then(|user| {
                    user["usernames"]["editable_username"]
                        .as_str()
                        .map(str::to_owned)
                })
                .unwrap_or_default();
            commands.extend(parse_bot_commands(&entry["commands"], &username));
        }
        Ok(commands)
    }

    /// Presses an inline-keyboard callback button and returns whatever the
    /// bot answers with. TDLib delivers the bot's reply as the response to
    /// this request, so the shell has something to announce even when the
    /// bot sends no message at all.
    pub async fn press_callback_button(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        data: &str,
    ) -> TdResult<CallbackAnswer> {
        let answer = self
            .handle
            .send_raw(json!({
                "@type": "getCallbackQueryAnswer",
                "chat_id": chat_id,
                "message_id": message_id,
                "payload": {"@type": "callbackQueryPayloadData", "data": data},
            }))
            .await?;
        Ok(CallbackAnswer {
            text: answer["text"].as_str().unwrap_or("").to_owned(),
            url: answer["url"].as_str().unwrap_or("").to_owned(),
        })
    }

    /// Loads the checkout behind an invoice message. TDLib requires the
    /// message identity rather than data from the buy button itself.
    pub async fn payment_form(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<payment::PaymentForm> {
        let response = self
            .handle
            .send_raw(payment_form_request(chat_id, message_id))
            .await?;
        payment::PaymentForm::parse(&response).map_err(|error| TdError::Decode(error.to_string()))
    }

    /// Validates the buyer details and returns Telegram's temporary order id
    /// plus any delivery methods the bot offers.
    pub async fn validate_order_info(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        order_info: &payment::OrderInfo,
        allow_save: bool,
    ) -> TdResult<payment::ValidatedOrderInfo> {
        let response = self
            .handle
            .send_raw(validate_order_info_request(
                chat_id, message_id, order_info, allow_save,
            ))
            .await?;
        Ok(payment::ValidatedOrderInfo::parse(&response))
    }

    /// Sends the final reviewed form. A Stars form deliberately supplies no
    /// credentials; a card form supplies only the provider token, never the
    /// card number or security code.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_payment_form(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        payment_form_id: i64,
        order_info_id: &str,
        shipping_option_id: &str,
        credentials: Option<&payment::PaymentCredentials>,
        tip_amount: i64,
    ) -> TdResult<payment::PaymentResult> {
        let response = self
            .handle
            .send_raw(send_payment_form_request(
                chat_id,
                message_id,
                payment_form_id,
                order_info_id,
                shipping_option_id,
                credentials,
                tip_amount,
            ))
            .await?;
        Ok(payment::PaymentResult::parse(&response))
    }

    pub async fn edit_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
    ) -> TdResult<()> {
        self.edit_formatted_text(chat_id, message_id, &FormattedText::plain(text))
            .await
    }

    pub async fn edit_formatted_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &FormattedText,
    ) -> TdResult<()> {
        let formatted = parse_markdown(text);
        self.handle
            .send_raw(json!({
                "@type": "editMessageText",
                "chat_id": chat_id,
                "message_id": message_id,
                "input_message_content": {
                    "@type": "inputMessageText",
                    "text": formatted.to_json(),
                    "clear_draft": false,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn delete_messages(
        &self,
        chat_id: ChatId,
        message_ids: Vec<MessageId>,
        revoke: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteMessages",
                "chat_id": chat_id,
                "message_ids": message_ids,
                "revoke": revoke,
            }))
            .await
            .map(drop)
    }

    /// Failed-send recovery (`resendMessages`).
    pub async fn resend_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "resendMessages",
                "chat_id": chat_id,
                "message_ids": [message_id],
            }))
            .await
            .map(drop)
    }

    /// Forwards messages to another chat. TDLib preserves album grouping and
    /// re-orders by id itself, so the caller only sorts for determinism
    /// (`subsystem-message-operations.md`).
    pub async fn forward_messages(
        &self,
        to_chat_id: ChatId,
        from_chat_id: ChatId,
        mut message_ids: Vec<MessageId>,
        send_copy: bool,
        remove_caption: bool,
    ) -> TdResult<()> {
        message_ids.sort_unstable();
        self.handle
            .send_raw(json!({
                "@type": "forwardMessages",
                "chat_id": to_chat_id,
                "from_chat_id": from_chat_id,
                "message_ids": message_ids,
                "send_copy": send_copy,
                "remove_caption": remove_caption,
            }))
            .await
            .map(drop)
    }

    /// Public `t.me` link for a message, available only where
    /// `messageProperties.can_get_link` says so.
    pub async fn message_link(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<String> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageLink",
                "chat_id": chat_id,
                "message_id": message_id,
                "media_timestamp": 0,
                "for_album": false,
                "in_message_thread": false,
            }))
            .await?;
        Ok(v["link"].as_str().unwrap_or("").to_owned())
    }

    pub async fn pin_message(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        only_for_self: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "pinChatMessage",
                "chat_id": chat_id,
                "message_id": message_id,
                "disable_notification": false,
                "only_for_self": only_for_self,
            }))
            .await
            .map(drop)
    }

    pub async fn unpin_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "unpinChatMessage",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await
            .map(drop)
    }

    // -- Files -----------------------------------------------------------

    pub async fn get_file(&self, file_id: FileId) -> TdResult<FileRef> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getFile", "file_id": file_id}))
            .await?;
        Ok(FileRef::parse(&v))
    }

    /// Returns a file that exists on disk, downloading it if needed.
    ///
    /// Implements Unigram's verify-then-use rule: a file TDLib still calls
    /// "downloaded" may have been removed behind its back, so the path is
    /// checked and the stale entry dropped before re-downloading
    /// (`ClientService.Files.cs:100-130`). The download itself is
    /// `synchronous`, i.e. the future resolves when the bytes are on disk;
    /// progress meanwhile arrives as `updateFile` and is mirrored in the
    /// store.
    pub async fn ensure_local_file(&self, file_id: FileId) -> TdResult<FileRef> {
        self.ensure_local_file_at_priority(file_id, 32).await
    }

    /// The same verified download path with an explicit TDLib priority.
    /// Unigram uses 1 for gallery thumbnails, 16 for automatically loaded
    /// full photos, and 32 for an explicit retry/download action.
    pub async fn ensure_local_file_at_priority(
        &self,
        file_id: FileId,
        priority: i64,
    ) -> TdResult<FileRef> {
        let current = self.get_file(file_id).await?;
        if let Some(path) = current.ready_path() {
            if std::path::Path::new(path).exists() {
                return Ok(current);
            }
            if let Err(e) = self
                .handle
                .send_raw(json!({"@type": "deleteFile", "file_id": file_id}))
                .await
            {
                tracing::debug!(error = %e, "deleteFile before re-download failed");
            }
        }
        let v = self
            .handle
            .send_raw(download_file_request(file_id, priority, true))
            .await?;
        Ok(FileRef::parse(&v))
    }

    /// Starts a low-cost background download without waiting for the bytes.
    /// The conversation header uses this for only its current small photo,
    /// matching Unigram's priority-1 avatar prefetch.
    pub fn prefetch_file(&self, file_id: FileId, priority: i64) {
        if file_id != 0 {
            self.spawn_send(download_file_request(file_id, priority, false));
        }
    }

    pub fn cancel_file_download(&self, file_id: FileId) {
        if file_id != 0 {
            self.spawn_send(cancel_file_download_request(file_id));
        }
    }

    /// Marks voice/video notes as listened, which is what clears the "Not
    /// played" state in every client.
    pub fn open_message_content(&self, chat_id: ChatId, message_id: MessageId) {
        self.spawn_send(json!({
            "@type": "openMessageContent",
            "chat_id": chat_id,
            "message_id": message_id,
        }));
    }

    // -- Settings --------------------------------------------------------
    //
    // Every getter reads back from TDLib rather than trusting a local copy:
    // these are account settings that another device can change at any time
    // (`design-lessons.md`, "read the flags, never assume them").

    pub async fn get_me(&self) -> TdResult<User> {
        let v = self.handle.send_raw(json!({"@type": "getMe"})).await?;
        Ok(User::parse(&v))
    }

    /// Bio and username live on `userFullInfo`/`usernames`, not on `user`.
    pub async fn get_my_profile(&self) -> TdResult<(User, String, String)> {
        let me = self.get_me().await?;
        let full = self
            .handle
            .send_raw(json!({"@type": "getUserFullInfo", "user_id": me.id}))
            .await?;
        let bio = full["bio"]["text"].as_str().unwrap_or("").to_owned();
        let raw_user = self
            .handle
            .send_raw(json!({"@type": "getUser", "user_id": me.id}))
            .await?;
        let username = raw_user["usernames"]["editable_username"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        Ok((me, bio, username))
    }

    pub async fn set_name(&self, first_name: &str, last_name: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setName",
                "first_name": first_name,
                "last_name": last_name,
            }))
            .await
            .map(drop)
    }

    pub async fn set_bio(&self, bio: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "setBio", "bio": bio}))
            .await
            .map(drop)
    }

    pub async fn set_username(&self, username: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "setUsername", "username": username}))
            .await
            .map(drop)
    }

    pub async fn scope_notification_settings(
        &self,
        scope: NotificationScope,
    ) -> TdResult<ScopeSettings> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getScopeNotificationSettings",
                "scope": scope.to_json(),
            }))
            .await?;
        Ok(ScopeSettings::parse(&v))
    }

    pub async fn set_scope_notification_settings(
        &self,
        scope: NotificationScope,
        settings: &ScopeSettings,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setScopeNotificationSettings",
                "scope": scope.to_json(),
                "notification_settings": settings.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn privacy_rules(&self, setting: PrivacySetting) -> TdResult<PrivacyRules> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getUserPrivacySettingRules",
                "setting": setting.to_json(),
            }))
            .await?;
        Ok(PrivacyRules::parse(&v))
    }

    pub async fn set_privacy_rules(
        &self,
        setting: PrivacySetting,
        rules: &PrivacyRules,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setUserPrivacySettingRules",
                "setting": setting.to_json(),
                "rules": rules.to_json(),
            }))
            .await
            .map(drop)
    }

    /// Contacts, for building privacy exception lists.
    pub async fn contacts(&self) -> TdResult<Vec<User>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getContacts"}))
            .await?;
        let ids: Vec<UserId> = v["user_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let mut users = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(user) = self.store.user(id) {
                users.push(user);
            } else if let Ok(v) = self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": id}))
                .await
            {
                users.push(User::parse(&v));
            }
        }
        Ok(users)
    }

    // -- Two-step verification -------------------------------------------

    pub async fn password_state(&self) -> TdResult<PasswordState> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getPasswordState"}))
            .await?;
        Ok(PasswordState::parse(&v))
    }

    /// Sets, changes or removes the two-step verification password. An empty
    /// `new_password` removes it. Passwords are `Zeroizing` all the way to
    /// the request and never appear in a log line.
    pub async fn set_password(
        &self,
        old_password: Zeroizing<String>,
        new_password: Zeroizing<String>,
        hint: &str,
        recovery_email: Option<&str>,
    ) -> TdResult<PasswordState> {
        let mut request = json!({
            "@type": "setPassword",
            "old_password": &*old_password,
            "new_password": &*new_password,
            "new_hint": hint,
            "set_recovery_email_address": recovery_email.is_some(),
            "new_recovery_email_address": recovery_email.unwrap_or(""),
        });
        let v = self.handle.send_raw(request.take()).await?;
        Ok(PasswordState::parse(&v))
    }

    // -- Proxies ---------------------------------------------------------

    pub async fn proxies(&self) -> TdResult<Vec<ProxyEntry>> {
        let v = self.handle.send_raw(json!({"@type": "getProxies"})).await?;
        Ok(v["proxies"]
            .as_array()
            .map(|list| list.iter().map(ProxyEntry::parse).collect())
            .unwrap_or_default())
    }

    pub async fn add_proxy(
        &self,
        server: &str,
        port: i64,
        kind: &ProxyKind,
        enable: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "addProxy",
                "server": server,
                "port": port,
                "type": kind.to_json(),
                "enable": enable,
            }))
            .await
            .map(drop)
    }

    pub async fn enable_proxy(&self, proxy_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "enableProxy", "proxy_id": proxy_id}))
            .await
            .map(drop)
    }

    pub async fn disable_proxy(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disableProxy"}))
            .await
            .map(drop)
    }

    pub async fn remove_proxy(&self, proxy_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "removeProxy", "proxy_id": proxy_id}))
            .await
            .map(drop)
    }

    // -- Chat folders ----------------------------------------------------

    pub async fn chat_folders(&self) -> TdResult<Vec<ChatFolder>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getChatFolders"}))
            .await?;
        // TDLib answers with the folder list on `chat_folders`; older builds
        // put it straight in the array.
        let list = if v["chat_folders"].is_array() {
            &v["chat_folders"]
        } else {
            &v
        };
        Ok(list
            .as_array()
            .map(|items| items.iter().map(ChatFolder::parse).collect())
            .unwrap_or_default())
    }

    pub async fn create_chat_folder(&self, title: &str, chat_ids: Vec<ChatId>) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "createChatFolder",
                "folder": {
                    "@type": "chatFolder",
                    "name": {
                        "@type": "chatFolderName",
                        "text": {"@type": "formattedText", "text": title, "entities": []},
                        "animate_custom_emoji": false,
                    },
                    "icon": null,
                    "color_id": -1,
                    "is_shareable": false,
                    "pinned_chat_ids": [],
                    "included_chat_ids": chat_ids,
                    "excluded_chat_ids": [],
                    "exclude_muted": false,
                    "exclude_read": false,
                    "exclude_archived": false,
                    "include_contacts": false,
                    "include_non_contacts": false,
                    "include_bots": false,
                    "include_groups": false,
                    "include_channels": false,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn delete_chat_folder(&self, folder_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteChatFolder",
                "chat_folder_id": folder_id,
                "leave_chat_ids": [],
            }))
            .await
            .map(drop)
    }

    // -- Auto-download ---------------------------------------------------

    /// TDLib exposes presets rather than the current per-network settings, so
    /// the "medium" preset is the honest starting point for the rows.
    pub async fn auto_download_preset(&self) -> TdResult<AutoDownload> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getAutoDownloadSettingsPresets"}))
            .await?;
        Ok(AutoDownload::parse(&v["medium"]))
    }

    pub async fn set_auto_download(
        &self,
        network: NetworkKind,
        settings: &AutoDownload,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAutoDownloadSettings",
                "settings": settings.to_json(),
                "type": network.to_json(),
            }))
            .await
            .map(drop)
    }

    // -- Stickers, languages, auto-delete, web sessions -------------------

    pub async fn installed_sticker_sets(&self) -> TdResult<Vec<StickerSet>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getInstalledStickerSets",
                "sticker_type": {"@type": "stickerTypeRegular"},
            }))
            .await?;
        Ok(v["sets"]
            .as_array()
            .map(|list| list.iter().map(StickerSet::parse).collect())
            .unwrap_or_default())
    }

    pub async fn remove_sticker_set(&self, set_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "changeStickerSet",
                "set_id": set_id.to_string(),
                "is_installed": false,
                "is_archived": false,
            }))
            .await
            .map(drop)
    }

    pub async fn languages(&self) -> TdResult<Vec<Language>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getLocalizationTargetInfo", "only_local": false}))
            .await?;
        Ok(v["language_packs"]
            .as_array()
            .map(|list| list.iter().map(Language::parse).collect())
            .unwrap_or_default())
    }

    /// Language affects the strings TDLib itself produces and what the server
    /// sends; this client's own wording is English either way.
    pub async fn set_language(&self, language_id: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setOption",
                "name": "language_pack_id",
                "value": {"@type": "optionValueString", "value": language_id},
            }))
            .await
            .map(drop)
    }

    pub async fn default_auto_delete_time(&self) -> TdResult<i64> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getOption", "name": "message_auto_delete_time"}))
            .await?;
        Ok(v["value"].as_i64().unwrap_or(0))
    }

    pub async fn set_default_auto_delete_time(&self, seconds: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setDefaultMessageAutoDeleteTime",
                "message_auto_delete_time": {
                    "@type": "messageAutoDeleteTime",
                    "time": seconds,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn set_inactive_session_ttl(&self, days: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setInactiveSessionTtl",
                "inactive_session_ttl_days": days,
            }))
            .await
            .map(drop)
    }

    pub async fn web_sessions(&self) -> TdResult<Vec<WebSession>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getConnectedWebsites"}))
            .await?;
        Ok(v["websites"]
            .as_array()
            .map(|list| list.iter().map(WebSession::parse).collect())
            .unwrap_or_default())
    }

    pub async fn disconnect_website(&self, website_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disconnectWebsite", "website_id": website_id}))
            .await
            .map(drop)
    }

    pub async fn disconnect_all_websites(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disconnectAllWebsites"}))
            .await
            .map(drop)
    }

    pub async fn active_sessions(&self) -> TdResult<Vec<ActiveSession>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getActiveSessions"}))
            .await?;
        Ok(v["sessions"]
            .as_array()
            .map(|list| list.iter().map(ActiveSession::parse).collect())
            .unwrap_or_default())
    }

    pub async fn terminate_session(&self, session_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "terminateSession", "session_id": session_id}))
            .await
            .map(drop)
    }

    pub async fn terminate_other_sessions(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "terminateAllOtherSessions"}))
            .await
            .map(drop)
    }

    pub async fn blocked_senders(&self) -> TdResult<Vec<BlockedSender>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getBlockedMessageSenders",
                "block_list": {"@type": "blockListMain"},
                "offset": 0,
                "limit": 100,
            }))
            .await?;
        Ok(v["senders"]
            .as_array()
            .map(|list| list.iter().filter_map(BlockedSender::parse).collect())
            .unwrap_or_default())
    }

    /// `block_list: null` unblocks (TDLib's own convention).
    pub async fn unblock_sender(&self, sender: &BlockedSender) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setMessageSenderBlockList",
                "sender_id": sender.to_json(),
                "block_list": Value::Null,
            }))
            .await
            .map(drop)
    }

    pub async fn storage_statistics(&self) -> TdResult<StorageStats> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getStorageStatisticsFast"}))
            .await?;
        Ok(StorageStats::parse(&v))
    }

    /// Clears the media cache. Negative values mean "TDLib's default", which
    /// is what every Telegram client's "Clear cache" button does.
    pub async fn clear_cache(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "optimizeStorage",
                "size": -1,
                "ttl": -1,
                "count": -1,
                "immunity_delay": -1,
                "file_types": [],
                "chat_ids": [],
                "exclude_chat_ids": [],
                "return_deleted_file_statistics": false,
                "chat_limit": 0,
            }))
            .await
            .map(drop)
    }

    pub async fn network_statistics(&self) -> TdResult<NetworkStats> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getNetworkStatistics", "only_current": false}))
            .await?;
        Ok(NetworkStats::parse(&v))
    }

    pub async fn reset_network_statistics(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "resetNetworkStatistics"}))
            .await
            .map(drop)
    }

    // -- Drafts ----------------------------------------------------------

    /// Drafts are entirely TDLib/server state (`subsystem-drafts.md`).
    pub fn set_draft(&self, chat_id: ChatId, topic: Option<MessageTopic>, draft: Option<Draft>) {
        let draft_json = match draft {
            Some(d) => d.to_json(),
            None => Value::Null,
        };
        self.spawn_send(json!({
            "@type": "setChatDraftMessage",
            "chat_id": chat_id,
            "topic_id": topic.map(MessageTopic::to_json),
            "draft_message": draft_json,
        }));
    }
}

fn parse_messages(response: &Value) -> Vec<Message> {
    response["messages"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|m| m.is_object())
                .map(Message::parse)
                .collect()
        })
        .unwrap_or_default()
}

fn history_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    request: &HistoryRequest,
) -> Value {
    match topic {
        Some(MessageTopic::Thread(message_thread_id)) => json!({
            "@type": "getMessageThreadHistory",
            "chat_id": chat_id,
            "message_id": message_thread_id,
            "from_message_id": request.from_message_id,
            "offset": request.offset,
            "limit": request.limit,
        }),
        None => json!({
            "@type": "getChatHistory",
            "chat_id": chat_id,
            "from_message_id": request.from_message_id,
            "offset": request.offset,
            "limit": request.limit,
            "only_local": false,
        }),
    }
}

fn primary_username(v: &Value) -> String {
    v["usernames"]["active_usernames"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(Value::as_str)
        .or_else(|| v["usernames"]["editable_username"].as_str())
        .unwrap_or("")
        .to_owned()
}

fn invite_link(v: &Value) -> String {
    v["invite_link"]["invite_link"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn chat_message_search_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    query: &str,
    secret: bool,
    next: Option<&ChatMessageSearchOffset>,
    limit: i64,
) -> Value {
    let limit = limit.clamp(1, 100);
    if secret {
        let offset = match next {
            Some(ChatMessageSearchOffset::Secret(offset)) => offset.as_str(),
            _ => "",
        };
        json!({
            "@type": "searchSecretMessages",
            "chat_id": chat_id,
            "query": query,
            "offset": offset,
            "limit": limit,
            "filter": null,
        })
    } else {
        let from_message_id = match next {
            Some(ChatMessageSearchOffset::MessageId(id)) => *id,
            _ => 0,
        };
        json!({
            "@type": "searchChatMessages",
            "chat_id": chat_id,
            "topic_id": topic.map(MessageTopic::to_json),
            "query": query,
            "sender_id": null,
            "from_message_id": from_message_id,
            "offset": 0,
            "limit": limit,
            "filter": null,
        })
    }
}

fn parse_chat_message_search_page(response: &Value, secret: bool) -> ChatMessageSearchPage {
    let next = if secret {
        response["next_offset"]
            .as_str()
            .filter(|offset| !offset.is_empty())
            .map(|offset| ChatMessageSearchOffset::Secret(offset.to_owned()))
    } else {
        let id = response["next_from_message_id"].as_i64().unwrap_or(0);
        (id != 0).then_some(ChatMessageSearchOffset::MessageId(id))
    };
    ChatMessageSearchPage {
        total_count: response["total_count"].as_i64().unwrap_or(-1),
        messages: parse_messages(response),
        next,
    }
}

/// Wraps one `input_message_content` in a `sendMessage`, carrying the reply
/// header when there is one. Shared by every attachment so they cannot drift
/// apart in how a reply is attached.
fn attachment_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    content: Value,
) -> Value {
    let mut request = json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": topic.map(MessageTopic::to_json),
        "input_message_content": content,
    });
    if let Some(id) = reply_to {
        request["reply_to"] = json!({
            "@type": "inputMessageReplyToMessage",
            "message_id": id,
        });
    }
    request
}

fn voice_note_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    path: &str,
    duration: i64,
    waveform: &[u8],
) -> Value {
    let mut request = json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": topic.map(MessageTopic::to_json),
        "input_message_content": {
            "@type": "inputMessageVoiceNote",
            "voice_note": {
                "@type": "inputVoiceNote",
                "voice_note": {"@type": "inputFileLocal", "path": path},
                "duration": duration,
                "waveform": crate::waveform::base64(waveform),
            },
            "caption": {"@type": "formattedText", "text": "", "entities": []},
        },
    });
    if let Some(id) = reply_to {
        request["reply_to"] = json!({
            "@type": "inputMessageReplyToMessage",
            "message_id": id,
        });
    }
    request
}

fn parse_bot_commands(commands: &Value, bot_username: &str) -> Vec<BotCommand> {
    commands
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let command = item["command"].as_str().unwrap_or("").trim().to_owned();
                    // A nameless command cannot be completed or announced.
                    (!command.is_empty()).then(|| BotCommand {
                        command,
                        description: item["description"].as_str().unwrap_or("").to_owned(),
                        bot_username: bot_username.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn create_private_chat_request(user_id: UserId) -> Value {
    json!({
        "@type": "createPrivateChat",
        "user_id": user_id,
        "force": false,
    })
}

fn telegram_link_request(link: &str) -> Value {
    json!({
        "@type": "getInternalLinkType",
        "link": link,
    })
}

fn check_chat_invite_request(invite_link: &str) -> Value {
    json!({
        "@type": "checkChatInviteLink",
        "invite_link": invite_link,
    })
}

fn message_link_info_request(url: &str) -> Value {
    json!({
        "@type": "getMessageLinkInfo",
        "url": url,
    })
}

fn join_chat_request(chat_id: ChatId) -> Value {
    json!({
        "@type": "joinChat",
        "chat_id": chat_id,
    })
}

fn join_chat_by_invite_request(invite_link: &str) -> Value {
    json!({
        "@type": "joinChatByInviteLink",
        "invite_link": invite_link,
    })
}

fn invoice_message(chat_id: ChatId, message_id: MessageId) -> Value {
    json!({
        "@type": "inputInvoiceMessage",
        "chat_id": chat_id,
        "message_id": message_id,
    })
}

fn payment_form_request(chat_id: ChatId, message_id: MessageId) -> Value {
    json!({
        "@type": "getPaymentForm",
        "input_invoice": invoice_message(chat_id, message_id),
        "theme": null,
    })
}

fn validate_order_info_request(
    chat_id: ChatId,
    message_id: MessageId,
    order_info: &payment::OrderInfo,
    allow_save: bool,
) -> Value {
    json!({
        "@type": "validateOrderInfo",
        "input_invoice": invoice_message(chat_id, message_id),
        "order_info": order_info.to_json(),
        "allow_save": allow_save,
    })
}

#[allow(clippy::too_many_arguments)]
fn send_payment_form_request(
    chat_id: ChatId,
    message_id: MessageId,
    payment_form_id: i64,
    order_info_id: &str,
    shipping_option_id: &str,
    credentials: Option<&payment::PaymentCredentials>,
    tip_amount: i64,
) -> Value {
    json!({
        "@type": "sendPaymentForm",
        "input_invoice": invoice_message(chat_id, message_id),
        "payment_form_id": payment_form_id,
        "order_info_id": order_info_id,
        "shipping_option_id": shipping_option_id,
        "credentials": credentials.map(payment::PaymentCredentials::to_json),
        "tip_amount": tip_amount,
    })
}

fn message_reaction_request(
    chat_id: ChatId,
    message_id: MessageId,
    reaction_type: &ReactionType,
    remove: bool,
) -> Value {
    if remove {
        json!({
            "@type": "removeMessageReaction",
            "chat_id": chat_id,
            "message_id": message_id,
            "reaction_type": reaction_type.to_json(),
        })
    } else {
        json!({
            "@type": "addMessageReaction",
            "chat_id": chat_id,
            "message_id": message_id,
            "reaction_type": reaction_type.to_json(),
            "is_big": false,
            "update_recent_reactions": true,
        })
    }
}

fn download_file_request(file_id: FileId, priority: i64, synchronous: bool) -> Value {
    json!({
        "@type": "downloadFile",
        "file_id": file_id,
        "priority": priority.clamp(1, 32),
        "offset": 0,
        "limit": 0,
        "synchronous": synchronous,
    })
}

fn cancel_file_download_request(file_id: FileId) -> Value {
    json!({
        "@type": "cancelDownloadFile",
        "file_id": file_id,
        "only_if_pending": false,
    })
}

/// Lenient markdown parse through TDLib; plain text on failure.
fn parse_markdown(text: &FormattedText) -> FormattedText {
    let request = json!({
        "@type": "parseMarkdown",
        "text": text.to_json(),
    });
    match td_client::execute(&request) {
        Ok(v) => FormattedText::parse(&v),
        Err(_) => text.clone(),
    }
}

impl Store {
    /// The one read-side flag write outside the reducer: `have_full` is
    /// monotonic metadata set from the `loadChats` 404 response, which only
    /// the requester observes (documented ADR-3 exception).
    pub(crate) fn mark_list_full_readside(&self, list: ChatListKey) {
        self.chat_lists
            .write()
            .expect("chat_lists lock")
            .entry(list)
            .or_default()
            .have_full = true;
    }
}

/// Errors surfaced to auth screens, mapped per
/// `subsystem-error-handling-concurrency.md`.
pub fn describe_auth_error(error: &TdError) -> String {
    let TdError::Api { message, .. } = error else {
        return "Connection problem, please try again".to_owned();
    };
    if let Some(secs) = error.flood_wait_secs() {
        return format!("Too many attempts, please wait {secs} seconds");
    }
    match message.as_str() {
        "PHONE_NUMBER_INVALID" => "Invalid phone number".to_owned(),
        "PHONE_CODE_INVALID" => "Incorrect code".to_owned(),
        "PHONE_CODE_EXPIRED" => "Code expired, request a new one".to_owned(),
        "PASSWORD_HASH_INVALID" => "Incorrect password".to_owned(),
        "PHONE_NUMBER_BANNED" => "This phone number is banned".to_owned(),
        other => other.replace('_', " ").to_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_note_request_nests_the_local_file_inside_input_voice_note() {
        assert_eq!(
            voice_note_request(42, None, Some(7), "/tmp/voice.ogg", 3, b"foo"),
            json!({
                "@type": "sendMessage",
                "chat_id": 42,
                "topic_id": null,
                "reply_to": {
                    "@type": "inputMessageReplyToMessage",
                    "message_id": 7,
                },
                "input_message_content": {
                    "@type": "inputMessageVoiceNote",
                    "voice_note": {
                        "@type": "inputVoiceNote",
                        "voice_note": {
                            "@type": "inputFileLocal",
                            "path": "/tmp/voice.ogg",
                        },
                        "duration": 3,
                        "waveform": "Zm9v",
                    },
                    "caption": {
                        "@type": "formattedText",
                        "text": "",
                        "entities": [],
                    },
                },
            })
        );
    }

    #[test]
    fn saved_messages_uses_the_accurate_private_chat_request() {
        assert_eq!(
            create_private_chat_request(42),
            json!({
                "@type": "createPrivateChat",
                "user_id": 42,
                "force": false,
            })
        );
    }

    #[test]
    fn telegram_link_and_join_requests_match_tdlib() {
        assert_eq!(
            telegram_link_request("https://t.me/example"),
            json!({
                "@type": "getInternalLinkType",
                "link": "https://t.me/example",
            })
        );
        assert_eq!(
            check_chat_invite_request("https://t.me/+hash"),
            json!({
                "@type": "checkChatInviteLink",
                "invite_link": "https://t.me/+hash",
            })
        );
        assert_eq!(
            message_link_info_request("https://t.me/example/42"),
            json!({
                "@type": "getMessageLinkInfo",
                "url": "https://t.me/example/42",
            })
        );
        assert_eq!(
            join_chat_request(42),
            json!({"@type": "joinChat", "chat_id": 42})
        );
        assert_eq!(
            join_chat_by_invite_request("https://t.me/+hash"),
            json!({
                "@type": "joinChatByInviteLink",
                "invite_link": "https://t.me/+hash",
            })
        );
    }

    #[test]
    fn invoice_requests_match_tdlib_and_submit_only_provider_credentials() {
        assert_eq!(
            payment_form_request(12, 34),
            json!({
                "@type": "getPaymentForm",
                "input_invoice": {
                    "@type": "inputInvoiceMessage",
                    "chat_id": 12,
                    "message_id": 34,
                },
                "theme": null,
            })
        );
        let credentials = payment::PaymentCredentials::New {
            data: r#"{"type":"card","token":"provider-token"}"#.into(),
            allow_save: false,
        };
        let request =
            send_payment_form_request(12, 34, 56, "order", "shipping", Some(&credentials), 0);
        assert_eq!(request["@type"], "sendPaymentForm");
        assert_eq!(request["payment_form_id"], 56);
        assert_eq!(request["credentials"]["@type"], "inputCredentialsNew");
        assert_eq!(
            request["credentials"]["data"],
            credentials.to_json()["data"]
        );
        assert!(request.to_string().find("card[number]").is_none());

        let order = payment::OrderInfo {
            name: "Ada".into(),
            email_address: "ada@example.com".into(),
            ..payment::OrderInfo::default()
        };
        let request = validate_order_info_request(12, 34, &order, true);
        assert_eq!(request["@type"], "validateOrderInfo");
        assert_eq!(request["order_info"]["@type"], "orderInfo");
        assert_eq!(request["order_info"]["name"], "Ada");
        assert_eq!(request["allow_save"], true);
    }

    #[test]
    fn markdown_parsing_preserves_named_mentions() {
        let formatted = FormattedText {
            text: "Alice says **hello**".into(),
            entities: json!([{
                "@type": "textEntity",
                "offset": 0,
                "length": 5,
                "type": {"@type": "textEntityTypeMentionName", "user_id": 42},
            }]),
        };
        let parsed = parse_markdown(&formatted);
        assert_eq!(parsed.text, "Alice says hello");
        assert!(parsed.entities.as_array().is_some_and(|entities| {
            entities.iter().any(|entity| {
                entity["type"]["@type"] == "textEntityTypeMentionName"
                    && entity["type"]["user_id"] == 42
            })
        }));
    }

    #[test]
    fn reaction_requests_use_tdlib_reaction_type_objects() {
        let reaction = ReactionType::Emoji("👍".into());
        assert_eq!(
            message_reaction_request(4, 9, &reaction, false),
            json!({
                "@type": "addMessageReaction",
                "chat_id": 4,
                "message_id": 9,
                "reaction_type": {"@type": "reactionTypeEmoji", "emoji": "👍"},
                "is_big": false,
                "update_recent_reactions": true,
            })
        );
        assert_eq!(
            message_reaction_request(4, 9, &reaction, true)["@type"],
            "removeMessageReaction"
        );
    }

    #[test]
    fn profile_photo_download_requests_use_unigram_priorities() {
        assert_eq!(
            download_file_request(7, 1, false),
            json!({
                "@type": "downloadFile",
                "file_id": 7,
                "priority": 1,
                "offset": 0,
                "limit": 0,
                "synchronous": false,
            })
        );
        assert_eq!(download_file_request(7, 16, true)["priority"], 16);
        assert_eq!(download_file_request(7, 99, true)["priority"], 32);
        assert_eq!(
            cancel_file_download_request(7),
            json!({
                "@type": "cancelDownloadFile",
                "file_id": 7,
                "only_if_pending": false,
            })
        );
    }

    #[test]
    fn ordinary_chat_search_uses_tdlibs_message_id_cursor() {
        let next = ChatMessageSearchOffset::MessageId(900);
        assert_eq!(
            chat_message_search_request(42, None, "needle", false, Some(&next), 500),
            json!({
                "@type": "searchChatMessages",
                "chat_id": 42,
                "topic_id": null,
                "query": "needle",
                "sender_id": null,
                "from_message_id": 900,
                "offset": 0,
                "limit": 100,
                "filter": null,
            })
        );
    }

    #[test]
    fn discussion_requests_keep_the_thread_scope() {
        let topic = Some(MessageTopic::Thread(90));
        let history = history_request(
            70,
            topic,
            &HistoryRequest {
                from_message_id: 40,
                offset: -10,
                limit: 50,
            },
        );
        assert_eq!(history["@type"], "getMessageThreadHistory");
        assert_eq!(history["message_id"], 90);

        let search = chat_message_search_request(70, topic, "needle", false, None, 50);
        assert_eq!(search["topic_id"]["@type"], "messageTopicThread");
        assert_eq!(search["topic_id"]["message_thread_id"], 90);

        let send = attachment_request(
            70,
            topic,
            None,
            json!({"@type": "inputMessageText", "text": {}}),
        );
        assert_eq!(send["topic_id"]["message_thread_id"], 90);
    }

    #[test]
    fn secret_chat_search_preserves_the_opaque_cursor() {
        let next = ChatMessageSearchOffset::Secret("opaque-next".into());
        assert_eq!(
            chat_message_search_request(7, None, "needle", true, Some(&next), 50),
            json!({
                "@type": "searchSecretMessages",
                "chat_id": 7,
                "query": "needle",
                "offset": "opaque-next",
                "limit": 50,
                "filter": null,
            })
        );
    }

    #[test]
    fn parses_chat_search_count_messages_and_next_cursor() {
        let page = parse_chat_message_search_page(
            &json!({
                "total_count": 3,
                "next_from_message_id": 88,
                "messages": [{
                    "id": 99,
                    "chat_id": 42,
                    "date": 1,
                    "content": {"@type": "messageText", "text": {"text": "needle"}},
                }],
            }),
            false,
        );
        assert_eq!(page.total_count, 3);
        assert_eq!(page.messages[0].id, 99);
        assert_eq!(page.next, Some(ChatMessageSearchOffset::MessageId(88)));
    }

    #[test]
    fn primary_username_uses_the_first_active_name() {
        assert_eq!(
            primary_username(&json!({
                "usernames": {
                    "active_usernames": ["primary", "secondary"],
                    "editable_username": "editable",
                }
            })),
            "primary"
        );
    }
}
