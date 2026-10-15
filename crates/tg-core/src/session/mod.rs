//! Per-account session: TDLib client + store + reducer task + typed
//! operation API. The GTK layer talks only to this facade; it never sees raw
//! TDLib updates (ADR-2).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use td_client::{TdError, TdHandle, TdResult, TdRuntime};
use tg_i18n::t;
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::account::{
    ActiveSession, AutoDownload, BlockedSender, ChatFolder, NetworkKind, NetworkStats,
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

struct RuntimeOwner {
    handle: tokio::runtime::Handle,
    shutdown: Mutex<Option<std_mpsc::Sender<()>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static CORE_RUNTIME: OnceLock<RuntimeOwner> = OnceLock::new();

fn runtime_owner() -> &'static RuntimeOwner {
    CORE_RUNTIME.get_or_init(|| {
        let (handle_tx, handle_rx) = std_mpsc::sync_channel(1);
        let (shutdown_tx, shutdown_rx) = std_mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("tg-core-owner".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .thread_name("tg-core")
                    .build()
                    .expect("tokio runtime");
                handle_tx
                    .send(runtime.handle().clone())
                    .expect("runtime handle receiver");
                let _ = shutdown_rx.recv();
                // Runtime::drop cancels outstanding async work, drops it on
                // the workers, and joins every worker before this owner
                // thread returns.
                drop(runtime);
            })
            .expect("failed to spawn tg-core runtime owner");
        RuntimeOwner {
            handle: handle_rx.recv().expect("tg-core runtime failed to start"),
            shutdown: Mutex::new(Some(shutdown_tx)),
            thread: Mutex::new(Some(thread)),
        }
    })
}

/// Global Tokio handle backing all sessions. The GTK main loop awaits session
/// futures directly (they are runtime-agnostic); anything needing timers or
/// detached spawning runs here.
pub fn runtime() -> &'static tokio::runtime::Handle {
    &runtime_owner().handle
}

/// Stops and joins every tg-core worker. Call only after all sessions and the
/// process-global TDLib receive loop have been closed.
pub fn shutdown_runtime() {
    let Some(owner) = CORE_RUNTIME.get() else {
        return;
    };
    if let Some(shutdown) = owner
        .shutdown
        .lock()
        .expect("runtime shutdown lock poisoned")
        .take()
    {
        let _ = shutdown.send(());
    }
    if let Some(thread) = owner
        .thread
        .lock()
        .expect("runtime thread lock poisoned")
        .take()
    {
        if thread.join().is_err() {
            tracing::warn!("tg-core runtime owner panicked during shutdown");
        }
    }
}

/// Completes process-wide native and async teardown in dependency order.
/// Account sessions must be closed before this is called.
pub fn shutdown() {
    TdRuntime::shutdown_global();
    shutdown_runtime();
}

/// How long [`Session::close`] waits for `authorizationStateClosed` before
/// giving up on a tidy shutdown.
const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub struct Session {
    pub store: Arc<Store>,
    pub hub: EventHub,
    auth_rx: watch::Receiver<AuthState>,
    connection_rx: watch::Receiver<ConnectionState>,
    protection_rx: watch::Receiver<StorageProtection>,
    database_rx: watch::Receiver<DatabaseState>,
    database_retry: Arc<tokio::sync::Notify>,
    handle: TdHandle,
    messages: Arc<Mutex<MessageCache>>,
    /// Per-file gates keep simultaneous consumers from issuing the same
    /// synchronous `downloadFile` request more than once.
    download_locks: files::DownloadLocks,
    /// Sticky record of `authorizationStateLoggingOut` having been seen.
    ///
    /// It has to be sticky, and it has to be written by the reducer: the
    /// authorization state is published over a `watch` channel, which keeps
    /// only the latest value, so a consumer that is not scheduled between
    /// `LoggingOut` and `Closed` sees only `Closed` and cannot tell a sign-out
    /// from the client being shut down. The reducer sees every state, so it
    /// records the one fact that distinguishes them
    /// (`accounts::closed_is_sign_out`).
    logged_out: Arc<AtomicBool>,
}

// The operation API is one `impl Session`, split by subject so no single
// file has to be read to change one of them. Everything below is that
// same inherent impl; the shared helpers and imports live here.
mod account_settings;
mod auth;
mod bots;
mod calls;
mod chat_admin;
mod chats;
mod files;
mod history;
mod messaging;
mod moderation;
pub use moderation::{ChatAdministrator, OwnershipTransferReadiness};
pub use topics::ForumTopicOffset;
mod report;
mod secret_chats;
mod topics;

impl Session {
    /// Creates the TDLib client, spawns the reducer, and nudges TDLib so the
    /// authorization state machine starts (first request triggers
    /// `authorizationStateWaitTdlibParameters`).
    pub fn start(credentials: &ApiCredentials, session_dir: std::path::PathBuf) -> Arc<Session> {
        // Owner-only. TDLib creates its own files `0640` inside this, so the
        // directory mode is what actually keeps the binlog — which holds the
        // MTProto authorization key — away from other users of the machine.
        if let Err(e) = crate::private_files::create_dir_all(&session_dir) {
            tracing::warn!(error = %e, "could not create the session directory");
        }
        let (handle, updates) = TdRuntime::global().create_client();
        let store = Arc::new(Store::default());
        let hub = EventHub::default();
        let (auth_tx, auth_rx) = watch::channel(AuthState::WaitTdlibParameters);
        let (connection_tx, connection_rx) = watch::channel(ConnectionState::Connecting);
        let (protection_tx, protection_rx) = watch::channel(StorageProtection::Unknown);
        let (database_tx, database_rx) = watch::channel(DatabaseState::Opening);
        let database_retry = Arc::new(tokio::sync::Notify::new());
        let messages = Arc::new(Mutex::new(MessageCache::default()));
        let logged_out = Arc::new(AtomicBool::new(false));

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
                protection_tx,
                database_tx,
                retry: Arc::clone(&database_retry),
                auth_rx: auth_rx.clone(),
            },
            messages: Arc::clone(&messages),
            logged_out: Arc::clone(&logged_out),
        };
        runtime().spawn(reducer::run(reducer, updates));

        let session = Arc::new(Session {
            store,
            hub,
            auth_rx,
            connection_rx,
            protection_rx,
            database_rx,
            database_retry,
            handle,
            messages,
            download_locks: files::DownloadLocks::default(),
            logged_out,
        });
        session.spawn_send(json!({"@type": "getOption", "name": "version"}));
        session
    }

    /// Whether this client ever reported `authorizationStateLoggingOut` — the
    /// only positive evidence that the *user* ended this session, as opposed
    /// to the application closing the client. Feeds
    /// [`crate::accounts::ClientClosed::logged_out`].
    pub fn logged_out(&self) -> bool {
        self.logged_out.load(Ordering::SeqCst)
    }

    pub fn auth_state(&self) -> watch::Receiver<AuthState> {
        self.auth_rx.clone()
    }

    pub fn connection_state(&self) -> watch::Receiver<ConnectionState> {
        self.connection_rx.clone()
    }

    /// Whether this account's message database is encrypted at rest.
    ///
    /// A `watch`, not a one-off, because the answer is settled asynchronously
    /// during bootstrap: the key comes from the platform secret store, which
    /// may have to be unlocked first.
    pub fn storage_protection(&self) -> watch::Receiver<StorageProtection> {
        self.protection_rx.clone()
    }

    /// Whether this account's message database opened, and why not when it
    /// did not.
    pub fn database_state(&self) -> watch::Receiver<DatabaseState> {
        self.database_rx.clone()
    }

    /// Opens the database again after a refusal — once the password store
    /// has been unlocked, say. Does nothing unless the open was refused.
    pub fn retry_database_open(&self) {
        if matches!(*self.database_rx.borrow(), DatabaseState::Refused(_)) {
            self.database_retry.notify_one();
        }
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

    /// One user, from the store when it is there and from TDLib when it is
    /// not. The event log needs names for ids it has never seen: an
    /// administrator who acted and then left is in no chat this account
    /// holds.
    pub async fn fetch_user(&self, user_id: UserId) -> TdResult<User> {
        if let Some(user) = self.store.user(user_id) {
            return Ok(user);
        }
        let raw = self
            .handle
            .send_raw(json!({"@type": "getUser", "user_id": user_id}))
            .await?;
        Ok(User::parse(&raw))
    }

    /// One chat, from the store when it is there and from TDLib when it is
    /// not. A chat the user reached by id — a link, a notification, a
    /// mention — may be opened before any list holds it.
    pub async fn chat_or_fetch(&self, chat_id: ChatId) -> TdResult<Chat> {
        match self.store.chat(chat_id) {
            Some(chat) => Ok(chat),
            None => self.get_chat(chat_id).await,
        }
    }

    /// A basic group and its full info, fetched together. Both surfaces that
    /// read a group need the pair: the group carries the status and member
    /// count, the full info the description and invite link.
    async fn basic_group_with_full_info(&self, basic_group_id: i64) -> TdResult<(Value, Value)> {
        let (group, full) = tokio::join!(
            self.handle.send_raw(json!({
                "@type": "getBasicGroup",
                "basic_group_id": basic_group_id,
            })),
            self.handle.send_raw(json!({
                "@type": "getBasicGroupFullInfo",
                "basic_group_id": basic_group_id,
            })),
        );
        Ok((group?, full?))
    }

    /// A supergroup or channel and its full info, fetched together.
    async fn supergroup_with_full_info(&self, supergroup_id: i64) -> TdResult<(Value, Value)> {
        let (group, full) = tokio::join!(
            self.handle.send_raw(json!({
                "@type": "getSupergroup",
                "supergroup_id": supergroup_id,
            })),
            self.handle.send_raw(json!({
                "@type": "getSupergroupFullInfo",
                "supergroup_id": supergroup_id,
            })),
        );
        Ok((group?, full?))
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
        Some(MessageTopic::Forum(forum_topic_id)) => json!({
            "@type": "getForumTopicHistory",
            "chat_id": chat_id,
            "forum_topic_id": forum_topic_id,
            "from_message_id": request.from_message_id,
            "offset": request.offset,
            "limit": request.limit,
        }),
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

/// Whether the group or channel editor has anything at all to offer here.
///
/// This asks the editor's own question — does any *section* appear — rather
/// than the weaker "does this user hold some right". They are not the same:
/// an administrator of a public channel whose only right is `can_invite_users`
/// holds a right and would still be shown a page with nothing on it, because
/// a public chat has no invite-link row to offer.
fn offers_editing(kind: ChatKind, permissions: ChatPermissions, group: &Value) -> bool {
    crate::chat_admin::edit_sections_for(crate::chat_admin::SectionFacts {
        kind,
        // Unigram's `HasActiveUsername`, from the same field the editor reads.
        is_public: group["usernames"]["active_usernames"]
            .as_array()
            .is_some_and(|names| !names.is_empty()),
        has_linked_chat: group["has_linked_chat"].as_bool().unwrap_or(false),
        permissions,
        status: ChatMemberStatus::parse(&group["status"]),
    })
    .any()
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
    filter: Option<crate::profile::MediaFilter>,
) -> Value {
    let limit = limit.clamp(1, 100);
    let filter = match filter {
        Some(filter) => json!({"@type": filter.td_type()}),
        None => Value::Null,
    };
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
            "filter": filter,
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
            "filter": filter,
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

/// One `sendMessage` per `limit`-sized part of `formatted`, sent as it is —
/// whether markdown was parsed is the caller's decision, not this one's.
fn text_message_requests(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    formatted: &FormattedText,
    limit: usize,
) -> Vec<Value> {
    crate::composer::split_formatted_text(formatted, limit)
        .into_iter()
        .enumerate()
        .map(|(index, part)| {
            let first = index == 0;
            // Only the first part carries the reply header: the rest are
            // continuations of the same message, not replies of their own.
            attachment_request(
                chat_id,
                topic,
                reply_to.filter(|_| first),
                json!({
                    "@type": "inputMessageText",
                    "text": part.to_json(),
                    "clear_draft": first,
                }),
            )
        })
        .collect()
}

fn voice_note_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    path: &str,
    duration: i64,
    waveform: &[u8],
) -> Value {
    attachment_request(
        chat_id,
        topic,
        reply_to,
        json!({
            "@type": "inputMessageVoiceNote",
            "voice_note": {
                "@type": "inputVoiceNote",
                "voice_note": {"@type": "inputFileLocal", "path": path},
                "duration": duration,
                "waveform": crate::waveform::base64(waveform),
            },
            "caption": {"@type": "formattedText", "text": "", "entities": []},
        }),
    )
}

fn parse_bot_commands(commands: &Value, bot_username: &str) -> Vec<BotCommand> {
    commands
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    // Both are spoken as the completion moves, so both are
                    // cleaned of bidi, invisible and control characters.
                    let command =
                        crate::text::sanitize_spoken(item["command"].as_str().unwrap_or(""))
                            .trim()
                            .to_owned();
                    // A nameless command cannot be completed or announced.
                    (!command.is_empty()).then(|| BotCommand {
                        command,
                        description: crate::text::sanitize_spoken(
                            item["description"].as_str().unwrap_or(""),
                        ),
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
        return t!("core-auth-error-connection");
    };
    if let Some(secs) = error.flood_wait_secs() {
        return t!("core-auth-error-flood", seconds = secs);
    }
    match message.as_str() {
        "PHONE_NUMBER_INVALID" => t!("core-auth-error-phone-invalid"),
        "PHONE_CODE_INVALID" => t!("core-auth-error-code-invalid"),
        "PHONE_CODE_EXPIRED" => t!("core-auth-error-code-expired"),
        "PASSWORD_HASH_INVALID" => t!("core-auth-error-password-invalid"),
        "PHONE_NUMBER_BANNED" => t!("core-auth-error-phone-banned"),
        // TDLib's own error code, read as words: data, not wording.
        other => other.replace('_', " ").to_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_commands_are_cleaned_before_they_are_spoken() {
        let commands = parse_bot_commands(
            &json!([{"command": "st\u{202E}art", "description": "go\u{200B} \u{1B}now"}]),
            "bot",
        );
        assert_eq!(commands[0].command, "start");
        assert_eq!(commands[0].description, "go now");
    }

    #[test]
    fn a_bot_label_is_sent_verbatim_with_no_synthesized_entities() {
        let label = "[a](https://x)";
        let requests = text_message_requests(1, None, None, &FormattedText::plain(label), 4096);
        assert_eq!(requests.len(), 1);
        let text = &requests[0]["input_message_content"]["text"];
        assert_eq!(text["text"], label);
        assert_eq!(text["entities"], json!([]));
    }

    #[test]
    fn only_the_first_text_part_carries_the_reply_header() {
        let requests = text_message_requests(1, None, Some(9), &FormattedText::plain("abcdef"), 3);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["reply_to"]["message_id"], 9);
        assert!(requests[1].get("reply_to").is_none());
        assert_eq!(requests[1]["input_message_content"]["clear_draft"], false);
    }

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
            chat_message_search_request(42, None, "needle", false, Some(&next), 500, None),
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
    fn a_media_request_carries_the_filter_and_no_query() {
        // The profile's media list is `searchChatMessages` with a filter —
        // there is no dedicated TDLib request for shared media.
        let request = chat_message_search_request(
            42,
            None,
            "",
            false,
            None,
            50,
            Some(crate::profile::MediaFilter::Audio),
        );
        assert_eq!(request["@type"], "searchChatMessages");
        assert_eq!(request["query"], "");
        assert_eq!(request["filter"]["@type"], "searchMessagesFilterAudio");
    }

    #[test]
    fn a_secret_chat_media_request_keeps_its_own_offset_and_the_filter() {
        let next = ChatMessageSearchOffset::Secret("cursor".to_owned());
        let request = chat_message_search_request(
            7,
            None,
            "",
            true,
            Some(&next),
            50,
            Some(crate::profile::MediaFilter::PhotoAndVideo),
        );
        assert_eq!(request["@type"], "searchSecretMessages");
        assert_eq!(request["offset"], "cursor");
        assert_eq!(
            request["filter"]["@type"],
            "searchMessagesFilterPhotoAndVideo"
        );
    }

    #[test]
    fn shared_media_never_uses_the_secret_search_request() {
        // TDLib splits these two on the *query*, not on the chat:
        // `searchSecretMessages` says "If empty, searchChatMessages must be
        // used instead", and `searchChatMessages` refuses a secret chat only
        // "with a non-empty query". Shared media is always an empty query,
        // so `Session::chat_media` passes `secret = false` for every chat and
        // this is the shape it must produce.
        let request = chat_message_search_request(
            -777,
            None,
            "",
            false,
            None,
            50,
            Some(crate::profile::MediaFilter::Video),
        );
        assert_eq!(request["@type"], "searchChatMessages");
        assert_eq!(request["query"], "");
        assert_eq!(request["filter"]["@type"], "searchMessagesFilterVideo");
    }

    #[test]
    fn an_unfiltered_search_still_sends_a_null_filter() {
        let request = chat_message_search_request(42, None, "needle", false, None, 50, None);
        assert!(request["filter"].is_null());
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

        let search = chat_message_search_request(70, topic, "needle", false, None, 50, None);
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
            chat_message_search_request(7, None, "needle", true, Some(&next), 50, None),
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

    #[test]
    fn sign_in_errors_are_said_in_the_readers_language() {
        let flood = TdError::Api {
            code: 429,
            message: "FLOOD_WAIT_30".to_owned(),
        };
        let wrong = TdError::Api {
            code: 400,
            message: "PHONE_CODE_INVALID".to_owned(),
        };
        assert_eq!(
            describe_auth_error(&flood),
            "Too many attempts, please wait 30 seconds"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                describe_auth_error(&flood),
                "Çok fazla deneme yapıldı, lütfen 30 saniye bekleyin"
            );
            assert_eq!(describe_auth_error(&wrong), "Kod yanlış");
        });
    }
}
