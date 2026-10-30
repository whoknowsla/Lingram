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
    #[cfg(target_os = "linux")]
    assert!(
        !thread_names().iter().any(|name| name == "td-receive"),
        "the receive thread outlived shutdown"
    );

    // A second call has nothing left to join.
    within("a second shutdown_global returns", || {
        TdRuntime::shutdown_global()
    });

    // Nothing reaches TDLib any more, and a request fails at once instead
    // of waiting for an answer no thread is left to read.
    let outcome = within("a request after shutdown fails", || {
        let (handle, _updates) = TdRuntime::global().create_client();
        tokio::runtime::Builder::new_current_thread()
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
/// it, when `work` has not finished in time.
fn within<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(PATIENCE)
        .unwrap_or_else(|error| panic!("expected: {what}; instead: {error}"))
}

#[cfg(target_os = "linux")]
fn thread_names() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .expect("/proc/self/task")
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|name| name.trim_end().to_owned())
        .collect()
}
