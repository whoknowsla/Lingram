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
            listener(busy);
        }
    }
}
