//! What every callback a C library makes into this process shares.
//!
//! NTgCalls calls back from its media threads with what a remote peer sent,
//! and libmpv from its render thread. A Rust panic cannot unwind into C or
//! C++: since Rust 1.81 it aborts the whole process at the `extern "C"` frame
//! instead of being undefined behaviour. That is safe, and it is still a way
//! for one malformed event to end the application in the middle of a call,
//! with the screen reader left saying nothing about why. So every such
//! callback runs its body through [`guard`].

/// Runs the body of an `extern "C"` callback, catching a panic at the
/// boundary: the event is dropped, the C side gets `fallback`, and the panic
/// is logged with its message.
///
/// Unwind safety is asserted rather than proven by the type system. What the
/// callbacks reach is channels, atomics and one mutex whose poisoning they
/// tolerate — nothing a half-finished body can leave in a state the next
/// call would misread.
pub(crate) fn guard<T>(callback: &'static str, fallback: T, body: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(payload) => {
            tracing::error!(
                callback,
                panic = panic_message(payload.as_ref()),
                "a native callback panicked; its event was dropped"
            );
            // The payload is an arbitrary value, and its `Drop` may panic in
            // turn — which would unwind out of this frame into C after all.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(payload)));
            fallback
        }
    }
}

/// What a panic said: `panic!` with a literal carries a `&str`, with
/// formatting a `String`; anything else was raised with a value of its own.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message")
}

/// The dynamic loader's last error, or `no_detail` when `dlerror` has none
/// to give. The text reaches the user — a missing library is announced — so
/// each caller supplies its own wording for the empty case.
///
/// # Safety
/// `dlerror` clears its error on read, so callers must not interleave.
pub(crate) unsafe fn dl_error(no_detail: &str) -> String {
    let error = libc::dlerror();
    if error.is_null() {
        no_detail.to_owned()
    } else {
        std::ffi::CStr::from_ptr(error)
            .to_string_lossy()
            .into_owned()
    }
}

/// One symbol of a library opened with `dlopen`, as a function pointer.
///
/// `name` is one C string, NUL included (`b"mpv_create\0"`). That is
/// checked rather than trusted: handed to `dlsym` without its NUL, it would
/// be read past the end of the slice. A name that is not one C string is a
/// mistake in this program, and resolves nothing.
///
/// # Safety
/// `handle` must be a live `dlopen` handle and `T` the symbol's real
/// signature; calling a mistyped one is undefined behaviour.
pub(crate) unsafe fn symbol<T: Copy>(
    handle: *mut std::ffi::c_void,
    name: &[u8],
    no_detail: &str,
) -> Result<T, String> {
    // `transmute_copy` reads `size_of::<T>()` bytes out of an 8-byte local
    // and, unlike `transmute`, checks no sizes. Every `T` instantiated today
    // is a bare `extern "C"` fn pointer, so this holds; a future wider one
    // would otherwise read past the end of `pointer` silently.
    const {
        assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut std::ffi::c_void>());
    }
    let Ok(name) = std::ffi::CStr::from_bytes_with_nul(name) else {
        return Err(format!(
            "{} is not a C string",
            String::from_utf8_lossy(name)
        ));
    };
    libc::dlerror();
    let pointer = libc::dlsym(handle, name.as_ptr());
    if pointer.is_null() {
        return Err(dl_error(no_detail));
    }
    Ok(std::mem::transmute_copy(&pointer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callback_that_returns_answers_its_own_value() {
        assert_eq!(guard("test", 0, || 7), 7);
    }

    #[test]
    fn a_callback_that_panics_answers_the_fallback_instead_of_unwinding() {
        assert_eq!(guard("test", -1, || panic!("malformed event")), -1);
    }

    /// The message is what reaches the log, whichever way the panic was
    /// raised.
    #[test]
    fn a_panic_is_logged_with_what_it_said() {
        let literal: Box<dyn std::any::Any + Send> = Box::new("malformed event");
        assert_eq!(panic_message(literal.as_ref()), "malformed event");
        let formatted: Box<dyn std::any::Any + Send> = Box::new(format!("frame {}", 3));
        assert_eq!(panic_message(formatted.as_ref()), "frame 3");
        let other: Box<dyn std::any::Any + Send> = Box::new(7_u32);
        assert_eq!(panic_message(other.as_ref()), "a panic without a message");
    }

    /// A payload whose own drop panics must not unwind out of the guard,
    /// which is the frame standing between the panic and C.
    #[test]
    fn a_payload_that_panics_on_drop_stays_inside_the_guard() {
        struct Grenade;
        impl Drop for Grenade {
            fn drop(&mut self) {
                panic!("dropped");
            }
        }
        let answer = guard("test", 0, || -> i32 { std::panic::panic_any(Grenade) });
        assert_eq!(answer, 0);
    }

    /// A name without its NUL would send `dlsym` past the end of the slice;
    /// it is refused before `dlsym` is reached.
    #[test]
    fn a_symbol_name_without_its_nul_is_refused() {
        let result = unsafe { symbol::<extern "C" fn()>(std::ptr::null_mut(), b"dlsym", "") };
        assert!(result.is_err());
    }
}
