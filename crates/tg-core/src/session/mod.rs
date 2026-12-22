//! Per-account session: TDLib client + store + reducer task + typed
//! operation API. The GTK layer talks only to this facade; it never sees raw
//! TDLib updates (ADR-2).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex, OnceLock};
use std::task::{Context, Poll};

use serde_json::{json, Value};
use td_client::{TdError, TdHandle, TdResult, TdRuntime};
use tg_i18n::t;
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::account::{
    ActiveSessions, AutoDownload, BlockedSender, ChatFolder, NetworkKind, NetworkStats,
    NotificationScope, PasswordState, PrivacyRules, PrivacySetting, ProxyEntry, ProxyKind,
    ScopeSettings, StickerSet, StorageStats, WebSession,
};
use crate::commands::BotCommand;
use crate::composer::EditText;
use crate::config::ApiCredentials;
use crate::events::{EventFilter, EventHub};
use crate::links::{ChatInvite, ChatJoin, MessageLinkTarget, TelegramLink};
use crate::loader::{HistoryLoader, HistoryRequest};
use crate::mentions::MentionCandidate;
use crate::payment;
use crate::reducer::{self, BootstrapConfig, MessageCache, Reducer};
use crate::store::{RecoverMutex, RecoverRwLock, Store, StoreWriter};
use crate::types::*;

struct RuntimeOwner {
    handle: tokio::runtime::Handle,
    shutdown: Mutex<Option<std_mpsc::Sender<()>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static CORE_RUNTIME: OnceLock<RuntimeOwner> = OnceLock::new();

/// Set once [`shutdown_runtime`] has stopped the runtime. The `OnceLock`
/// still hands out the old handle after that, and anything spawned on it is
/// dropped without running — so a late caller is at least named in the log
/// instead of losing its request without a trace.
static RUNTIME_STOPPED: AtomicBool = AtomicBool::new(false);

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
    if RUNTIME_STOPPED.load(Ordering::Acquire) {
        tracing::warn!("the tg-core runtime was used after shutdown; that work will not run");
    }
    &runtime_owner().handle
}

/// Stops and joins every tg-core worker. Call only after all sessions and the
/// process-global TDLib receive loop have been closed.
///
/// Irreversible, whether or not anything had used the runtime yet. One that
/// was never started is started here only to be stopped at once: returning
/// early instead left the next [`runtime`] call to start a live runtime that
/// nobody would ever stop or join.
pub fn shutdown_runtime() {
    RUNTIME_STOPPED.store(true, Ordering::Release);
    let owner = runtime_owner();
    // Each taken before it is acted on, so neither lock is held across the
    // blocking join. Both guard an `Option` that is only ever taken, so a
    // poisoned lock still holds a sound value.
    let shutdown = owner.shutdown.lock_unpoisoned().take();
    if let Some(shutdown) = shutdown {
        let _ = shutdown.send(());
    }
    let thread = owner.thread.lock_unpoisoned().take();
    if let Some(thread) = thread {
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
mod contacts;
pub use contacts::{ContactDetails, ImportOutcome};
mod files;
mod history;
mod messaging;
mod moderation;
pub use messaging::SendFailure;
pub use moderation::{ChatAdministrator, OwnershipTransferReadiness};
pub use topics::ForumTopicOffset;
mod report;
mod secret_chats;
pub use secret_chats::SecretChatFailure;
mod topics;
mod web;
pub use web::{FoundWebApp, PhoneShare, WebAppPage};

impl Session {
    /// Creates the TDLib client, spawns the reducer, and nudges TDLib so the
    /// authorization state machine starts (first request triggers
    /// `authorizationStateWaitTdlibParameters`).
    ///
    /// The session directory is made owner-only by the bootstrap, before
    /// TDLib is given it (`reducer::bootstrap_client`), and a directory that
    /// cannot be made so refuses to open rather than being handed over.
    pub fn start(credentials: &ApiCredentials, session_dir: std::path::PathBuf) -> Arc<Session> {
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
        let reducer = runtime().spawn(reducer::run(reducer, updates));
        // The reducer is the only thing that moves this account's state
        // forward. If it dies, its watch senders go with it — the shell's
        // watchers see the channels close — but nothing would ever say why.
        // A return is `reducer::run`'s to explain, which it does when the
        // updates stop before the client closed; a cancellation is the
        // runtime itself stopping, at quit.
        runtime().spawn(async move {
            if let Err(error) = reducer.await {
                if error.is_panic() {
                    tracing::error!(%error, "the update reducer stopped; this account receives no more updates");
                }
            }
        });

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

    /// A session whose every request is refused at once, as by a client
    /// that has closed: for tests of what each operation reports when
    /// TDLib cannot be reached. No reducer runs; the store stays empty.
    #[cfg(test)]
    pub(crate) fn refusing() -> Session {
        Session::over(TdHandle::refusing(), Arc::new(Store::default()))
    }

    /// A session over a test's own handle and store, with no reducer.
    #[cfg(test)]
    pub(crate) fn over(handle: TdHandle, store: Arc<Store>) -> Session {
        Session {
            store,
            hub: EventHub::default(),
            auth_rx: watch::channel(AuthState::Closed).1,
            connection_rx: watch::channel(ConnectionState::Connecting).1,
            protection_rx: watch::channel(StorageProtection::Unknown).1,
            database_rx: watch::channel(DatabaseState::Opening).1,
            database_retry: Arc::new(tokio::sync::Notify::new()),
            handle,
            messages: Arc::new(Mutex::new(MessageCache::default())),
            download_locks: files::DownloadLocks::default(),
            logged_out: Arc::new(AtomicBool::new(false)),
        }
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
            reducer::request_database_retry(&self.database_retry);
        }
    }

    pub fn subscribe(&self, filter: EventFilter) -> crate::events::Subscription {
        self.hub.subscribe(filter)
    }

    /// Live-update message payload cache (ADR-2 store re-read).
    pub fn cached_message(&self, chat_id: ChatId, message_id: MessageId) -> Option<Message> {
        self.messages.lock_unpoisoned().get(chat_id, message_id)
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

    /// Several users, in the order asked for, the store misses fetched
    /// together. One that cannot be fetched is left out and named in the log
    /// with `purpose` — a short list with no trace of why is how a broken
    /// connection would otherwise look.
    async fn fetch_users(&self, ids: Vec<UserId>, purpose: &str) -> Vec<User> {
        let fetched = join_all(ids.into_iter().map(|id| self.fetch_user(id))).await;
        found_or_logged(fetched, purpose)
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
    ///
    /// The request is handed to TDLib here, on the caller's thread, and only
    /// the wait for its answer runs on the tg-core runtime. Spawning the whole
    /// send instead let two calls reach TDLib in either order: a quick
    /// `closeChat` then `openChat` of the same chat could arrive reversed and
    /// leave TDLib treating the chat on screen as closed, and a cleared draft
    /// could lose to the older draft it replaced.
    fn spawn_send(&self, request: Value) {
        let _runtime = runtime().enter();
        self.handle.send_detached(request);
    }

    /// Sends requests that do not depend on one another all at once, and
    /// waits for every answer: one refusal does not stop the others from
    /// being sent. The result is the first error in request order, if any.
    async fn send_all(&self, requests: Vec<Value>) -> TdResult<()> {
        let answers = join_all(requests.into_iter().map(|request| {
            let ty = request["@type"].as_str().unwrap_or("?").to_owned();
            async move {
                let answer = self.handle.send_raw(request).await;
                if let Err(error) = &answer {
                    tracing::warn!(request = %ty, %error, "request failed");
                }
                answer
            }
        }))
        .await;
        answers
            .into_iter()
            .find_map(Result::err)
            .map_or(Ok(()), Err)
    }

    /// Waits until the reducer has applied what TDLib already promised —
    /// `ready` holding for the store — re-checking it each time `events`
    /// delivers something.
    ///
    /// `events` must have been subscribed *before* the request whose effect
    /// is awaited, or the update can be applied in the gap and never seen.
    /// The wait is bounded: TDLib sends the update ahead of its answer, so
    /// past [`STORE_CATCH_UP`] the update is not coming, and a caller left
    /// waiting would be a window that never opens. It runs on the tg-core
    /// runtime (the GTK main loop awaits these futures directly, and
    /// `tokio::time` panics off a Tokio runtime), and is cancelled with the
    /// future that awaits it.
    async fn wait_for_store(
        &self,
        events: crate::events::Subscription,
        what: &str,
        ready: impl Fn(&Store) -> bool + Send + Sync + 'static,
    ) -> TdResult<()> {
        if ready(&self.store) {
            return Ok(());
        }
        let task = RuntimeTask::spawn(store_catch_up(
            Arc::clone(&self.store),
            events,
            STORE_CATCH_UP,
            ready,
        ));
        store_wait_outcome(task.await, what)
    }

    /// Sends `request`, which creates or finds the chat with one user, and
    /// returns the chat's id with a [`EventFilter::ChatList`] subscription
    /// taken *before* the request — what [`Session::wait_for_chat`] needs to
    /// wait for the reducer to hold it, since TDLib sends `updateNewChat`
    /// ahead of its answer. The private and the secret chat both start here,
    /// and part ways over what a failed wait means.
    async fn request_user_chat(
        &self,
        user_id: UserId,
        request: Value,
    ) -> TdResult<(ChatId, crate::events::Subscription)> {
        let ty = request["@type"].as_str().unwrap_or("?").to_owned();
        if user_id == 0 {
            return Err(TdError::InvalidArgument(format!(
                "{ty} needs a user, and none was given"
            )));
        }
        let events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(request).await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| TdError::Decode(format!("{ty} returned no chat identifier")))?;
        Ok((chat_id, events))
    }
}

/// What a [`Session::wait_for_store`] caller is told, each way the wait can
/// end kept apart: a late update is not a malformed answer, and neither is
/// the runtime stopping.
fn store_wait_outcome(
    outcome: Result<StoreWait, tokio::task::JoinError>,
    what: &str,
) -> TdResult<()> {
    match outcome {
        Ok(StoreWait::Ready) => Ok(()),
        Ok(StoreWait::Closed) => Err(TdError::ClientClosed),
        // The request may well have worked; its update is only late.
        Ok(StoreWait::TimedOut) => Err(TdError::Timeout(format!(
            "{what} did not arrive from TDLib"
        ))),
        // Only the runtime stopping cancels a wait still awaited, and it
        // stops once every client has closed.
        Err(error) if error.is_cancelled() => Err(TdError::ClientClosed),
        // A panic in the wait is a bug in this crate, which no kind of TDLib
        // failure describes: it keeps the generic failure it always had, and
        // is logged in full where it can be traced.
        Err(error) => {
            tracing::error!(%error, what, "waiting for the store panicked");
            Err(TdError::Decode(format!(
                "waiting for {what} failed: {error}"
            )))
        }
    }
}

/// How long [`Session::wait_for_store`] gives the reducer to apply an update
/// TDLib sent ahead of its answer. Normally a matter of milliseconds; this
/// leaves room for a reducer still working through a reconnect's backlog.
const STORE_CATCH_UP: std::time::Duration = std::time::Duration::from_secs(10);

/// The body of [`Session::wait_for_store`]; needs a Tokio timer.
async fn store_catch_up(
    store: Arc<Store>,
    mut events: crate::events::Subscription,
    limit: std::time::Duration,
    ready: impl Fn(&Store) -> bool,
) -> StoreWait {
    let applied = tokio::time::timeout(limit, async {
        while !ready(&store) {
            if events.recv().await.is_none() {
                return false;
            }
        }
        true
    })
    .await;
    match applied {
        Ok(true) => StoreWait::Ready,
        Ok(false) => StoreWait::Closed,
        // One last look: the update may have landed with the timer.
        Err(_) if ready(&store) => StoreWait::Ready,
        Err(_) => StoreWait::TimedOut,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StoreWait {
    Ready,
    Closed,
    TimedOut,
}

/// Work on the tg-core runtime owned by the future that awaits it: dropping
/// that future — a picker closed mid-wait — cancels the work rather than
/// leaving it to run out its timer holding a subscription and the store.
struct RuntimeTask<T>(tokio::task::JoinHandle<T>);

impl<T: Send + 'static> RuntimeTask<T> {
    fn spawn(work: impl Future<Output = T> + Send + 'static) -> Self {
        RuntimeTask(runtime().spawn(work))
    }
}

impl<T> Future for RuntimeTask<T> {
    type Output = Result<T, tokio::task::JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx)
    }
}

impl<T> Drop for RuntimeTask<T> {
    fn drop(&mut self) {
        // A no-op for work that already finished.
        self.0.abort();
    }
}

/// What a batch of lookups found, in the order asked for. One that failed is
/// left out and named in the log with `purpose` — a short list with no trace
/// of why is how a broken connection would otherwise look.
fn found_or_logged<T>(fetched: Vec<TdResult<T>>, purpose: &str) -> Vec<T> {
    let mut found = Vec::with_capacity(fetched.len());
    let mut skipped = 0usize;
    let mut first_error = None;
    for item in fetched {
        match item {
            Ok(item) => found.push(item),
            Err(error) => {
                skipped += 1;
                first_error.get_or_insert(error);
            }
        }
    }
    if let Some(error) = first_error {
        tracing::warn!(skipped, %error, "{purpose}: some could not be fetched and were left out");
    }
    found
}

/// Awaits every future together and returns their outputs in order.
///
/// TDLib answers concurrent requests independently, so N lookups cost about
/// one round trip rather than N. It only polls, so it is runtime-agnostic
/// like every other session future: the GTK main loop can await it.
///
/// The price of having no waker per future: every wake polls each future
/// still pending, so a batch whose answers trickle in one at a time costs
/// N² polls in the worst case. The batches it is given keep that cheap: in
/// a user lookup a store hit is ready at its first poll, so only the misses
/// stay pending, and each further poll of a pending TDLib answer is one
/// channel check. A batch of thousands of slow futures wants a structure
/// with a waker per future instead.
async fn join_all<F: Future>(futures: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut pending: Vec<Option<Pin<Box<F>>>> =
        futures.into_iter().map(|f| Some(Box::pin(f))).collect();
    let mut outputs: Vec<Option<F::Output>> = std::iter::repeat_with(|| None)
        .take(pending.len())
        .collect();
    std::future::poll_fn(|cx| {
        let mut finished = true;
        for (slot, output) in pending.iter_mut().zip(outputs.iter_mut()) {
            let Some(future) = slot else {
                continue;
            };
            match future.as_mut().poll(cx) {
                Poll::Ready(value) => {
                    *output = Some(value);
                    // Dropped now rather than polled again.
                    *slot = None;
                }
                Poll::Pending => finished = false,
            }
        }
        if finished {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    outputs
        .into_iter()
        .map(|output| output.expect("every future has completed"))
        .collect()
}

/// A string TDLib's answer has to carry for the request to have meant
/// anything — a join payload, a link. TDLib serializes every field, so a
/// missing one means the answer was not the object asked for; handing on an
/// empty string instead only moves the failure somewhere it cannot be
/// traced to this request.
fn required_text(response: &Value, field: &str, request: &str) -> TdResult<String> {
    response[field]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| TdError::Decode(format!("{request} returned no {field}")))
}

/// The `int32` identifier a `callId`/`groupCallId`-shaped answer carries.
/// A made-up 0 would be a call this client then tracks and acts on.
fn required_id(response: &Value, request: &str) -> TdResult<i32> {
    response["id"]
        .as_i64()
        .filter(|id| *id != 0)
        .ok_or_else(|| TdError::Decode(format!("{request} returned no id")))
        .and_then(|id| {
            i32::try_from(id)
                .map_err(|_| TdError::Decode(format!("{request} returned an id out of range")))
        })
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

/// The first active username, or nothing. `editable_username` is no
/// fallback: with no active name it is a disabled one, which resolves to
/// nobody, and offering it to copy would hand out a handle that leads
/// nowhere (or to whoever claims it next).
fn primary_username(v: &Value) -> String {
    v["usernames"]["active_usernames"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(Value::as_str)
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
        // Public means any active username, read from the same field the
        // editor reads.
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

#[allow(clippy::too_many_arguments)]
fn chat_message_search_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    query: &str,
    secret: bool,
    next: Option<&ChatMessageSearchOffset>,
    limit: i64,
    filter: Option<crate::profile::MediaFilter>,
    narrowing: crate::types::SearchNarrowing,
) -> Value {
    let limit = limit.clamp(1, 100);
    let filter = match (narrowing.pinned, filter) {
        (true, _) => json!({"@type": "searchMessagesFilterPinned"}),
        (false, Some(filter)) => json!({"@type": filter.td_type()}),
        (false, None) => Value::Null,
    };
    let sender = narrowing.sender.map(crate::types::MessageSender::to_json);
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
            "sender_id": sender,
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
/// whether markdown was parsed is the caller's decision, not this one's —
/// each with the length of its text in UTF-16 code units, so a send that
/// stops part-way knows how much of `formatted` is left.
fn text_message_requests(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    formatted: &FormattedText,
    limit: usize,
) -> Vec<(Value, usize)> {
    crate::composer::split_formatted_text(formatted, limit)
        .iter()
        .enumerate()
        .map(|(index, part)| {
            (
                text_message_request(chat_id, topic, reply_to, part, index == 0),
                part.text.encode_utf16().count(),
            )
        })
        .collect()
}

/// One part of a text message. Only the first part carries the reply header
/// and clears the draft: the rest are continuations of the same message, not
/// replies of their own.
fn text_message_request(
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    reply_to: Option<MessageId>,
    part: &FormattedText,
    first: bool,
) -> Value {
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

/// `theme` is a `themeParameters` object for a provider's web form to
/// follow, or `None`.
fn payment_form_request(invoice: &payment::InputInvoice, theme: Option<Value>) -> Value {
    json!({
        "@type": "getPaymentForm",
        "input_invoice": invoice.to_json(),
        "theme": theme,
    })
}

fn validate_order_info_request(
    invoice: &payment::InputInvoice,
    order_info: &payment::OrderInfo,
    allow_save: bool,
) -> Value {
    json!({
        "@type": "validateOrderInfo",
        "input_invoice": invoice.to_json(),
        "order_info": order_info.to_json(),
        "allow_save": allow_save,
    })
}

/// What [`Session::send_payment_form`] submits for an invoice, by name. Two
/// of these are string identifiers and two are integers: passed in a row,
/// a transposition between them compiled, and its failure would be a wrong
/// charge rather than an error.
#[derive(Debug, Clone, Copy)]
pub struct PaymentSubmission<'a> {
    /// `paymentForm.id` of the form the user reviewed.
    pub payment_form_id: i64,
    /// `validatedOrderInfo.order_info_id`; empty when the invoice asked for
    /// no order information.
    pub order_info_id: &'a str,
    /// The chosen `shippingOption.id`; empty when nothing is shipped.
    pub shipping_option_id: &'a str,
    /// The provider's token for a card form; `None` for a Stars form.
    pub credentials: Option<&'a payment::PaymentCredentials>,
    /// The tip, in the currency's smallest units.
    pub tip_amount: i64,
}

fn send_payment_form_request(
    invoice: &payment::InputInvoice,
    submission: &PaymentSubmission<'_>,
) -> Value {
    json!({
        "@type": "sendPaymentForm",
        "input_invoice": invoice.to_json(),
        "payment_form_id": submission.payment_form_id,
        "order_info_id": submission.order_info_id,
        "shipping_option_id": submission.shipping_option_id,
        "credentials": submission.credentials.map(payment::PaymentCredentials::to_json),
        "tip_amount": submission.tip_amount,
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
pub(crate) fn parse_markdown(text: &FormattedText) -> FormattedText {
    let request = json!({
        "@type": "parseMarkdown",
        "text": text.to_json(),
    });
    match td_client::execute(&request) {
        Ok(v) => FormattedText::parse(&v),
        Err(error) => {
            // The error only: the text is what the user is writing.
            tracing::warn!(%error, "parseMarkdown failed; the text goes as written");
            text.clone()
        }
    }
}

/// The inverse of [`parse_markdown`], through TDLib `getMarkdownText`: the
/// markers are written back into the text, and only what Markdown cannot say
/// stays an entity (a named mention). TDLib checks the result parses back to
/// `text` and otherwise returns `text` unchanged, so literal markers inside
/// code are never turned into formatting by a second parse. A text with no
/// entities comes back as it is, unchecked: marker characters in it are
/// still there to be parsed.
pub(crate) fn markdown_text(text: &FormattedText) -> FormattedText {
    let request = json!({
        "@type": "getMarkdownText",
        "text": text.to_json(),
    });
    match td_client::execute(&request) {
        Ok(v) => FormattedText::parse(&v),
        Err(error) => {
            tracing::warn!(%error, "getMarkdownText failed; the text is kept with its entities");
            text.clone()
        }
    }
}

/// What an edit of a message with `text` starts from, through TDLib's own
/// Markdown both ways ([`EditText`]).
fn edit_text(text: &FormattedText) -> EditText {
    EditText::new(text, &markdown_text(text), parse_markdown)
}

impl Store {
    /// The one read-side flag write outside the reducer: `have_full` is
    /// monotonic metadata set from the `loadChats` 404 response, which only
    /// the requester observes (documented ADR-3 exception).
    pub(crate) fn mark_list_full_readside(&self, list: ChatListKey) {
        // The store's own policy for every lock (`RecoverRwLock`): a panic
        // elsewhere must not turn this one flag into a second panic.
        self.chat_lists
            .write_unpoisoned()
            .entry(list)
            .or_default()
            .have_full = true;
    }
}

/// Errors surfaced to auth screens, mapped to the words they show.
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
    use crate::events::SemanticEvent;

    /// The editor is offered where it has a section to show: a private
    /// channel's administrator who may only invite gets the invite link, a
    /// public one's has nothing to edit, and a member of a locked group is
    /// offered nothing.
    #[test]
    fn the_editor_is_offered_only_with_something_on_it() {
        let channel = ChatKind::Supergroup { is_channel: true };
        let inviter = json!({
            "@type": "chatMemberStatusAdministrator",
            "can_be_edited": false,
            "rights": {"@type": "chatAdministratorRights", "can_invite_users": true},
        });
        let private = json!({"status": inviter, "usernames": {"active_usernames": []}});
        let public = json!({"status": inviter, "usernames": {"active_usernames": ["news"]}});
        assert!(offers_editing(channel, ChatPermissions::NONE, &private));
        assert!(!offers_editing(channel, ChatPermissions::NONE, &public));
        let member = json!({"status": {"@type": "chatMemberStatusMember", "member_until_date": 0}});
        assert!(!offers_editing(
            ChatKind::Supergroup { is_channel: false },
            ChatPermissions::NONE,
            &member
        ));
    }

    /// Completes after `polls` pending polls, waking itself each time, so
    /// futures finish in an order other than the one they were given in.
    struct After {
        polls: u32,
        value: u32,
    }

    impl Future for After {
        type Output = u32;

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
            if self.polls == 0 {
                return Poll::Ready(self.value);
            }
            self.polls -= 1;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    #[tokio::test]
    async fn join_all_keeps_the_given_order_whatever_finishes_first() {
        let outputs = join_all([
            After { polls: 3, value: 1 },
            After { polls: 0, value: 2 },
            After { polls: 1, value: 3 },
        ])
        .await;
        assert_eq!(outputs, [1, 2, 3]);
        assert!(join_all(Vec::<After>::new()).await.is_empty());
    }

    #[tokio::test]
    async fn join_all_runs_its_futures_together() {
        // Each half waits for the other: awaited one at a time this would
        // never finish.
        let (first_tx, first_rx) = tokio::sync::oneshot::channel::<()>();
        let (second_tx, second_rx) = tokio::sync::oneshot::channel::<()>();
        let first = Box::pin(async move {
            first_tx.send(()).expect("receiver alive");
            second_rx.await.is_ok()
        }) as Pin<Box<dyn Future<Output = bool> + Send>>;
        let second = Box::pin(async move {
            let heard = first_rx.await.is_ok();
            second_tx.send(()).expect("receiver alive");
            heard
        }) as Pin<Box<dyn Future<Output = bool> + Send>>;
        let outputs =
            tokio::time::timeout(std::time::Duration::from_secs(5), join_all([first, second]))
                .await
                .expect("the two halves never met");
        assert_eq!(outputs, [true, true]);
    }

    #[tokio::test]
    async fn a_store_wait_ends_when_the_update_lands() {
        let (_, writer) = StoreWriter::for_test();
        let hub = EventHub::default();
        let events = hub.subscribe(EventFilter::ChatList);
        let waiting = tokio::spawn(store_catch_up(
            Arc::clone(&writer.store),
            events,
            std::time::Duration::from_secs(5),
            |store| store.with_chat(42, |_| ()).is_some(),
        ));
        tokio::task::yield_now().await;
        writer.upsert_chat(Chat::parse(&json!({
            "@type": "chat",
            "id": 42,
            "type": {"@type": "chatTypePrivate", "user_id": 5},
        })));
        hub.publish(SemanticEvent::ChatUpdated { chat_id: 42 });
        assert_eq!(waiting.await.expect("wait task"), StoreWait::Ready);
    }

    #[tokio::test]
    async fn a_store_wait_is_bounded_and_notices_a_closed_hub() {
        let store = Arc::new(Store::default());
        let hub = EventHub::default();
        let never = |store: &Store| store.with_chat(42, |_| ()).is_some();

        let events = hub.subscribe(EventFilter::ChatList);
        let waited = store_catch_up(
            Arc::clone(&store),
            events,
            std::time::Duration::from_millis(20),
            never,
        )
        .await;
        assert_eq!(waited, StoreWait::TimedOut);

        let events = hub.subscribe(EventFilter::ChatList);
        drop(hub);
        let waited = store_catch_up(store, events, std::time::Duration::from_secs(5), never).await;
        assert_eq!(waited, StoreWait::Closed);
    }

    /// A late update, a client gone and a runtime stopping are three
    /// different answers, and none of them is a malformed response.
    #[tokio::test]
    async fn each_way_a_store_wait_ends_is_its_own_error() {
        assert!(store_wait_outcome(Ok(StoreWait::Ready), "chat 1").is_ok());
        assert!(matches!(
            store_wait_outcome(Ok(StoreWait::TimedOut), "chat 1"),
            Err(TdError::Timeout(what)) if what.contains("chat 1")
        ));
        assert!(matches!(
            store_wait_outcome(Ok(StoreWait::Closed), "chat 1"),
            Err(TdError::ClientClosed)
        ));

        let stopped = tokio::spawn(std::future::pending::<StoreWait>());
        stopped.abort();
        let cancelled = stopped.await;
        assert!(matches!(
            store_wait_outcome(cancelled, "chat 1"),
            Err(TdError::ClientClosed)
        ));
    }

    #[test]
    fn answers_without_their_payload_are_errors_not_empty_values() {
        let joined = json!({"@type": "text", "text": "{\"transport\":{}}"});
        assert_eq!(
            required_text(&joined, "text", "joinVideoChat")
                .ok()
                .as_deref(),
            Some("{\"transport\":{}}")
        );
        assert!(required_text(
            &json!({"@type": "text", "text": ""}),
            "text",
            "joinVideoChat"
        )
        .is_err());
        assert!(required_text(&json!({"@type": "messageLink"}), "link", "getMessageLink").is_err());

        assert_eq!(
            required_id(&json!({"@type": "callId", "id": 17}), "createCall").ok(),
            Some(17)
        );
        assert!(required_id(&json!({"@type": "callId"}), "createCall").is_err());
        assert!(required_id(&json!({"@type": "callId", "id": 0}), "createCall").is_err());
        assert!(required_id(
            &json!({"@type": "groupCallId", "id": i64::from(i32::MAX) + 1}),
            "createVideoChat"
        )
        .is_err());
    }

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
        let text = &requests[0].0["input_message_content"]["text"];
        assert_eq!(text["text"], label);
        assert_eq!(text["entities"], json!([]));
    }

    #[test]
    fn only_the_first_text_part_carries_the_reply_header() {
        let requests = text_message_requests(1, None, Some(9), &FormattedText::plain("abcdef"), 3);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].0["reply_to"]["message_id"], 9);
        assert!(requests[1].0.get("reply_to").is_none());
        assert_eq!(requests[1].0["input_message_content"]["clear_draft"], false);
        // What is left after each part, should the next one fail.
        assert_eq!((requests[0].1, requests[1].1), (3, 3));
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
        let invoice = payment::InputInvoice::Message {
            chat_id: 12,
            message_id: 34,
        };
        assert_eq!(
            payment_form_request(&invoice, None),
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
        let request = send_payment_form_request(
            &invoice,
            &PaymentSubmission {
                payment_form_id: 56,
                order_info_id: "order",
                shipping_option_id: "shipping",
                credentials: Some(&credentials),
                tip_amount: 7,
            },
        );
        assert_eq!(request["@type"], "sendPaymentForm");
        assert_eq!(request["payment_form_id"], 56);
        assert_eq!(request["order_info_id"], "order");
        assert_eq!(request["shipping_option_id"], "shipping");
        assert_eq!(request["tip_amount"], 7);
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
        let request = validate_order_info_request(&invoice, &order, true);
        assert_eq!(request["@type"], "validateOrderInfo");
        let named = payment::InputInvoice::Name("shop-item".into());
        assert_eq!(
            payment_form_request(&named, Some(json!({"@type": "themeParameters"})))
                ["input_invoice"],
            json!({"@type": "inputInvoiceName", "name": "shop-item"})
        );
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

    /// What a partial send puts back must send as the rest of the first
    /// attempt would have: same text, same formatting, wherever the cut fell.
    #[test]
    fn an_unsent_rest_goes_back_as_markdown_that_parses_the_same() {
        fn spans(text: &FormattedText) -> Vec<(i64, i64, String)> {
            let mut spans: Vec<_> = text
                .entities
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| {
                    (
                        e["offset"].as_i64().unwrap_or(-1),
                        e["length"].as_i64().unwrap_or(-1),
                        e["type"].to_string(),
                    )
                })
                .collect();
            spans.sort();
            spans
        }
        let composed = FormattedText {
            text: "Alice: **bold words** then `a**b` and ||hidden|| [site](https://example.com) ~~gone~~ __end__"
                .into(),
            entities: json!([{
                "@type": "textEntity",
                "offset": 0,
                "length": 5,
                "type": {"@type": "textEntityTypeMentionName", "user_id": 42},
            }]),
        };
        let parsed = parse_markdown(&composed);
        assert!(spans(&parsed).len() > 5, "the fixture parsed: {parsed:?}");
        let units = parsed.text.encode_utf16().count();
        for cut in 0..units {
            let unsent = crate::composer::formatted_text_from(&parsed, cut);
            let restored = markdown_text(&unsent);
            // The message box keeps named mentions and nothing else.
            let in_box = FormattedText {
                text: restored.text.clone(),
                entities: Value::Array(
                    restored
                        .entities
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|e| e["type"]["@type"] == "textEntityTypeMentionName")
                        .cloned()
                        .collect(),
                ),
            };
            let resent = parse_markdown(&in_box);
            assert_eq!(resent.text, unsent.text, "cut at {cut}: {restored:?}");
            assert_eq!(spans(&resent), spans(&unsent), "cut at {cut}: {restored:?}");
        }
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
    fn profile_photo_download_requests_use_fixed_priorities() {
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
            chat_message_search_request(
                42,
                None,
                "needle",
                false,
                Some(&next),
                500,
                None,
                Default::default()
            ),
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
        // there is no dedicated TDLib request for shared media. It is that
        // request in a secret chat too: TDLib splits the two on the *query*,
        // not on the chat. `searchSecretMessages` says "If empty,
        // searchChatMessages must be used instead", and `searchChatMessages`
        // refuses a secret chat only "with a non-empty query". Shared media
        // is always an empty query, so `Session::chat_media` passes
        // `secret = false` for every chat.
        let request = chat_message_search_request(
            42,
            None,
            "",
            false,
            None,
            50,
            Some(crate::profile::MediaFilter::Audio),
            Default::default(),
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
            Default::default(),
        );
        assert_eq!(request["@type"], "searchSecretMessages");
        assert_eq!(request["offset"], "cursor");
        assert_eq!(
            request["filter"]["@type"],
            "searchMessagesFilterPhotoAndVideo"
        );
    }

    #[test]
    fn a_narrowed_search_names_its_sender_or_the_pinned_filter() {
        let request = chat_message_search_request(
            42,
            None,
            "",
            false,
            None,
            50,
            None,
            crate::types::SearchNarrowing {
                sender: Some(crate::types::MessageSender::User(7)),
                pinned: false,
            },
        );
        assert_eq!(request["sender_id"]["@type"], "messageSenderUser");
        assert_eq!(request["sender_id"]["user_id"], 7);
        let request = chat_message_search_request(
            42,
            None,
            "",
            false,
            None,
            50,
            Some(crate::profile::MediaFilter::Audio),
            crate::types::SearchNarrowing {
                sender: None,
                pinned: true,
            },
        );
        assert_eq!(request["filter"]["@type"], "searchMessagesFilterPinned");
        assert!(request["sender_id"].is_null());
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

        let search = chat_message_search_request(
            70,
            topic,
            "needle",
            false,
            None,
            50,
            None,
            Default::default(),
        );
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
            chat_message_search_request(
                7,
                None,
                "needle",
                true,
                Some(&next),
                50,
                None,
                Default::default()
            ),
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
        // With no active name the editable one is a disabled one, which
        // reaches nobody: there is no username to offer.
        assert_eq!(
            primary_username(&json!({
                "usernames": {
                    "active_usernames": [],
                    "disabled_usernames": ["old"],
                    "editable_username": "old",
                }
            })),
            ""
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
        let english = describe_auth_error(&flood);
        assert_eq!(english, t!("core-auth-error-flood", seconds = 30));
        assert_eq!(
            describe_auth_error(&wrong),
            t!("core-auth-error-code-invalid")
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                describe_auth_error(&flood),
                t!("core-auth-error-flood", seconds = 30)
            );
            assert_ne!(describe_auth_error(&flood), english, "still in English");
            assert_eq!(
                describe_auth_error(&wrong),
                t!("core-auth-error-code-invalid")
            );
        });
    }
}
