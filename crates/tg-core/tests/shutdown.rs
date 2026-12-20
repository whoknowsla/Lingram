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

/// How long any one wait here may take before it is a failure rather than
/// a hang that stalls CI.
const WAIT: Duration = Duration::from_secs(30);

/// What is awaited here is a task handle of a runtime that may no longer
/// exist, so it is polled on this thread, bounded: `None` means it was
/// still pending at the deadline.
use tg_core::test_support::block_on;

/// Sets its flag when the task holding it is dropped — which `Runtime::drop`
/// does for every task still outstanding before it joins the workers — and
/// records whether TDLib's runtime had stopped by then.
struct DroppedWith {
    dropped: Arc<AtomicBool>,
    tdlib_stopped_first: Arc<AtomicBool>,
}

impl Drop for DroppedWith {
    fn drop(&mut self) {
        // A runtime that has stopped hands out no client: the update
        // channel is closed at once. One still running opens a route that
        // simply has nothing on it yet.
        let (_, mut updates) = td_client::TdRuntime::global().create_client();
        let stopped = matches!(
            updates.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
        );
        self.tdlib_stopped_first.store(stopped, Ordering::SeqCst);
        self.dropped.store(true, Ordering::SeqCst);
    }
}

#[test]
fn process_global_async_workers_can_be_joined() {
    // Both process-wide runtimes exist, as in the application, so the order
    // they are stopped in can be seen (invariant 32).
    let _ = td_client::TdRuntime::global();
    let task = tg_core::runtime().spawn(async { 42 });
    assert_eq!(tg_core::runtime().block_on(task).expect("worker task"), 42);

    // A task that would never finish by itself: only the runtime's own
    // teardown ends it. It says when a worker has started it, so what is
    // torn down below is a task a worker is running, not one still queued.
    let dropped = Arc::new(AtomicBool::new(false));
    let tdlib_stopped_first = Arc::new(AtomicBool::new(false));
    let guard = DroppedWith {
        dropped: Arc::clone(&dropped),
        tdlib_stopped_first: Arc::clone(&tdlib_stopped_first),
    };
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
    // TDLib first, then the workers: a task torn down with the runtime must
    // find no TDLib to start a client on.
    assert!(
        tdlib_stopped_first.load(Ordering::SeqCst),
        "the async workers stopped while TDLib still took new clients"
    );
    // The runtime is gone for good, not quietly made again: work handed to
    // it now is cancelled rather than run.
    let after = tg_core::runtime().spawn(async {});
    let refused = block_on(after, WAIT)
        .expect("a task handed to the runtime after shutdown never completed")
        .expect_err("a task ran after shutdown");
    assert!(refused.is_cancelled(), "{refused}");
}
