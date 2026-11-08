//! Process-wide teardown of a runtime nothing had started, in a test binary
//! of its own: `tg_core::shutdown` is irreversible, so it cannot share a
//! binary with anything else that uses the runtime (see `shutdown.rs`).

/// A process that shuts down before anything used the runtime — no account,
/// say — is shut down for good all the same. Returning early once left the
/// next `tg_core::runtime()` to start a live runtime that nobody would ever
/// stop or join.
#[test]
fn a_runtime_never_started_is_not_started_after_shutdown() {
    tg_core::shutdown();

    let after = tg_core::runtime().spawn(async {});
    // Awaited elsewhere: the runtime it was handed to is the one that must
    // not be running.
    let outcome = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("test runtime")
        .block_on(after);
    let refused = outcome.expect_err("a task ran after shutdown");
    assert!(refused.is_cancelled(), "{refused}");
}
