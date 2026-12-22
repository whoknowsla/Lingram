//! What td-client's integration tests share. Each test file is its own
//! binary (the process-wide runtime never starts again after shutdown), so
//! this is compiled into each of them.

use std::sync::mpsc;
use std::time::Duration;

/// Far beyond the half-second `td_receive` timeout the join waits out.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Runs `work` on a helper thread and fails the test, rather than hanging
/// it, when `work` has not finished in time. A panic in `work` fails the
/// test as that panic, not as the closed channel it leaves behind.
pub fn within<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(PATIENCE) {
        Ok(value) => value,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("expected: {what}; instead: still running after {PATIENCE:?}")
        }
        // The sender is gone unsent only when `work` unwound.
        Err(mpsc::RecvTimeoutError::Disconnected) => match worker.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("expected: {what}; instead: no result"),
        },
    }
}
