//! Process-wide teardown, in a test binary of its own.
//!
//! `tg_core::shutdown` is irreversible: the runtime it joins is never built
//! again, and every later `tg_core::runtime()` hands out the handle of a
//! runtime that is gone. Cargo runs the tests of one binary in parallel, so
//! a second test here that used the runtime — or TDLib — would race this
//! one and fail at random. **Keep this file to this one test.**

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// How long any one wait here may take before it is a failure rather than
/// a hang that stalls CI.
const WAIT: Duration = Duration::from_secs(30);

/// Polls a future to completion on this thread, without a runtime: what is
/// being awaited is a task handle of a runtime that may no longer exist.
/// Bounded like every other wait in this test — nothing is left that is
/// sure to wake this thread if that handle never completes — so `None`
/// means the future was still pending at the deadline.
fn block_on<F: std::future::Future>(future: F, within: Duration) -> Option<F::Output> {
    use std::task::{Context, Poll, Wake, Waker};

    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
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
    // teardown ends it. It says when a worker has started it, so what is
    // torn down below is a task a worker is running, not one still queued.
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DroppedWith(Arc::clone(&dropped));
    let (started_tx, started_rx) = mpsc::channel();
    tg_core::runtime().spawn(async move {
        let _guard = guard;
        let _ = started_tx.send(());
        std::future::pending::<()>().await;
    });
    started_rx
        .recv_timeout(WAIT)
        .expect("no worker ever ran the pending task");

    // Bounded, so a teardown that hangs fails here instead of stalling CI.
    // The thread is left running on purpose when it does: it is stuck
    // inside the teardown, and there is nothing to join it into.
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        tg_core::shutdown();
        let _ = done_tx.send(());
    });
    if done_rx.recv_timeout(WAIT).is_err() {
        panic!(
            "tg_core::shutdown did not return within {WAIT:?}; the pending task {}",
            if dropped.load(Ordering::SeqCst) {
                "had been dropped, so the hang is after the workers stopped"
            } else {
                "was still alive, so the workers never stopped"
            }
        );
    }

    assert!(
        dropped.load(Ordering::SeqCst),
        "an outstanding task outlived the shutdown: the workers were not joined"
    );
    // The runtime is gone for good, not quietly made again: work handed to
    // it now is cancelled rather than run.
    let after = tg_core::runtime().spawn(async {});
    let refused = block_on(after, WAIT)
        .expect("a task handed to the runtime after shutdown never completed")
        .expect_err("a task ran after shutdown");
    assert!(refused.is_cancelled(), "{refused}");
}
