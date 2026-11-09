//! Restartable timers.
//!
//! Several surfaces here wait for typing to stop before they act: a search
//! that ran per keystroke would fire a request for every prefix, and a read
//! marker or draft written per scroll or per character would do the same to
//! the server. Each of them holds the pending timer so the next keystroke can
//! cancel it, and each of them has to clear that field when the timer fires —
//! a stale id left there is later removed as if it were still pending.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;

/// Restarts `owner`'s debounce timer: anything still pending is cancelled,
/// and `run` fires after `delay` unless another call restarts it first.
///
/// `timer` names the field the pending id lives in, which is cleared before
/// `run` is called. The owner is held weakly, so once it is dropped the timer
/// still fires but does nothing — dropping a `glib::SourceId` does not
/// remove its source. Until then `run`, and whatever it captures, stays
/// alive; an owner that needs that released promptly removes the pending
/// source itself when it closes.
pub fn debounce<T: 'static>(
    owner: &Rc<T>,
    timer: fn(&T) -> &RefCell<Option<glib::SourceId>>,
    delay: Duration,
    run: impl FnOnce(&Rc<T>) + 'static,
) {
    // Taken into a local first, so the field is not borrowed while the
    // source goes: removing it drops the closure it held and everything that
    // captured, and none of that may find the field still borrowed.
    let pending = timer(owner).borrow_mut().take();
    if let Some(pending) = pending {
        pending.remove();
    }
    let weak = Rc::downgrade(owner);
    let id = glib::timeout_add_local_once(delay, move || {
        let Some(owner) = weak.upgrade() else {
            return;
        };
        timer(&owner).borrow_mut().take();
        run(&owner);
    });
    *timer(owner).borrow_mut() = Some(id);
}
