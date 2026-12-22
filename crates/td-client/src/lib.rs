//! tdjson client runtime.
//!
//! One OS thread blocks on `td_receive` for every TDLib client in the
//! process. Responses are correlated with the stock `@extra` field; updates
//! are routed to a per-client unbounded channel consumed by the session
//! reducer in `tg-core`.
//!
//! Security invariant: request payloads are never logged — they can contain
//! api_hash, phone numbers, and 2FA passwords. Only `@type` names are traced.

mod ffi;

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use zeroize::{Zeroize, Zeroizing};

/// A TDLib API error, returned as a value (never panics across the binding).
#[derive(Debug, Clone, thiserror::Error)]
pub enum TdError {
    #[error("TDLib error {code}: {message}")]
    Api { code: i32, message: String },
    #[error("TDLib client closed before responding")]
    ClientClosed,
    #[error("failed to decode TDLib response: {0}")]
    Decode(String),
    /// A request refused before it was sent, because an argument is one
    /// TDLib could not act on — no user to create a chat with, a value out
    /// of the field's range. Not TDLib's answer: nothing reached it.
    #[error("invalid request: {0}")]
    InvalidArgument(String),
    /// Something TDLib promised — an answer, or an update it sends ahead of
    /// one — did not arrive in time. The request may still have taken
    /// effect, unlike a [`TdError::Decode`] of an answer that did arrive.
    #[error("TDLib did not deliver in time: {0}")]
    Timeout(String),
}

impl TdError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, TdError::Api { code: 404, .. })
    }

    /// The wait a flood-limit error asks for, in seconds.
    ///
    /// TDLib reports one as `Too Many Requests: retry after N`, the whole
    /// message (`Global::get_retry_after` reads it the same way); the
    /// server's own `FLOOD_WAIT_N` is accepted too. Anything else is not a
    /// flood limit, whatever digits it happens to end in, and neither is a
    /// wait of zero.
    pub fn flood_wait_secs(&self) -> Option<u64> {
        let TdError::Api { message, .. } = self else {
            return None;
        };
        let seconds = message
            .strip_prefix("Too Many Requests: retry after ")
            .or_else(|| message.strip_prefix("FLOOD_WAIT_"))?;
        if seconds.is_empty() || !seconds.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds.parse().ok().filter(|&seconds| seconds > 0)
    }
}

pub type TdResult<T> = Result<T, TdError>;

/// A typed TDLib function: serializes to the request JSON (including `@type`)
/// and declares its response type.
pub trait TdFunction: Serialize {
    type Output: DeserializeOwned;
}

/// Where the answer to one request goes.
enum Reply {
    /// To the caller awaiting it.
    Awaited(oneshot::Sender<Value>),
    /// Nowhere: nobody waits, and a failure is logged under this `@type`.
    Detached(String),
}

/// A request TDLib has not answered yet.
struct Pending {
    /// The client it went to, so that client's end can release it.
    client_id: i32,
    reply: Reply,
}

/// The client identifier of a handle made after shutdown. TDLib numbers its
/// clients from 1, so this one names no TDLib instance.
const NO_CLIENT: i32 = 0;

struct RuntimeInner {
    next_extra: AtomicU64,
    /// Whether requests and new clients are still taken. Every `td_send` of
    /// a request and every new update route happens under a read lock, and
    /// shutdown clears this under the write lock: after that nothing new
    /// reaches TDLib, and nothing begun before it is still on its way.
    accepting: RwLock<bool>,
    stopping: AtomicBool,
    responses: Mutex<HashMap<u64, Pending>>,
    sessions: Mutex<HashMap<i32, mpsc::UnboundedSender<Value>>>,
    /// What answers in TDLib's place, for a [`TdHandle::scripted`] handle.
    #[cfg(any(test, feature = "test-support"))]
    script: OnceLock<Script>,
}

/// Answers a request the way TDLib would.
#[cfg(any(test, feature = "test-support"))]
type Script = Box<dyn Fn(&Value) -> Value + Send + Sync>;

impl RuntimeInner {
    fn new() -> Self {
        RuntimeInner {
            next_extra: AtomicU64::new(1),
            accepting: RwLock::new(true),
            stopping: AtomicBool::new(false),
            responses: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            #[cfg(any(test, feature = "test-support"))]
            script: OnceLock::new(),
        }
    }

    /// Forgets a client: its update route, and every request still waiting
    /// on it, whose callers then see [`TdError::ClientClosed`] rather than
    /// wait for an answer that is not coming.
    fn forget_client(&self, client_id: i32) {
        self.sessions
            .lock()
            .expect("sessions lock poisoned")
            .remove(&client_id);
        self.responses
            .lock()
            .expect("responses lock poisoned")
            .retain(|_, pending| pending.client_id != client_id);
    }
}

/// Process-global tdjson runtime owning the receive thread.
pub struct TdRuntime {
    inner: Arc<RuntimeInner>,
    receive_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static RUNTIME: OnceLock<TdRuntime> = OnceLock::new();

impl TdRuntime {
    /// Returns the global runtime, spawning the receive thread on first use.
    /// After [`TdRuntime::shutdown_global`] it is the same runtime, stopped.
    pub fn global() -> &'static TdRuntime {
        RUNTIME.get_or_init(|| {
            let inner = Arc::new(RuntimeInner::new());
            let thread_inner = Arc::clone(&inner);
            let receive_thread = std::thread::Builder::new()
                .name("td-receive".into())
                .spawn(move || receive_loop(thread_inner))
                .expect("failed to spawn td-receive thread");
            TdRuntime {
                inner,
                receive_thread: Mutex::new(Some(receive_thread)),
            }
        })
    }

    /// Creates a new TDLib client id and registers its update channel.
    /// TDLib will emit `updateAuthorizationState: authorizationStateWaitTdlibParameters`
    /// once the first request is sent.
    ///
    /// Once shutdown has begun there is no TDLib instance to be had: the
    /// handle's requests fail with [`TdError::ClientClosed`] and its update
    /// channel is already closed.
    pub fn create_client(&self) -> (TdHandle, mpsc::UnboundedReceiver<Value>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let accepting = self
            .inner
            .accepting
            .read()
            .expect("accepting lock poisoned");
        let client_id = if *accepting {
            // SAFETY: no arguments; it only reserves an identifier.
            let client_id = unsafe { ffi::td_create_client_id() };
            self.inner
                .sessions
                .lock()
                .expect("sessions lock poisoned")
                .insert(client_id, tx);
            client_id
        } else {
            NO_CLIENT
        };
        drop(accepting);
        (
            TdHandle {
                client_id,
                inner: Arc::clone(&self.inner),
            },
            rx,
        )
    }

    /// Drops the update route for a closed client, and every request still
    /// waiting on it: their callers see [`TdError::ClientClosed`].
    pub fn unregister_client(&self, client_id: i32) {
        self.inner.forget_client(client_id);
    }

    /// Stops the process-global receive loop and joins its OS thread.
    ///
    /// Every client should already have reached `authorizationStateClosed`.
    /// As a final safety net, any route which is still registered is sent a
    /// close request and given a bounded opportunity to report that state.
    /// Leaving this thread alive while C/C++ process destructors dismantle
    /// TDLib races those destructors against `td_receive` and TDLib's own
    /// scheduler teardown.
    ///
    /// For the same reason the runtime does not start again. From the moment
    /// this begins, no request reaches TDLib and none is left waiting: each
    /// fails with [`TdError::ClientClosed`]. A second call does nothing.
    pub fn shutdown_global() {
        let Some(runtime) = RUNTIME.get() else {
            return;
        };
        runtime.shutdown();
    }

    fn shutdown(&self) {
        let mut receive_thread = self
            .receive_thread
            .lock()
            .expect("receive thread lock poisoned");
        let Some(receive_thread) = receive_thread.take() else {
            return;
        };

        // Before the snapshot: a client created by another thread from here
        // on gets no route, so none can miss its close request below.
        *self
            .inner
            .accepting
            .write()
            .expect("accepting lock poisoned") = false;

        let clients: Vec<i32> = self
            .inner
            .sessions
            .lock()
            .expect("sessions lock poisoned")
            .keys()
            .copied()
            .collect();
        if !clients.is_empty() {
            let close = CString::new(r#"{"@type":"close"}"#).expect("static JSON has no NUL");
            for client_id in clients {
                // SAFETY: td_send copies the request during this call. The
                // CString remains alive for the entire loop.
                unsafe { ffi::td_send(client_id, close.as_ptr()) };
            }

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !self
                .inner
                .sessions
                .lock()
                .expect("sessions lock poisoned")
                .is_empty()
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }

        let remaining = self
            .inner
            .sessions
            .lock()
            .expect("sessions lock poisoned")
            .len();
        if remaining != 0 {
            tracing::warn!(
                remaining,
                "TDLib clients did not close before runtime shutdown"
            );
        }
        self.inner.stopping.store(true, Ordering::Release);
        if receive_thread.join().is_err() {
            tracing::warn!("td-receive thread panicked during shutdown");
        }
        self.inner
            .sessions
            .lock()
            .expect("sessions lock poisoned")
            .clear();
        self.inner
            .responses
            .lock()
            .expect("responses lock poisoned")
            .clear();
    }
}

/// Handle to one TDLib client instance. Cheap to clone.
#[derive(Clone)]
pub struct TdHandle {
    client_id: i32,
    inner: Arc<RuntimeInner>,
}

impl TdHandle {
    pub fn client_id(&self) -> i32 {
        self.client_id
    }

    /// A handle on which every request fails at once with
    /// [`TdError::ClientClosed`], as after shutdown, and nothing reaches
    /// TDLib: for tests of what a caller does when a request is refused.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn refusing() -> TdHandle {
        let inner = RuntimeInner::new();
        *inner.accepting.write().expect("accepting lock poisoned") = false;
        TdHandle {
            client_id: NO_CLIENT,
            inner: Arc::new(inner),
        }
    }

    /// A handle whose plain requests are answered by `script`, given each
    /// request and returning the object TDLib would, and nothing reaches
    /// TDLib: for tests of an operation made of several requests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn scripted(script: impl Fn(&Value) -> Value + Send + Sync + 'static) -> TdHandle {
        let inner = RuntimeInner::new();
        let _ = inner.script.set(Box::new(script));
        TdHandle {
            client_id: NO_CLIENT,
            inner: Arc::new(inner),
        }
    }

    /// Sends a raw JSON request and awaits the correlated response.
    /// The `@extra` field is managed here; callers must not set it.
    pub async fn send_raw(&self, mut request: Value) -> TdResult<Value> {
        let (tx, rx) = oneshot::channel();
        self.dispatch(&mut request, Reply::Awaited(tx), |request| {
            self.send_plain(request)
        });
        answer(rx).await
    }

    /// Stamps a request with its `@extra`, records where the answer for it
    /// is to be delivered (ADR-1 correlation) and has `send` put it on the
    /// wire. Once shutdown has begun it does neither: `reply` drops unsent,
    /// so an awaiting caller sees [`TdError::ClientClosed`] at once.
    fn dispatch(&self, request: &mut Value, reply: Reply, send: impl FnOnce(&Value)) {
        let accepting = self
            .inner
            .accepting
            .read()
            .expect("accepting lock poisoned");
        if !*accepting {
            tracing::debug!(
                request = request["@type"].as_str().unwrap_or("?"),
                "TDLib request refused: the runtime has shut down"
            );
            return;
        }
        let extra = self.inner.next_extra.fetch_add(1, Ordering::Relaxed);
        request
            .as_object_mut()
            .expect("TDLib request must be a JSON object")
            .insert("@extra".into(), Value::from(extra));
        tracing::trace!(
            request = request["@type"].as_str().unwrap_or("?"),
            extra,
            "td_send"
        );
        self.inner
            .responses
            .lock()
            .expect("responses lock poisoned")
            .insert(
                extra,
                Pending {
                    client_id: self.client_id,
                    reply,
                },
            );
        send(request);
    }

    fn send_plain(&self, request: &Value) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(script) = self.inner.script.get() {
            let mut answer = script(request);
            answer["@extra"] = request["@extra"].clone();
            deliver(&self.inner, answer);
            return;
        }
        let payload = CString::new(serde_json::to_vec(request).expect("serializable request"))
            .expect("TDLib JSON contains no NUL bytes");
        // SAFETY: a NUL-terminated JSON object, alive for the whole call, to
        // a client identifier TDLib issued.
        unsafe { ffi::td_send(self.client_id, payload.as_ptr()) };
    }

    /// [`TdHandle::send_raw`] for a request carrying a password, a recovery
    /// code or a card field.
    ///
    /// Identical on the wire; the difference is what is left in memory
    /// afterwards. The ordinary path produces three unzeroized heap
    /// allocations that outlive the call - the `Value`'s own `String`,
    /// `serde_json::to_vec`'s buffer, and `CString`'s copy of that - and a
    /// freed allocation keeps its bytes until something reuses them, which
    /// puts the plaintext within reach of a `systemd-coredump` capture or of
    /// unencrypted swap after hibernation. `Zeroizing<String>` at the call
    /// site is correct as far as it goes, and it stops here, at the
    /// serialization boundary.
    ///
    /// So: the payload lives in one wiped buffer ([`secret_payload`]), the
    /// terminator is appended to it rather than copied into a second
    /// allocation by `CString`, and the request is taken **by value** so
    /// every string inside it can be wiped before it drops. TDLib parses the
    /// payload during `td_send`, so it does not have to outlive the call.
    ///
    /// All of that happens before this returns, not when the future is first
    /// polled: a future dropped unpolled — the losing arm of a `select!` —
    /// would otherwise drop the request unwiped. Only the wait for the
    /// answer is left to the future.
    pub fn send_secret(
        &self,
        mut request: Value,
    ) -> impl Future<Output = TdResult<Value>> + Send + 'static {
        let (tx, rx) = oneshot::channel();
        self.dispatch(&mut request, Reply::Awaited(tx), |request| {
            let payload = secret_payload(request);
            // SAFETY: a NUL-terminated JSON object, alive for the whole
            // call, to a client identifier TDLib issued.
            unsafe { ffi::td_send(self.client_id, payload.as_ptr().cast()) };
        });
        zeroize_strings(&mut request);
        drop(request);
        answer(rx)
    }

    /// Typed send: serializes `f`, decodes the response as `F::Output`.
    pub async fn send<F: TdFunction>(&self, f: F) -> TdResult<F::Output> {
        let request = serde_json::to_value(&f).expect("serializable function");
        let response = self.send_raw(request).await?;
        serde_json::from_value(response).map_err(|e| TdError::Decode(e.to_string()))
    }

    /// Fire-and-forget send for functions whose response is irrelevant
    /// (e.g. `setOption` during bootstrap). Errors surface only in the log,
    /// written by the receive thread when the answer arrives, so this needs
    /// no async runtime on the calling thread.
    ///
    /// The request reaches TDLib before this returns. So detached requests
    /// keep their place in line with every send that follows them, which
    /// bootstrap relies on: its options must arrive before
    /// `setTdlibParameters`, yet cannot be awaited there.
    pub fn send_detached(&self, mut request: Value) {
        let request_type = request["@type"].as_str().unwrap_or("?").to_owned();
        self.dispatch(&mut request, Reply::Detached(request_type), |request| {
            self.send_plain(request)
        });
    }
}

/// The answer a dispatched request's `reply` receives.
async fn answer(reply: oneshot::Receiver<Value>) -> TdResult<Value> {
    into_result(reply.await.map_err(|_| TdError::ClientClosed)?)
}

/// Serializes a request carrying a secret into a NUL-terminated buffer that
/// is wiped when it drops — the only buffer the bytes ever occupy.
///
/// `serde_json::to_vec` grows its buffer by reallocation, and every move
/// leaves the bytes written so far behind in freed memory. So the length is
/// measured first, by a serialization that keeps nothing, and the buffer is
/// allocated once at its final size, terminator included.
///
/// The second serialization writes into that buffer as a slice, which cannot
/// grow: had it come out longer than measured, it would fail rather than
/// reallocate and leave a copy behind. A check after the fact could only
/// report a copy already freed.
fn secret_payload(request: &Value) -> Zeroizing<Vec<u8>> {
    let mut length = ByteCount(0);
    serde_json::to_writer(&mut length, request).expect("serializable request");
    // Zero-filled, so the last byte is the terminator already. `serde_json`
    // escapes an embedded NUL as an escape sequence rather than a raw byte,
    // so the JSON before it contains none.
    let mut payload = Zeroizing::new(vec![0; length.0 + 1]);
    let mut unwritten = &mut payload[..length.0];
    serde_json::to_writer(&mut unwritten, request)
        .expect("a secret's serialization outgrew its buffer");
    payload
}

/// A writer that keeps nothing but the number of bytes written to it.
struct ByteCount(usize);

impl std::io::Write for ByteCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Overwrites every string inside a JSON value in place.
///
/// `serde_json::Value` hands out no way to wipe its `String`s, so this walks
/// the tree. Keys are left alone: they are TDLib field names, all of them
/// compile-time constants at the call sites this serves.
fn zeroize_strings(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(zeroize_strings),
        Value::Object(fields) => fields.iter_mut().for_each(|(_, v)| zeroize_strings(v)),
        _ => {}
    }
}

/// Synchronous local execution (`parseMarkdown`, log setup…). Safe on any
/// thread, must never be given network-bound functions.
pub fn execute(request: &Value) -> TdResult<Value> {
    let payload = CString::new(serde_json::to_vec(request).expect("serializable request"))
        .expect("TDLib JSON contains no NUL bytes");
    // SAFETY: a NUL-terminated JSON object, alive for the whole call.
    let result = unsafe { ffi::td_execute(payload.as_ptr()) };
    if result.is_null() {
        return Err(TdError::Decode("td_execute returned null".into()));
    }
    // SAFETY: non-null, NUL-terminated, and valid until this thread's next
    // td_execute or td_receive; parsed before either can happen.
    let bytes = unsafe { CStr::from_ptr(result) }.to_bytes();
    let value: Value = serde_json::from_slice(bytes).map_err(|e| TdError::Decode(e.to_string()))?;
    into_result(value)
}

/// Configures TDLib file logging before any client exists.
/// The log itself never receives request payloads at verbosity <= 2.
///
/// When TDLib refuses either setting — a file it cannot open, a level out of
/// range — the log is turned off instead ([`disable_logging`]) and the
/// refusal is logged here. Left as it was, the log would stay on stderr, or
/// in the file at TDLib's default verbosity of 5, which writes whole
/// requests.
pub fn init_logging(log_path: &str, verbosity: i32) {
    let configured = execute(&serde_json::json!({
        "@type": "setLogStream",
        "log_stream": {
            "@type": "logStreamFile",
            "path": log_path,
            "max_file_size": 8 * 1024 * 1024,
            // Keep the app's own stderr (tracing) separate from TDLib's log.
            "redirect_stderr": false,
        }
    }))
    .and_then(|_| {
        execute(&serde_json::json!({
            "@type": "setLogVerbosityLevel",
            "new_verbosity_level": verbosity,
        }))
    });
    if let Err(error) = configured {
        tracing::error!(%error, "TDLib's log could not be set up, so it is turned off");
        disable_logging();
    }
}

/// Turns TDLib's own log off: no stream and verbosity 0. For when there is
/// no safe file to log to. Doing nothing is not the same: TDLib's default is
/// stderr at verbosity 5, which writes whole requests, answers and updates —
/// message text and phone numbers — wherever stderr goes.
///
/// TDLib accepts both settings unconditionally; should it ever refuse one,
/// the refusal is logged rather than passed over.
pub fn disable_logging() {
    let requests = [
        serde_json::json!({
            "@type": "setLogStream",
            "log_stream": { "@type": "logStreamEmpty" },
        }),
        serde_json::json!({
            "@type": "setLogVerbosityLevel",
            "new_verbosity_level": 0,
        }),
    ];
    for request in &requests {
        if let Err(error) = execute(request) {
            tracing::error!(
                request = request["@type"].as_str().unwrap_or("?"),
                %error,
                "TDLib's log could not be turned off"
            );
        }
    }
}

fn into_result(value: Value) -> TdResult<Value> {
    if value["@type"] == "error" {
        Err(TdError::Api {
            code: value["code"].as_i64().unwrap_or(0) as i32,
            message: value["message"].as_str().unwrap_or("").to_owned(),
        })
    } else {
        Ok(value)
    }
}

fn receive_loop(inner: Arc<RuntimeInner>) {
    while !inner.stopping.load(Ordering::Acquire) {
        // A short timeout gives orderly process shutdown a bounded join
        // latency. There is still only one process-wide caller.
        // SAFETY: this thread is the only one that calls td_receive.
        let raw = unsafe { ffi::td_receive(0.5) };
        if raw.is_null() {
            continue;
        }
        // The returned pointer is valid only until the next td_receive call;
        // this is the sole thread calling it, and the parse below copies out
        // everything it keeps before the loop comes round again. Decoding
        // from the borrowed bytes avoids copying every update — including a
        // history page of a hundred messages — into an owned String first.
        // SAFETY: non-null and NUL-terminated, per td_json_client.h.
        let bytes = unsafe { CStr::from_ptr(raw) }.to_bytes();
        let value: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(error = %e, "undecodable td_receive payload");
                continue;
            }
        };
        deliver(&inner, value);
    }
}

/// Where one message from `td_receive` goes.
#[derive(Debug, PartialEq)]
enum Route {
    /// The answer to the request stamped with this `@extra`.
    Response(u64),
    /// An update for this client.
    Update(i32),
    /// Neither: an `@extra` this crate never wrote, or no client identifier
    /// that fits TDLib's `int`. Guessing one would hand the message to
    /// whichever client happened to match.
    Unroutable,
}

fn route(value: &Value) -> Route {
    // Only answers carry `@extra`, so one present is never an update.
    if let Some(extra) = value.get("@extra") {
        return extra.as_u64().map_or(Route::Unroutable, Route::Response);
    }
    value
        .get("@client_id")
        .and_then(Value::as_i64)
        .and_then(|client_id| i32::try_from(client_id).ok())
        .map_or(Route::Unroutable, Route::Update)
}

fn deliver(inner: &RuntimeInner, mut value: Value) {
    match route(&value) {
        Route::Response(extra) => {
            let pending = inner
                .responses
                .lock()
                .expect("responses lock poisoned")
                .remove(&extra);
            // None: its client was forgotten, or shutdown let it go.
            let Some(pending) = pending else {
                return;
            };
            match pending.reply {
                Reply::Awaited(tx) => {
                    if let Some(object) = value.as_object_mut() {
                        object.remove("@extra");
                    }
                    // The caller may have stopped waiting; nothing to do.
                    let _ = tx.send(value);
                }
                Reply::Detached(request) => {
                    if let Err(error) = into_result(value) {
                        tracing::warn!(%request, %error, "detached TDLib request failed");
                    }
                }
            }
        }
        Route::Update(client_id) => {
            let authorization_closed = value["@type"] == "updateAuthorizationState"
                && value["authorization_state"]["@type"] == "authorizationStateClosed";
            let route = {
                let sessions = inner.sessions.lock().expect("sessions lock poisoned");
                sessions.get(&client_id).cloned()
            };
            match route {
                Some(tx) => {
                    // Receiver dropped => session shutting down; drop the update.
                    let _ = tx.send(value);
                }
                None => {
                    tracing::trace!(client_id, "update for unregistered client dropped");
                }
            }
            if authorization_closed {
                // Deliver the final update first so Session::close can
                // observe it. Forgetting the client then lets the reducer
                // finish, makes shutdown independent of a surviving Session
                // handle, and releases any request TDLib will now never
                // answer: this is the client's last message.
                inner.forget_client(client_id);
            }
        }
        Route::Unroutable => {
            tracing::warn!(
                object = value["@type"].as_str().unwrap_or("?"),
                "TDLib message with no usable @extra or @client_id dropped"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::sync::oneshot::error::TryRecvError;

    /// Left alone, TDLib logs whole requests to stderr; turned off, it keeps
    /// no stream and says nothing. One test, because TDLib's log settings
    /// belong to the whole process.
    #[test]
    fn the_log_is_the_file_asked_for_or_none_at_all() {
        let log_stream = || execute(&json!({"@type": "getLogStream"})).expect("log stream");
        let verbosity = || {
            execute(&json!({"@type": "getLogVerbosityLevel"})).expect("verbosity")
                ["verbosity_level"]
                .clone()
        };

        disable_logging();
        assert_eq!(log_stream()["@type"], "logStreamEmpty");
        assert_eq!(verbosity(), 0);

        struct RemoveOnDrop(std::path::PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let scratch = RemoveOnDrop(
            std::env::temp_dir().join(format!("td-client-log-{}-{nanos}", std::process::id())),
        );
        let directory = &scratch.0;
        std::fs::create_dir_all(directory).expect("log directory");
        init_logging(directory.join("tdlib.log").to_str().expect("UTF-8"), 1);
        assert_eq!(log_stream()["@type"], "logStreamFile");
        assert_eq!(verbosity(), 1);

        // A file TDLib cannot open leaves no log, not the previous one or
        // stderr.
        init_logging(
            directory.join("missing/tdlib.log").to_str().expect("UTF-8"),
            1,
        );
        assert_eq!(log_stream()["@type"], "logStreamEmpty");
        assert_eq!(verbosity(), 0);

        // Nor does a level TDLib refuses.
        init_logging(directory.join("tdlib.log").to_str().expect("UTF-8"), -1);
        assert_eq!(log_stream()["@type"], "logStreamEmpty");
        assert_eq!(verbosity(), 0);
    }

    #[test]
    fn flood_wait_parsing() {
        let wait = |code, message: &str| {
            TdError::Api {
                code,
                message: message.into(),
            }
            .flood_wait_secs()
        };
        assert_eq!(wait(429, "Too Many Requests: retry after 42"), Some(42));
        assert_eq!(wait(420, "FLOOD_WAIT_60"), Some(60));
        assert_eq!(wait(400, "PHONE_NUMBER_INVALID"), None);
        // Digits at the end of some other message are no wait.
        assert_eq!(wait(400, "Can't retry after an upload of part 5"), None);
        assert_eq!(wait(400, "FILE_PART_7_MISSING FLOOD_WAIT 3"), None);
        assert_eq!(wait(429, "Too Many Requests: retry after "), None);
        assert_eq!(wait(429, "Too Many Requests: retry after +5"), None);
        assert_eq!(wait(429, "Too Many Requests: retry after 0"), None);
        assert_eq!(wait(420, "FLOOD_WAIT_5_SECONDS"), None);
        assert_eq!(TdError::ClientClosed.flood_wait_secs(), None);
    }

    #[test]
    fn error_conversion() {
        let v = serde_json::json!({"@type": "error", "code": 404, "message": "Not Found"});
        let err = into_result(v).unwrap_err();
        assert!(err.is_not_found());
    }

    /// Only TDLib's 404 means "not found": a caller that treats any other
    /// refusal as absence would hide the real error.
    #[test]
    fn only_a_404_is_not_found() {
        let refusal = |code| TdError::Api {
            code,
            message: "refused".into(),
        };
        assert!(refusal(404).is_not_found());
        assert!(!refusal(400).is_not_found());
        assert!(!refusal(406).is_not_found());
        assert!(!TdError::ClientClosed.is_not_found());
    }

    /// Every string a secret request holds, however deeply nested, is
    /// overwritten before the request is dropped; only the field names,
    /// which are compile-time constants, are left.
    #[test]
    fn every_string_in_a_secret_request_is_wiped() {
        let mut request = json!({
            "@type": "sendPaymentForm",
            "credentials": {
                "@type": "inputCredentialsNew",
                "data": "{\"number\":\"4242424242424242\"}",
                "allow_save": false,
            },
            "codes": ["123456", {"recovery": "hunter2"}],
            "order_info_id": 7,
        });
        zeroize_strings(&mut request);
        assert_eq!(
            request,
            json!({
                "@type": "",
                "credentials": {"@type": "", "data": "", "allow_save": false},
                "codes": ["", {"recovery": ""}],
                "order_info_id": 7,
            })
        );
    }

    /// A runtime with no receive thread, so nothing here reaches TDLib.
    fn detached_runtime() -> TdRuntime {
        TdRuntime {
            inner: Arc::new(RuntimeInner::new()),
            receive_thread: Mutex::new(None),
        }
    }

    fn waiting(runtime: &TdRuntime, extra: u64, client_id: i32) -> oneshot::Receiver<Value> {
        let (tx, rx) = oneshot::channel();
        runtime.inner.responses.lock().unwrap().insert(
            extra,
            Pending {
                client_id,
                reply: Reply::Awaited(tx),
            },
        );
        rx
    }

    /// Records every field of every event and span, as text.
    struct Recorded(Arc<Mutex<Vec<String>>>);

    struct Fields<'a>(&'a mut Vec<String>);

    impl tracing::field::Visit for Fields<'_> {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push(format!("{}={value:?}", field.name()));
        }
    }

    impl tracing::Subscriber for Recorded {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, attributes: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            attributes.record(&mut Fields(&mut self.0.lock().unwrap()));
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
            values.record(&mut Fields(&mut self.0.lock().unwrap()));
        }
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            event.record(&mut Fields(&mut self.0.lock().unwrap()));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// Only a request's `@type` is logged, never what it carries: a
    /// password, a phone number or a message text in a trace line is in the
    /// hands of anyone who runs with `RUST_LOG=trace`. Every path that logs
    /// is driven with a marker in its payload: a refused request of each
    /// kind, a request put on the wire, a detached request's error, a
    /// message nobody can route and an update for a client already gone.
    #[test]
    fn no_log_line_carries_what_a_request_or_an_answer_holds() {
        const MARKER: &str = "s3cr3t-payload-marker";
        let carrying = || json!({"@type": "checkAuthenticationPassword", "password": MARKER});
        let lines = Arc::new(Mutex::new(Vec::new()));
        let drive = || {
            let refusing = TdHandle::refusing();
            let executor = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a test executor");
            assert!(executor.block_on(refusing.send_raw(carrying())).is_err());
            assert!(executor.block_on(refusing.send_secret(carrying())).is_err());
            refusing.send_detached(carrying());

            let runtime = detached_runtime();
            let handle = TdHandle {
                client_id: 1,
                inner: Arc::clone(&runtime.inner),
            };
            let mut request = carrying();
            handle.dispatch(
                &mut request,
                Reply::Detached("checkAuthenticationPassword".into()),
                |_| {},
            );
            let extra = request["@extra"].as_u64().expect("stamped");
            deliver(
                &runtime.inner,
                json!({"@type": "error", "code": 400, "message": "PASSWORD_HASH_INVALID",
                       "@extra": extra, "@client_id": 1, "echo": MARKER}),
            );
            deliver(
                &runtime.inner,
                json!({"@type": "updateNewMessage", "message": {"text": MARKER}}),
            );
            deliver(
                &runtime.inner,
                json!({"@type": "updateNewMessage", "@client_id": 99, "message": {"text": MARKER}}),
            );
        };
        tracing::subscriber::with_default(Recorded(Arc::clone(&lines)), || {
            // Whether a log line reaches a subscriber is decided once per
            // line of code, for every thread: another test that first logs
            // the same line while this subscriber is being installed leaves
            // it skipped here. So every line is reached once, the decision
            // is taken again with this subscriber in place, and only the
            // second pass is read.
            drive();
            tracing::callsite::rebuild_interest_cache();
            lines.lock().unwrap().clear();
            drive();
        });
        let lines = lines.lock().unwrap();
        // Each path logged something, and named the request or object.
        let mentioning = |text: &str| lines.iter().filter(|line| line.contains(text)).count();
        assert!(mentioning("checkAuthenticationPassword") >= 5, "{lines:#?}");
        assert!(mentioning("PASSWORD_HASH_INVALID") >= 1, "{lines:#?}");
        assert!(mentioning("updateNewMessage") >= 1, "{lines:#?}");
        assert!(mentioning("client_id=99") >= 1, "{lines:#?}");
        let leaked: Vec<&String> = lines.iter().filter(|line| line.contains(MARKER)).collect();
        assert!(leaked.is_empty(), "{leaked:#?}");
    }

    #[test]
    fn messages_are_routed_by_what_they_carry() {
        assert_eq!(
            route(&json!({"@type": "ok", "@extra": 5, "@client_id": 1})),
            Route::Response(5)
        );
        assert_eq!(
            route(&json!({"@type": "updateOption", "@client_id": 3})),
            Route::Update(3)
        );
        // `as i32` once made client 2^32 + 1 into client 1.
        assert_eq!(
            route(&json!({"@type": "updateOption", "@client_id": 4_294_967_297_i64})),
            Route::Unroutable
        );
        assert_eq!(route(&json!({"@type": "updateOption"})), Route::Unroutable);
        // An answer to something this crate did not send is still an
        // answer, not an update for client 1.
        assert_eq!(
            route(&json!({"@type": "ok", "@extra": "elsewhere", "@client_id": 1})),
            Route::Unroutable
        );
    }

    #[test]
    fn an_answer_reaches_its_caller_without_the_extra() {
        let runtime = detached_runtime();
        let mut answer = waiting(&runtime, 9, 1);
        deliver(
            &runtime.inner,
            json!({"@type": "ok", "@extra": 9, "@client_id": 1}),
        );
        let value = answer.try_recv().expect("delivered");
        assert_eq!(value["@type"], "ok");
        assert!(value.get("@extra").is_none());
    }

    #[test]
    fn a_closing_client_takes_its_waiting_requests_with_it() {
        let runtime = detached_runtime();
        let (route_tx, mut updates) = mpsc::unbounded_channel();
        runtime.inner.sessions.lock().unwrap().insert(7, route_tx);
        let mut orphaned = waiting(&runtime, 1, 7);
        let mut unrelated = waiting(&runtime, 2, 8);

        deliver(
            &runtime.inner,
            json!({
                "@type": "updateAuthorizationState",
                "authorization_state": {"@type": "authorizationStateClosed"},
                "@client_id": 7,
            }),
        );

        // The final update still reaches the session, and is its last.
        let last = updates.try_recv().expect("the closed state is delivered");
        assert_eq!(last["@type"], "updateAuthorizationState");
        assert!(updates.try_recv().is_err());
        // The request it will never answer resolves now, not at shutdown.
        assert!(matches!(orphaned.try_recv(), Err(TryRecvError::Closed)));
        assert!(matches!(unrelated.try_recv(), Err(TryRecvError::Empty)));
    }

    /// Any other authorization state is an ordinary update: the client
    /// stays registered and keeps its waiting requests.
    #[test]
    fn only_the_closed_state_forgets_a_client() {
        let runtime = detached_runtime();
        let (route_tx, mut updates) = mpsc::unbounded_channel();
        runtime.inner.sessions.lock().unwrap().insert(7, route_tx);
        let mut waiting_request = waiting(&runtime, 1, 7);

        deliver(
            &runtime.inner,
            json!({
                "@type": "updateAuthorizationState",
                "authorization_state": {"@type": "authorizationStateReady"},
                "@client_id": 7,
            }),
        );
        deliver(
            &runtime.inner,
            json!({"@type": "updateOption", "name": "version", "@client_id": 7}),
        );

        assert_eq!(
            updates.try_recv().unwrap()["@type"],
            "updateAuthorizationState"
        );
        assert_eq!(updates.try_recv().unwrap()["@type"], "updateOption");
        assert!(matches!(
            waiting_request.try_recv(),
            Err(TryRecvError::Empty)
        ));
        assert!(runtime.inner.sessions.lock().unwrap().contains_key(&7));
    }

    #[test]
    fn unregistering_a_client_releases_its_waiting_requests() {
        let runtime = detached_runtime();
        let mut orphaned = waiting(&runtime, 1, 7);
        let mut unrelated = waiting(&runtime, 2, 8);

        runtime.unregister_client(7);

        assert!(matches!(orphaned.try_recv(), Err(TryRecvError::Closed)));
        assert!(matches!(unrelated.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn nothing_reaches_tdlib_once_shutdown_has_begun() {
        let runtime = detached_runtime();
        *runtime.inner.accepting.write().unwrap() = false;

        let (handle, mut updates) = runtime.create_client();
        assert_eq!(handle.client_id(), NO_CLIENT);
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected)
        ));

        let executor = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("test runtime");
        let plain = executor.block_on(handle.send_raw(json!({
            "@type": "getOption",
            "name": "version",
        })));
        assert!(matches!(plain, Err(TdError::ClientClosed)));
        let secret = executor.block_on(handle.send_secret(json!({
            "@type": "checkAuthenticationPassword",
            "password": "hunter2",
        })));
        assert!(matches!(secret, Err(TdError::ClientClosed)));
        handle.send_detached(json!({"@type": "setOption", "name": "x"}));

        assert!(runtime.inner.responses.lock().unwrap().is_empty());
        assert!(runtime.inner.sessions.lock().unwrap().is_empty());
    }

    #[test]
    fn a_secret_is_serialized_into_one_allocation_of_its_final_size() {
        let request = json!({
            "@type": "checkAuthenticationPassword",
            "password": "correct horse battery staple ".repeat(400),
            "@extra": 7,
        });
        let payload = secret_payload(&request);

        // No spare room means the buffer was never grown, so no earlier,
        // smaller copy of the password was freed along the way.
        assert_eq!(payload.capacity(), payload.len());
        let (terminator, json) = payload.split_last().expect("not empty");
        assert_eq!(*terminator, 0);
        assert!(!json.contains(&0));
        assert_eq!(serde_json::from_slice::<Value>(json).unwrap(), request);
    }
}
