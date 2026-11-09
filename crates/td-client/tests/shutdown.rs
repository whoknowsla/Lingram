//! The process-global runtime's end. This must stay the only test in its
//! binary: `RUNTIME` is a process-wide `OnceLock` that never starts again,
//! so any other test here would find it already shut down.

use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;
use td_client::{TdError, TdRuntime};

/// Far beyond the half-second `td_receive` timeout the join waits out.
const PATIENCE: Duration = Duration::from_secs(30);

#[test]
fn process_global_receive_thread_can_be_joined() {
    TdRuntime::global();
    within("shutdown_global joins the receive thread", || {
        TdRuntime::shutdown_global()
    });
    // The join returns once the thread has stopped running, which can be a
    // moment before the kernel stops listing it; a thread that was never
    // joined keeps running, and is still listed when the wait runs out.
    #[cfg(target_os = "linux")]
    {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while thread_names().is_none_or(|names| names.iter().any(|name| name == "td-receive")) {
            assert!(
                std::time::Instant::now() < deadline,
                "the receive thread outlived shutdown"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // A second call has nothing left to join.
    within("a second shutdown_global returns", || {
        TdRuntime::shutdown_global()
    });

    // Nothing reaches TDLib any more, and a request fails at once instead
    // of waiting for an answer no thread is left to read.
    let outcome = within("a request after shutdown fails", || {
        let (handle, _updates) = TdRuntime::global().create_client();
        // With the drivers the application's runtime has, so that what is
        // asserted is the refusal and never a missing timer or reactor.
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
            .block_on(handle.send_raw(json!({"@type": "getOption", "name": "version"})))
    });
    assert!(
        matches!(outcome, Err(TdError::ClientClosed)),
        "expected ClientClosed, got {outcome:?}"
    );
}

/// Runs `work` on a helper thread and fails the test, rather than hanging
/// it, when `work` has not finished in time. A panic in `work` fails the
/// test as that panic, not as the closed channel it leaves behind.
fn within<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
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

/// The names of this process's threads, or `None` while one of them cannot
/// be read — usually a thread that ended between the listing and the read.
/// A thread whose name is unknown might be the one looked for, so it never
/// counts as absent.
#[cfg(target_os = "linux")]
fn thread_names() -> Option<Vec<String>> {
    std::fs::read_dir("/proc/self/task")
        .expect("/proc/self/task")
        .map(|task| {
            let name = std::fs::read_to_string(task.ok()?.path().join("comm")).ok()?;
            Some(name.trim_end().to_owned())
        })
        .collect()
}
