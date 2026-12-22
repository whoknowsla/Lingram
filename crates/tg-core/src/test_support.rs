//! Helpers shared by the tests of this crate and of the crates above it.
//! Compiled only for tests, or with the `test-support` feature, which only
//! dev-dependencies enable: no build of the client contains them.

use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

/// Polls `future` on this thread, without a runtime, until it finishes or
/// `within` has passed: `None` means it was still pending at the deadline.
///
/// Deliberately not a Tokio runtime. A plain thread is what
/// `glib::spawn_future_local` is, and what every caller on the GTK main
/// thread hands tg-core's futures to; and a test of process teardown may be
/// awaiting a task of a runtime that no longer exists. Bounded like every
/// wait in a test, so a lost wake-up fails the test instead of hanging it.
pub fn block_on<F: Future>(future: F, within: Duration) -> Option<F::Output> {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let deadline = Instant::now() + within;
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return Some(value);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        std::thread::park_timeout(left);
    }
}
