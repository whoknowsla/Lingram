//! Process-wide teardown, in a test binary of its own.
//!
//! `tg_core::shutdown` is irreversible: the runtime it joins is never built
//! again, and every later `tg_core::runtime()` hands out the handle of a
//! runtime that is gone. Cargo runs the tests of one binary in parallel, so
//! a second test here that used the runtime — or TDLib — would race this
//! one and fail at random. **Keep this file to this one test.**

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Polls a future to completion on this thread, without a runtime: what is
/// being awaited is a task handle of a runtime that may no longer exist.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};

    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Sets its flag when the task holding it is dropped — which `Runtime::drop`
/// does for every task still outstanding before it joins the workers.
struct DroppedWith(Arc<AtomicBool>);

impl Drop for DroppedWith {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn process_global_async_workers_can_be_joined() {
    let task = tg_core::runtime().spawn(async { 42 });
    assert_eq!(tg_core::runtime().block_on(task).expect("worker task"), 42);

    // A task that would never finish by itself: only the runtime's own
    // teardown ends it.
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DroppedWith(Arc::clone(&dropped));
    tg_core::runtime().spawn(async move {
        let _guard = guard;
        std::future::pending::<()>().await;
    });

    // Bounded, so a teardown that hangs fails here instead of stalling CI.
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        tg_core::shutdown();
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("tg_core::shutdown did not return");

    assert!(
        dropped.load(Ordering::SeqCst),
        "an outstanding task outlived the shutdown: the workers were not joined"
    );
    // The runtime is gone for good, not quietly made again: work handed to
    // it now is cancelled rather than run.
    let after = tg_core::runtime().spawn(async {});
    let refused = block_on(after).expect_err("a task ran after shutdown");
    assert!(refused.is_cancelled(), "{refused}");
}
