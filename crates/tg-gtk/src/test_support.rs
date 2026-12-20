//! Helpers shared by tg-gtk's tests.

use std::time::{Duration, Instant};

/// Runs `context` until `done` holds or `limit` passes, and says whether
/// `done` held. Between turns with nothing to dispatch it sleeps a
/// millisecond rather than spinning, so a test that waits does not take a
/// core from the work it waits for.
pub(crate) fn pump_until(
    context: &glib::MainContext,
    limit: Duration,
    mut done: impl FnMut() -> bool,
) -> bool {
    let end = Instant::now() + limit;
    loop {
        while context.iteration(false) {}
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs `body` with a new main context acquired and made this thread's
/// default, for code under test that attaches its sources to the thread
/// default and must not depend on the process-default context (which
/// `gtk::init` takes for good on the display-test thread).
pub(crate) fn with_private_context<R>(body: impl FnOnce(&glib::MainContext) -> R) -> R {
    let context = glib::MainContext::new();
    let _owner = context.acquire().expect("a new main context is free");
    context
        .with_thread_default(|| body(&context))
        .expect("a new main context can be made the thread default")
}
