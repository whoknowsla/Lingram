//! Announcer: the single gateway for screen-reader announcements
//! (`rust-architecture.md` "Accessibility as architecture"). Implements the
//! politeness + anti-chattiness policy matrix from
//! `accessibility-observations.md §6`: every class has a coalescing window
//! and a rate limit; duplicates within the window are dropped.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;

/// Announcement class → minimum interval between announcements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// Connection transitions: 10 s hysteresis.
    Connection,
    /// "N new messages below" while reading history: ≥ 5 s.
    NewBelow,
    /// Incoming message in the open chat at bottom: coalesced 2 s.
    Incoming,
    /// Send failure / message deleted: assertive, immediate.
    Urgent,
    /// Draft restored, jump results: polite, immediate but deduped.
    Info,
}

impl Class {
    fn min_interval(self) -> Duration {
        match self {
            Class::Connection => Duration::from_secs(10),
            Class::NewBelow => Duration::from_secs(5),
            Class::Incoming => Duration::from_secs(2),
            Class::Urgent => Duration::ZERO,
            Class::Info => Duration::from_millis(300),
        }
    }

    fn priority(self) -> gtk::AccessibleAnnouncementPriority {
        match self {
            Class::Urgent => gtk::AccessibleAnnouncementPriority::High,
            _ => gtk::AccessibleAnnouncementPriority::Medium,
        }
    }
}

struct State {
    last: HashMap<Class, (Instant, String)>,
}

/// Cheap to clone; announce through any realized widget.
#[derive(Clone)]
pub struct Announcer {
    widget: gtk::Widget,
    state: Rc<RefCell<State>>,
}

impl Announcer {
    pub fn new(widget: &impl IsA<gtk::Widget>) -> Self {
        Announcer {
            widget: widget.clone().upcast(),
            state: Rc::new(RefCell::new(State {
                last: HashMap::new(),
            })),
        }
    }

    /// Announces unless the class's rate limit or duplicate filter applies.
    pub fn announce(&self, class: Class, message: &str) {
        let now = Instant::now();
        {
            let mut state = self.state.borrow_mut();
            if let Some((at, text)) = state.last.get(&class) {
                let repeat = text == message;
                if now.duration_since(*at) < class.min_interval() && repeat {
                    return;
                }
                if class == Class::Connection && now.duration_since(*at) < class.min_interval() {
                    // Hysteresis applies even to different transition texts.
                    return;
                }
            }
            state.last.insert(class, (now, message.to_owned()));
        }
        self.widget.announce(message, class.priority());
        tracing::debug!(?class, message, "announced");
    }
}
