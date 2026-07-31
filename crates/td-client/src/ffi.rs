//! Raw bindings to the stock tdjson C API.
//!
//! Stock semantics only: `td_send(client_id, request)` with correlation via the
//! `@extra` JSON field. Unigram's out-of-band request id comes from a modified
//! tdjson and must not be reproduced (subsystem-tdlib-lifecycle.md).

use std::ffi::{c_char, c_double, c_int};

extern "C" {
    pub fn td_create_client_id() -> c_int;
    pub fn td_send(client_id: c_int, request: *const c_char);
    pub fn td_receive(timeout: c_double) -> *const c_char;
    pub fn td_execute(request: *const c_char) -> *const c_char;
}
