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
/// is logged.
///
/// Unwind safety is asserted rather than proven by the type system. What the
/// callbacks reach is channels, atomics and one mutex whose poisoning they
/// tolerate — nothing a half-finished body can leave in a state the next
/// call would misread.
pub(crate) fn guard<T>(callback: &'static str, fallback: T, body: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(_) => {
            tracing::error!(
                callback,
                "a native callback panicked; its event was dropped"
            );
            fallback
        }
    }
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
}
