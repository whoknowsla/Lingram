//! Announcer: the single gateway for screen-reader announcements
//! (`rust-architecture.md` "Accessibility as architecture"). Implements the
//! politeness + anti-chattiness policy matrix from
//! `accessibility-observations.md §6`: every class has a coalescing window
//! and a rate limit; duplicates within the window are dropped.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use tg_core::settings::Verbosity;

use crate::prefs::Prefs;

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
    /// Draft restored, jump results, state the user cannot otherwise see:
    /// polite, immediate but deduped.
    Info,
    /// Confirmations of something the user just did and can see the result of
    /// ("Copied", "Selected"). Only spoken at the verbose tier.
    Chatter,
    /// Where the keyboard just moved, when the screen reader cannot work it
    /// out for itself — a list driven from a widget that keeps focus, such as
    /// the composer's `/` command completion.
    ///
    /// Exempt from every gate on purpose. Rate-limiting it would swallow
    /// items during fast arrowing, de-duplicating it would silence a return
    /// to the row just left, and hiding it at the quiet tier would leave the
    /// list unreadable rather than merely terse. High priority because an
    /// arrow key should interrupt the previous item, which is how a screen
    /// reader reads every other list.
    Navigation,
}

impl Class {
    fn min_interval(self) -> Duration {
        match self {
            Class::Connection => Duration::from_secs(10),
            Class::NewBelow => Duration::from_secs(5),
            Class::Incoming => Duration::from_secs(2),
            Class::Urgent | Class::Navigation => Duration::ZERO,
            Class::Info | Class::Chatter => Duration::from_millis(300),
        }
    }

    fn priority(self) -> gtk::AccessibleAnnouncementPriority {
        match self {
            Class::Urgent | Class::Navigation => gtk::AccessibleAnnouncementPriority::High,
            _ => gtk::AccessibleAnnouncementPriority::Medium,
        }
    }

    /// The lowest verbosity tier at which this class is still spoken. The
    /// matrix in `accessibility-observations.md §6` prescribes exactly this:
    /// the default tier announces new messages, failures, jump results,
    /// draft restore and connection loss — nothing else.
    fn min_verbosity(self) -> Verbosity {
        match self {
            Class::Urgent | Class::Navigation => Verbosity::Quiet,
            Class::Connection | Class::NewBelow | Class::Incoming | Class::Info => {
                Verbosity::Important
            }
            Class::Chatter => Verbosity::Verbose,
        }
    }
}

fn tier(verbosity: Verbosity) -> u8 {
    match verbosity {
        Verbosity::Quiet => 0,
        Verbosity::Important => 1,
        Verbosity::Verbose => 2,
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
    verbosity: Rc<Cell<Verbosity>>,
}

impl Announcer {
    pub fn new(widget: &impl IsA<gtk::Widget>) -> Self {
        Announcer {
            widget: widget.clone().upcast(),
            state: Rc::new(RefCell::new(State {
                last: HashMap::new(),
            })),
            verbosity: Rc::new(Cell::new(Verbosity::default())),
        }
    }

    /// Follows the user's verbosity preference for as long as both live.
    pub fn follow(&self, prefs: &Prefs) {
        let verbosity = Rc::clone(&self.verbosity);
        prefs.connect_changed(move |settings| verbosity.set(settings.verbosity));
    }

    /// Announces unless the verbosity tier, the class's rate limit, or the
    /// duplicate filter applies.
    pub fn announce(&self, class: Class, message: &str) {
        if tier(class.min_verbosity()) > tier(self.verbosity.get()) {
            return;
        }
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
