//! Serialises the tests that take a process-global runtime resource, and
//! runs the ones that need GTK on the one thread GTK belongs to.
//!
//! The Rust test harness runs every test in one process, on a thread of its
//! own — one per test, even with `--test-threads=1` — and two of the things
//! these tests reach for are single per process:
//!
//! * **GTK and the default `MainContext`.** gtk-rs records the thread that
//!   first calls `gtk::init` and panics ("Attempted to initialize GTK from two
//!   different threads") when any other thread calls it, and `gtk::init`
//!   acquires the default main context for good. Serialising the tests is not
//!   enough for that: the second display test, on a thread of its own, would
//!   fail whether or not the first had finished. [`with_gtk`] runs every
//!   display test's body on one long-lived thread instead.
//! * **The dynamically loaded media libraries.** `measure_libmpv_binding_cost`
//!   really unloads libmpv to time the reload, which fails any player another
//!   test is holding open at that moment; and NTgCalls is a 114 MB object that
//!   carries its own GLib statically and is opened with `RTLD_DEEPBIND`, so
//!   opening it repeatedly while libmpv is starting a player breaks the player.
//!   Each is one library per process, however many tests want one.
//!
//! Overlapping either pair fails whichever test loses the race, with nothing
//! wrong in the code under test — and because it is a race, the failure moves
//! between tests and reads like flakiness. Every test that takes one of these
//! resources takes [`lock`] first ([`with_gtk`] takes it itself).
//!
//! Deliberately not a change to the library: the application has one main loop
//! on one thread and loads each media library once. This is a property of the
//! harness.

use std::sync::mpsc;
use std::sync::OnceLock;

/// Blocks until this thread may take the process-global runtime resources.
///
/// A poisoned lock is adopted rather than propagated: one test that panicked
/// while holding it must not turn every later one into a failure of its own.
pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type Job = Box<dyn FnOnce() + Send>;

/// Runs a display test's `body` on the process's one GTK thread, with GTK
/// initialised there and [`lock`] held, and hands back what it returns.
///
/// A panic in `body` — a failed assertion — is caught on the GTK thread, so
/// that thread lives on for the next test, and resumed here, so the test
/// still fails with its own message.
pub(crate) fn with_gtk<R: Send + 'static>(body: impl FnOnce() -> R + Send + 'static) -> R {
    static GTK_THREAD: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let _globals = lock();
    let jobs = GTK_THREAD.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("gtk-tests".to_owned())
            .spawn(move || {
                for job in jobs {
                    job();
                }
            })
            .expect("the GTK test thread starts");
        sender
    });
    let (answer, outcome) = mpsc::sync_channel(1);
    jobs.send(Box::new(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            gtk::init().expect("GTK display");
            body()
        }));
        // The test thread is waiting for this; it can only be gone if it was
        // killed, and then nobody is left to tell.
        let _ = answer.send(result);
    }))
    .expect("the GTK test thread is running");
    match outcome.recv().expect("the GTK test thread answers") {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
