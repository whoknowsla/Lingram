//! tdjson client runtime.
//!
//! One OS thread blocks on `td_receive` for every TDLib client in the process
//! (Unigram's proven model). Responses are correlated with the stock `@extra`
//! field; updates are routed to a per-client unbounded channel consumed by the
//! session reducer in `tg-core`.
//!
//! Security invariant: request payloads are never logged — they can contain
//! api_hash, phone numbers, and 2FA passwords. Only `@type` names are traced.

mod ffi;

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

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
}

impl TdError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, TdError::Api { code: 404, .. })
    }

    /// Parses the trailing integer of `FLOOD_WAIT_N` / `Too Many Requests: retry after N`.
    pub fn flood_wait_secs(&self) -> Option<u64> {
        let TdError::Api { message, .. } = self else {
            return None;
        };
        message
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse().ok())
            .filter(|_| message.contains("FLOOD_WAIT") || message.contains("retry after"))
    }
}

pub type TdResult<T> = Result<T, TdError>;

/// A typed TDLib function: serializes to the request JSON (including `@type`)
/// and declares its response type.
pub trait TdFunction: Serialize {
    type Output: DeserializeOwned;
}

struct RuntimeInner {
    next_extra: AtomicU64,
    stopping: AtomicBool,
    responses: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    sessions: Mutex<HashMap<i32, mpsc::UnboundedSender<Value>>>,
}

/// Process-global tdjson runtime owning the receive thread.
pub struct TdRuntime {
    inner: Arc<RuntimeInner>,
    receive_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static RUNTIME: OnceLock<TdRuntime> = OnceLock::new();

impl TdRuntime {
    /// Returns the global runtime, spawning the receive thread on first use.
    pub fn global() -> &'static TdRuntime {
        RUNTIME.get_or_init(|| {
            let inner = Arc::new(RuntimeInner {
                next_extra: AtomicU64::new(1),
                stopping: AtomicBool::new(false),
                responses: Mutex::new(HashMap::new()),
                sessions: Mutex::new(HashMap::new()),
            });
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
    pub fn create_client(&self) -> (TdHandle, mpsc::UnboundedReceiver<Value>) {
        let client_id = unsafe { ffi::td_create_client_id() };
        let (tx, rx) = mpsc::unbounded_channel();
        self.inner
            .sessions
            .lock()
            .expect("sessions lock poisoned")
            .insert(client_id, tx);
        (
            TdHandle {
                client_id,
                inner: Arc::clone(&self.inner),
            },
            rx,
        )
    }

    /// Drops the update route for a closed client. Pending responses for the
    /// client resolve as `ClientClosed` when their senders drop.
    pub fn unregister_client(&self, client_id: i32) {
        self.inner
            .sessions
            .lock()
            .expect("sessions lock poisoned")
            .remove(&client_id);
    }

    /// Stops the process-global receive loop and joins its OS thread.
    ///
    /// Every client should already have reached `authorizationStateClosed`.
    /// As a final safety net, any route which is still registered is sent a
    /// close request and given a bounded opportunity to report that state.
    /// Leaving this thread alive while C/C++ process destructors dismantle
    /// TDLib races those destructors against `td_receive` and TDLib's own
    /// scheduler teardown.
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

    /// Sends a raw JSON request and awaits the correlated response.
    /// The `@extra` field is managed here; callers must not set it.
    pub async fn send_raw(&self, request: Value) -> TdResult<Value> {
        let response = self.dispatch(request);
        into_result(response.await.map_err(|_| TdError::ClientClosed)?)
    }

    /// Hands a request to TDLib now and returns where its answer will land.
    fn dispatch(&self, mut request: Value) -> oneshot::Receiver<Value> {
        let extra = self.inner.next_extra.fetch_add(1, Ordering::Relaxed);
        let obj = request
            .as_object_mut()
            .expect("TDLib request must be a JSON object");
        obj.insert("@extra".into(), Value::from(extra));

        let (tx, rx) = oneshot::channel();
        self.inner
            .responses
            .lock()
            .expect("responses lock poisoned")
            .insert(extra, tx);

        tracing::trace!(
            request = request["@type"].as_str().unwrap_or("?"),
            extra,
            "td_send"
        );
        let payload = CString::new(serde_json::to_vec(&request).expect("serializable request"))
            .expect("TDLib JSON contains no NUL bytes");
        unsafe { ffi::td_send(self.client_id, payload.as_ptr()) };
        rx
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
    /// So: the buffer is `Zeroizing`, the terminator is appended to it rather
    /// than copied into a second allocation by `CString`, and the request is
    /// taken **by value** so every string inside it can be wiped before it
    /// drops. TDLib parses the payload during `td_send`, so it does not have
    /// to outlive the call.
    pub async fn send_secret(&self, mut request: Value) -> TdResult<Value> {
        let extra = self.inner.next_extra.fetch_add(1, Ordering::Relaxed);
        let obj = request
            .as_object_mut()
            .expect("TDLib request must be a JSON object");
        obj.insert("@extra".into(), Value::from(extra));

        let (tx, rx) = oneshot::channel();
        self.inner
            .responses
            .lock()
            .expect("responses lock poisoned")
            .insert(extra, tx);

        // Only the type, as everywhere else - never the payload.
        tracing::trace!(
            request = request["@type"].as_str().unwrap_or("?"),
            extra,
            "td_send (secret)"
        );
        let mut payload =
            Zeroizing::new(serde_json::to_vec(&request).expect("serializable request"));
        zeroize_strings(&mut request);
        drop(request);
        // `serde_json` escapes an embedded NUL as an escape sequence rather
        // than a raw byte, so these bytes contain none and the one pushed
        // here is the only terminator.
        payload.push(0);
        unsafe { ffi::td_send(self.client_id, payload.as_ptr().cast()) };
        drop(payload);

        let response = rx.await.map_err(|_| TdError::ClientClosed)?;
        into_result(response)
    }

    /// Typed send: serializes `f`, decodes the response as `F::Output`.
    pub async fn send<F: TdFunction>(&self, f: F) -> TdResult<F::Output> {
        let request = serde_json::to_value(&f).expect("serializable function");
        let response = self.send_raw(request).await?;
        serde_json::from_value(response).map_err(|e| TdError::Decode(e.to_string()))
    }

    /// Fire-and-forget send for functions whose response is irrelevant
    /// (e.g. `setOption` during bootstrap). Errors surface only in the log.
    ///
    /// The request reaches TDLib before this returns; only the wait for its
    /// answer is spawned. So detached requests keep their place in line with
    /// every send that follows them, which bootstrap relies on: its options
    /// must arrive before `setTdlibParameters`, yet cannot be awaited there.
    pub fn send_detached(&self, request: Value) {
        let ty = request["@type"].as_str().unwrap_or("?").to_owned();
        let response = self.dispatch(request);
        tokio::spawn(async move {
            let result = response
                .await
                .map_err(|_| TdError::ClientClosed)
                .and_then(into_result);
            if let Err(e) = result {
                tracing::warn!(request = %ty, error = %e, "detached TDLib request failed");
            }
        });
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
    let result = unsafe { ffi::td_execute(payload.as_ptr()) };
    if result.is_null() {
        return Err(TdError::Decode("td_execute returned null".into()));
    }
    let bytes = unsafe { CStr::from_ptr(result) }.to_bytes();
    let value: Value = serde_json::from_slice(bytes).map_err(|e| TdError::Decode(e.to_string()))?;
    into_result(value)
}

/// Configures TDLib file logging before any client exists (Unigram order).
/// The log itself never receives request payloads at verbosity <= 2.
pub fn init_logging(log_path: &str, verbosity: i32) {
    let _ = execute(&serde_json::json!({
        "@type": "setLogStream",
        "log_stream": {
            "@type": "logStreamFile",
            "path": log_path,
            "max_file_size": 8 * 1024 * 1024,
            // Keep the app's own stderr (tracing) separate from TDLib's log.
            "redirect_stderr": false,
        }
    }));
    let _ = execute(&serde_json::json!({
        "@type": "setLogVerbosityLevel",
        "new_verbosity_level": verbosity,
    }));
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
        let raw = unsafe { ffi::td_receive(0.5) };
        if raw.is_null() {
            continue;
        }
        // The returned pointer is valid only until the next td_receive call;
        // this is the sole thread calling it, and the parse below copies out
        // everything it keeps before the loop comes round again. Decoding
        // from the borrowed bytes avoids copying every update — including a
        // history page of a hundred messages — into an owned String first.
        let bytes = unsafe { CStr::from_ptr(raw) }.to_bytes();
        let value: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(error = %e, "undecodable td_receive payload");
                continue;
            }
        };

        if let Some(extra) = value["@extra"].as_u64() {
            let sender = inner
                .responses
                .lock()
                .expect("responses lock poisoned")
                .remove(&extra);
            if let Some(tx) = sender {
                let mut response = value;
                if let Some(object) = response.as_object_mut() {
                    object.remove("@extra");
                }
                let _ = tx.send(response);
            }
            continue;
        }

        let client_id = value["@client_id"].as_i64().unwrap_or(-1) as i32;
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
            // Deliver the final update first so Session::close can observe
            // it. Removing the route then lets the reducer finish and also
            // makes shutdown independent of a surviving Session handle.
            inner
                .sessions
                .lock()
                .expect("sessions lock poisoned")
                .remove(&client_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_wait_parsing() {
        let e = TdError::Api {
            code: 429,
            message: "Too Many Requests: retry after 42".into(),
        };
        assert_eq!(e.flood_wait_secs(), Some(42));
        let e = TdError::Api {
            code: 400,
            message: "PHONE_NUMBER_INVALID".into(),
        };
        assert_eq!(e.flood_wait_secs(), None);
    }

    #[test]
    fn error_conversion() {
        let v = serde_json::json!({"@type": "error", "code": 404, "message": "Not Found"});
        let err = into_result(v).unwrap_err();
        assert!(err.is_not_found());
    }
}
