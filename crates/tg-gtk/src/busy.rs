//! "Am I in a call" as one fact.
//!
//! Both call coordinators publish it and the shell consumes it without
//! caring which kind of call is running, so the latch and its listeners live
//! here rather than once per coordinator.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Listener = Rc<dyn Fn(bool)>;

/// A boolean that reports its own transitions.
#[derive(Default)]
pub struct BusyBroadcast {
    busy: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
}

impl BusyBroadcast {
    /// Registers a listener and runs it once with `current`, so a listener
    /// has a single code path for "apply the call state" and a control built
    /// while a call is already running starts out correct.
    ///
    /// A listener stays for as long as the broadcast does — there is no
    /// disconnecting one — so it must hold what it updates weakly
    /// (`Rc::downgrade`, `glib::WeakRef`) and do nothing once that is gone.
    /// Today each coordinator has one, the shell's, connected once per
    /// account surface.
    pub fn connect(&self, current: bool, listener: impl Fn(bool) + 'static) {
        let listener: Listener = Rc::new(listener);
        listener(current);
        self.listeners.borrow_mut().push(listener);
    }

    /// Fires the listeners when — and only when — the state actually changed.
    pub fn set(&self, busy: bool) {
        if self.busy.replace(busy) == busy {
            return;
        }
        // Clone before calling out: a listener rebuilds the conversation
        // header, which reads the coordinator back.
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            // A listener can move the latch again, and that nested `set` has
            // already told every listener the newer value. Carrying on with
            // this one would leave the rest showing a state that is over,
            // with no later change to correct them.
            if self.busy.get() != busy {
                return;
            }
            listener(busy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The second listener ends the call the first one heard start. Every
    /// listener's last word must be the state the latch is actually in.
    #[test]
    fn a_listener_that_moves_the_latch_leaves_nobody_behind() {
        let broadcast = Rc::new(BusyBroadcast::default());
        let heard: Rc<RefCell<Vec<(usize, bool)>>> = Rc::default();
        for index in 0..3 {
            let heard = Rc::clone(&heard);
            let weak = Rc::downgrade(&broadcast);
            broadcast.connect(false, move |busy| {
                heard.borrow_mut().push((index, busy));
                if index == 1 && busy {
                    if let Some(broadcast) = weak.upgrade() {
                        broadcast.set(false);
                    }
                }
            });
        }
        heard.borrow_mut().clear();

        broadcast.set(true);

        for index in 0..3 {
            let last = heard
                .borrow()
                .iter()
                .rev()
                .find(|(who, _)| *who == index)
                .map(|(_, busy)| *busy);
            assert_eq!(
                last,
                Some(false),
                "listener {index} heard {:?}",
                heard.borrow()
            );
        }
    }
}
