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
            // Both steps below run code this frame does not control, and a
            // panic in either would unwind out of it into C after all: the
            // subscriber's own formatting and writing, and the payload's
            // `Drop` — an arbitrary value's. Each is caught. What a second
            // panic leaves behind is forgotten rather than dropped, because
            // dropping it could panic once more.
            let logged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tracing::error!(
                    callback,
                    panic = panic_message(payload.as_ref()),
                    "a native callback panicked; its event was dropped"
                );
            }));
            let dropped =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(payload)));
            for second in [logged.err(), dropped.err()].into_iter().flatten() {
                std::mem::forget(second);
            }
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
/// mistake in this program, and resolves nothing. Neither does a null
/// `handle`: glibc reads it as `RTLD_DEFAULT` and would answer with whichever
/// already-loaded library happens to export the name.
///
/// # Safety
/// `handle` must be a live `dlopen` handle, and `T` must be a bare
/// `extern "C"` function pointer type (`unsafe extern "C" fn(..) -> ..`)
/// with the symbol's real signature. Nothing else is acceptable even when
/// it is pointer-sized: the address `dlsym` returns is written into `T` as
/// it stands, which a reference, `NonNull`, integer or data pointer type
/// does not describe, and calling a mistyped function pointer is undefined
/// behaviour. Turning `dlsym`'s data pointer into a function pointer is
/// itself guaranteed by POSIX, not by C or Rust; Linux is what this runs on.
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
    if handle.is_null() {
        return Err(format!(
            "{} was looked up without a library",
            name.to_string_lossy()
        ));
    }
    // SAFETY: `handle` is a live `dlopen` handle (the caller's contract;
    // null was refused above) and `name` a NUL-terminated string that lives
    // across the call. `dlerror`'s state is per thread, so clearing it,
    // calling `dlsym` and reading the error back on this one thread, with no
    // other `dl*` call in between, reads this lookup's error and no other;
    // `dl_error` copies the text out before anything could replace it.
    libc::dlerror();
    let pointer = libc::dlsym(handle, name.as_ptr());
    if pointer.is_null() {
        return Err(dl_error(no_detail));
    }
    // SAFETY: the sizes agree (asserted above), the address is non-null, and
    // `T` is the symbol's function pointer type (the caller's contract).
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

    /// A subscriber that panics while logging the first panic must not let
    /// that second panic unwind out of the guard either.
    #[test]
    fn a_panic_while_logging_stays_inside_the_guard() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        struct Failing(Arc<AtomicUsize>);
        impl tracing::Subscriber for Failing {
            fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
                true
            }
            fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
                tracing::span::Id::from_u64(1)
            }
            fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
            fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
            fn event(&self, _: &tracing::Event<'_>) {
                self.0.fetch_add(1, Ordering::SeqCst);
                panic!("the subscriber failed");
            }
            fn enter(&self, _: &tracing::span::Id) {}
            fn exit(&self, _: &tracing::span::Id) {}
        }
        let reached = Arc::new(AtomicUsize::new(0));
        let answer = tracing::subscriber::with_default(Failing(Arc::clone(&reached)), || {
            // The tests beside this one reach the same log line with no
            // subscriber, and one that does so while this subscriber is
            // being installed leaves the line skipped for it. Reaching the
            // line once and deciding again with this subscriber in place
            // makes the second call the one under test.
            guard("test", 0, || -> i32 { panic!("malformed event") });
            tracing::callsite::rebuild_interest_cache();
            reached.store(0, Ordering::SeqCst);
            guard("test", 0, || -> i32 { panic!("malformed event") })
        });
        assert_eq!(answer, 0);
        assert_eq!(
            reached.load(Ordering::SeqCst),
            1,
            "the subscriber logged the panic"
        );
    }

    /// A name without its NUL would send `dlsym` past the end of the slice;
    /// it is refused before anything else is looked at. The null handle is
    /// refused too, so neither order of the two checks reaches `dlsym`; the
    /// message says which one answered.
    #[test]
    fn a_symbol_name_without_its_nul_is_refused() {
        let result = unsafe { symbol::<extern "C" fn()>(std::ptr::null_mut(), b"dlsym", "") };
        assert_eq!(result.err().as_deref(), Some("dlsym is not a C string"));
    }

    /// A null handle is `RTLD_DEFAULT` to glibc, which would resolve the name
    /// in whatever is already loaded; it is refused instead.
    #[test]
    fn a_symbol_without_a_library_is_refused() {
        let result = unsafe { symbol::<extern "C" fn()>(std::ptr::null_mut(), b"dlsym\0", "") };
        assert_eq!(
            result.err().as_deref(),
            Some("dlsym was looked up without a library")
        );
    }
}
