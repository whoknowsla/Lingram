//! Serialises the tests that take a process-global runtime resource.
//!
//! The Rust test harness runs every test in one process, on threads of its own,
//! and two of the things these tests reach for are single per process:
//!
//! * **The default `MainContext`.** GLib allows one owner at a time, so
//!   `gtk::init` and any measurement that runs the real main loop cannot
//!   overlap.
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
//! resources takes this lock first.
//!
//! Deliberately not a change to the library: the application has one main loop
//! on one thread and loads each media library once. This is a property of the
//! harness.

/// Blocks until this thread may take the process-global runtime resources.
///
/// A poisoned lock is adopted rather than propagated: one test that panicked
/// while holding it must not turn every later one into a failure of its own.
pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
