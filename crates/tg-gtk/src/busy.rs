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
    /// Counts transitions, so a dispatch can tell that a newer one has run
    /// inside it — including one that has come back to the same value, which
    /// the value alone cannot show.
    generation: Cell<u64>,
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
        // Registered before its first run, so a transition that run causes
        // reaches it as well, instead of leaving it on the state it was
        // started with.
        self.listeners.borrow_mut().push(Rc::clone(&listener));
        listener(current);
    }

    /// Fires the listeners when — and only when — the state actually changed.
    pub fn set(&self, busy: bool) {
        if self.busy.replace(busy) == busy {
            return;
        }
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        // Clone before calling out: a listener rebuilds the conversation
        // header, which reads the coordinator back.
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            // A listener can move the latch again, and that nested `set` has
            // already told every listener the newer value. Carrying on with
            // this one would leave the rest showing a state that is over,
            // with no later change to correct them — or, when the nested
            // changes ended where this one began, tell them it a second time.
            if self.generation.get() != generation {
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

    /// The first listener ends the call and starts another before the rest
    /// have heard of the first: the latch is back where this dispatch began.
    /// Everybody hears each transition once, in order — not the stale start
    /// again after the newer one.
    #[test]
    fn a_change_that_comes_back_is_told_once() {
        let broadcast = Rc::new(BusyBroadcast::default());
        let heard: Rc<RefCell<Vec<(usize, bool)>>> = Rc::default();
        let flipped = Rc::new(Cell::new(false));
        for index in 0..3 {
            let heard = Rc::clone(&heard);
            let flipped = Rc::clone(&flipped);
            let weak = Rc::downgrade(&broadcast);
            broadcast.connect(false, move |busy| {
                heard.borrow_mut().push((index, busy));
                if index == 0 && busy && !flipped.replace(true) {
                    if let Some(broadcast) = weak.upgrade() {
                        broadcast.set(false);
                        broadcast.set(true);
                    }
                }
            });
        }
        heard.borrow_mut().clear();

        broadcast.set(true);

        for index in 1..3 {
            let told: Vec<bool> = heard
                .borrow()
                .iter()
                .filter(|(who, _)| *who == index)
                .map(|(_, busy)| *busy)
                .collect();
            assert_eq!(told, [false, true], "listener {index}");
        }
    }

    /// A listener whose first run moves the latch is already registered, so
    /// it hears that move too and ends on the state the latch is in.
    #[test]
    fn a_listener_hears_what_its_own_first_run_changed() {
        let broadcast = Rc::new(BusyBroadcast::default());
        let heard: Rc<RefCell<Vec<bool>>> = Rc::default();
        {
            let heard = Rc::clone(&heard);
            let weak = Rc::downgrade(&broadcast);
            broadcast.connect(false, move |busy| {
                heard.borrow_mut().push(busy);
                if !busy {
                    if let Some(broadcast) = weak.upgrade() {
                        broadcast.set(true);
                    }
                }
            });
        }
        assert_eq!(*heard.borrow(), [false, true]);
    }
}
