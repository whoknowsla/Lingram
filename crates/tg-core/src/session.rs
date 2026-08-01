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
use crate::config::ApiCredentials;
use crate::events::{EventFilter, EventHub, SemanticEvent};
use crate::loader::HistoryRequest;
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

    pub async fn submit_password(&self, password: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "checkAuthenticationPassword",
                "password": &*password,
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
            }))
            .await
            .map(drop)
    }

    pub fn logout(&self) {
        self.spawn_send(json!({"@type": "logOut"}));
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
        let v = self
            .handle
            .send_raw(json!({"@type": "searchPublicChat", "username": username}))
            .await?;
        Ok(Chat::parse(&v))
    }

    // -- History ---------------------------------------------------------

    /// Executes one `HistoryRequest` from the loader. Returns messages in
    /// TDLib order (newest first).
    pub async fn fetch_history(
        &self,
        chat_id: ChatId,
        request: &HistoryRequest,
    ) -> TdResult<Vec<Message>> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getChatHistory",
                "chat_id": chat_id,
                "from_message_id": request.from_message_id,
                "offset": request.offset,
                "limit": request.limit,
                "only_local": false,
            }))
            .await?;
        Ok(parse_messages(&response))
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
        Ok(Message::parse(&v))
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

    /// TDLib decides read state; the client only reports visibility
    /// (`interaction-invariants.md §2`).
    pub fn view_messages(&self, chat_id: ChatId, message_ids: Vec<MessageId>) {
        if message_ids.is_empty() {
            return;
        }
        self.spawn_send(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            "source": {"@type": "messageSourceChatHistory"},
            "force_read": false,
        }));
    }

    pub fn open_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "openChat", "chat_id": chat_id}));
    }

    pub fn close_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "closeChat", "chat_id": chat_id}));
    }

    // -- Messaging -------------------------------------------------------

    /// Parses markdown via TDLib `execute` (local, synchronous — the Unigram
    /// pattern), splits at `message_text_length_max`, and sends one
    /// `sendMessage` per part; the first part carries the reply header. No
    /// optimistic UI: TDLib emits the pending message via `updateNewMessage`.
    pub async fn send_text(
        &self,
        chat_id: ChatId,
        reply_to: Option<MessageId>,
        text: &str,
    ) -> TdResult<()> {
        let formatted = parse_markdown(text);
        let limit = self.store.message_text_length_max();
        let parts = crate::composer::split_formatted_text(&formatted, limit);
        let mut first = true;
        for part in parts {
            let mut request = json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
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

    pub async fn edit_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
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
            .send_raw(json!({
                "@type": "downloadFile",
                "file_id": file_id,
                "priority": 32,
                "offset": 0,
                "limit": 0,
                "synchronous": true,
            }))
            .await?;
        Ok(FileRef::parse(&v))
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
    pub fn set_draft(&self, chat_id: ChatId, draft: Option<Draft>) {
        let draft_json = match draft {
            Some(d) => d.to_json(),
            None => Value::Null,
        };
        self.spawn_send(json!({
            "@type": "setChatDraftMessage",
            "chat_id": chat_id,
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

/// Lenient markdown parse through TDLib; plain text on failure.
fn parse_markdown(text: &str) -> FormattedText {
    let request = json!({
        "@type": "parseMarkdown",
        "text": {"@type": "formattedText", "text": text, "entities": []},
    });
    match td_client::execute(&request) {
        Ok(v) => FormattedText::parse(&v),
        Err(_) => FormattedText::plain(text),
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
