//! Raw bindings to the stock tdjson C API.
//!
//! Stock semantics only: `td_send(client_id, request)` with correlation via the
//! `@extra` JSON field. Unigram's out-of-band request id comes from a modified
//! tdjson and must not be reproduced (subsystem-tdlib-lifecycle.md).
//!
//! The contracts below are `td/telegram/td_json_client.h`'s; the crate root
//! is the only caller and wraps each of them. Linking is `build.rs`'s.

use std::ffi::{c_char, c_double, c_int};

// `unsafe`: these signatures are asserted, not checked, against the header.
unsafe extern "C" {
    /// Reserves the identifier of a new TDLib instance. The instance itself
    /// starts with the first request sent to it.
    pub(crate) fn td_create_client_id() -> c_int;

    /// Hands `request` to the client `client_id`. Callable from any thread.
    ///
    /// # Safety
    ///
    /// `request` is a non-null, NUL-terminated UTF-8 JSON object that stays
    /// valid for the whole call; TDLib has parsed it by the time this
    /// returns. `client_id` came from [`td_create_client_id`].
    pub(crate) fn td_send(client_id: c_int, request: *const c_char);

    /// Waits up to `timeout` seconds for the next update or response of any
    /// client in the process; null if none arrived.
    ///
    /// # Safety
    ///
    /// Must not be called from two threads at once (the header's own rule).
    /// Nothing here enforces that: it holds because the crate's one receive
    /// thread is the only caller, and a second call site would break it.
    ///
    /// The result belongs to TDLib and is freed by the next `td_receive` or
    /// `td_execute` *on the same thread*, so it is copied out before either
    /// is called again, and never freed.
    pub(crate) fn td_receive(timeout: c_double) -> *const c_char;

    /// Runs a request documented "Can be called synchronously" on the
    /// calling thread.
    ///
    /// # Safety
    ///
    /// `request` as for [`td_send`]. The result follows the rules of
    /// [`td_receive`]'s: TDLib's, valid until the next `td_receive` or
    /// `td_execute` on this thread, never freed by the caller.
    pub(crate) fn td_execute(request: *const c_char) -> *const c_char;
}
