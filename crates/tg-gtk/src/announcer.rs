//! Announcer: the single gateway for screen-reader announcements. Implements
//! the politeness + anti-chattiness policy matrix: every class has a window
//! inside which
//! it is paced — repeats dropped, a count throttled, a burst of messages or a
//! flapping connection held and said once when the window ends.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use tg_core::settings::Verbosity;

use crate::prefs::Prefs;

/// Announcement class → minimum interval between announcements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// Connection transitions: 10 s hysteresis. A transition inside the
    /// window is held, the latest replacing any earlier one, and said when it
    /// ends unless the connection is back where it was last said to be — so
    /// a quick "Disconnected", "Connected" flap is corrected, not left
    /// standing.
    Connection,
    /// "N new messages below" while reading history: throttled, ≥ 5 s apart.
    /// The count only grows, so the next one says everything the dropped
    /// ones would have.
    NewBelow,
    /// Incoming message in the open chat at bottom: coalesced 2 s. The first
    /// is said at once; the ones that follow inside the window are held and
    /// said together when it ends — separate announcements in a burst cut
    /// each other off, and none of them is dropped.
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
    /// the composer's `/` command completion, or the shortcut editor, where
    /// the keys land in a window with nothing focused and the chord they made
    /// is only ever heard.
    ///
    /// Exempt from every gate on purpose. Rate-limiting it would swallow
    /// items during fast arrowing, de-duplicating it would silence a return
    /// to the row just left, and hiding it at the quiet tier would leave the
    /// list unreadable rather than merely terse. High priority because an
    /// arrow key should interrupt the previous item, which is how a screen
    /// reader reads every other list.
    Navigation,
}

/// What a class does with an announcement that arrives inside its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pacing {
    /// Said anyway.
    Immediate,
    /// Dropped when it repeats the last one word for word, said otherwise.
    Dedupe,
    /// Dropped.
    Throttle,
    /// Held for the end of the window, replacing anything held before it.
    HoldLatest,
    /// Held for the end of the window, after anything held before it.
    HoldAll,
}

impl Class {
    fn pacing(self) -> Pacing {
        match self {
            Class::Urgent | Class::Navigation => Pacing::Immediate,
            Class::Info | Class::Chatter => Pacing::Dedupe,
            Class::NewBelow => Pacing::Throttle,
            Class::Connection => Pacing::HoldLatest,
            Class::Incoming => Pacing::HoldAll,
        }
    }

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
    /// policy matrix prescribes exactly this:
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
    /// When each class last spoke, and what it said.
    last: HashMap<Class, (Instant, String)>,
    /// What a class's window is holding back, and the timer that says it.
    held: HashMap<Class, (String, glib::SourceId)>,
}

/// Cheap to clone; announce through any realized widget.
#[derive(Clone)]
pub struct Announcer {
    widget: gtk::Widget,
    /// Other toplevels this application puts on screen — split view's
    /// conversation window, a call window. Shared by every clone, because
    /// which one is active is a fact about the application, not about one
    /// announcer. Held weakly: being able to speak from a window is no reason
    /// for it to stay alive.
    roots: Rc<RefCell<Vec<glib::WeakRef<gtk::Widget>>>>,
    state: Rc<RefCell<State>>,
    verbosity: Rc<Cell<Verbosity>>,
}

/// An [`Announcer`] a timer can hold without keeping the window alive.
struct WeakAnnouncer {
    widget: glib::WeakRef<gtk::Widget>,
    roots: Weak<RefCell<Vec<glib::WeakRef<gtk::Widget>>>>,
    state: Weak<RefCell<State>>,
    verbosity: Weak<Cell<Verbosity>>,
}

impl WeakAnnouncer {
    fn upgrade(&self) -> Option<Announcer> {
        Some(Announcer {
            widget: self.widget.upgrade()?,
            roots: self.roots.upgrade()?,
            state: self.state.upgrade()?,
            verbosity: self.verbosity.upgrade()?,
        })
    }
}

impl Announcer {
    pub fn new(widget: &impl IsA<gtk::Widget>) -> Self {
        Announcer {
            widget: widget.clone().upcast(),
            roots: Rc::new(RefCell::new(Vec::new())),
            state: Rc::new(RefCell::new(State {
                last: HashMap::new(),
                held: HashMap::new(),
            })),
            verbosity: Rc::new(Cell::new(Verbosity::default())),
        }
    }

    fn downgrade(&self) -> WeakAnnouncer {
        WeakAnnouncer {
            widget: self.widget.downgrade(),
            roots: Rc::downgrade(&self.roots),
            state: Rc::downgrade(&self.state),
            verbosity: Rc::downgrade(&self.verbosity),
        }
    }

    /// Registers a second toplevel to announce from while it is the active
    /// window.
    ///
    /// `gtk_accessible_announce` emits from one accessible node, and a screen
    /// reader follows the window that has focus — so an announcement emitted
    /// from the shell window while the user is in split view's conversation
    /// window is an announcement in the wrong window.
    pub fn add_root(&self, widget: &impl IsA<gtk::Widget>) {
        let widget: gtk::Widget = widget.clone().upcast();
        self.roots.borrow_mut().push(widget.downgrade());
        // A call window is built and destroyed once per call; without this the
        // list would grow one dead entry per call for the life of the process.
        let roots = Rc::downgrade(&self.roots);
        widget.connect_destroy(move |widget| {
            if let Some(roots) = roots.upgrade() {
                roots
                    .borrow_mut()
                    .retain(|root| root.upgrade().is_some_and(|root| root != *widget));
            }
        });
    }

    /// The node to emit from: the active extra toplevel, or the shell window
    /// it was built with. Roots that have gone are let go of here, so one
    /// that was hidden for good rather than destroyed does not linger.
    ///
    /// Only a window still on screen. GTK clears `is-active` on a focus-out
    /// event alone, and a window that has just been closed is hidden — its
    /// accessible context unrealized with it — before any such event comes,
    /// often while something still holds it, so it stays in `roots` reading
    /// as active. An announcement emitted from it goes nowhere; a dialog that
    /// closes and then announces its outcome must be heard from the window
    /// the user is returned to.
    fn target(&self) -> gtk::Widget {
        // The list is borrowed for the cleanup only: a root's destroy handler
        // (`add_root`) edits the same list, so no window is asked anything
        // while the borrow is held.
        let live: Vec<gtk::Widget> = {
            let mut roots = self.roots.borrow_mut();
            roots.retain(|root| root.upgrade().is_some());
            roots.iter().filter_map(glib::WeakRef::upgrade).collect()
        };
        live.into_iter()
            .find(|root| {
                root.root()
                    .and_downcast::<gtk::Window>()
                    .is_some_and(|window| crate::focus::user_is_in(&window))
            })
            .unwrap_or_else(|| self.widget.clone())
    }

    /// Follows the user's verbosity preference for as long as both live.
    ///
    /// The setting is held weakly: the listener stays for as long as the
    /// preferences do, which is the whole process, and must not keep this
    /// announcer's state alive after the last clone of it is gone.
    pub fn follow(&self, prefs: &Prefs) {
        let verbosity = Rc::downgrade(&self.verbosity);
        prefs.connect_changed(move |settings| {
            if let Some(verbosity) = verbosity.upgrade() {
                verbosity.set(settings.verbosity);
            }
        });
    }

    /// Announces unless the verbosity tier or the class's pacing applies;
    /// a class that holds what arrives inside its window says it when the
    /// window ends.
    pub fn announce(&self, class: Class, message: &str) {
        if !self.speaks(class) {
            return;
        }
        let now = Instant::now();
        let message = {
            let mut state = self.state.borrow_mut();
            // Time left in the window the class's last announcement opened.
            let inside = state.last.get(&class).and_then(|(at, text)| {
                let left = class.min_interval().checked_sub(now.duration_since(*at))?;
                (!left.is_zero()).then(|| (left, text == message))
            });
            match (class.pacing(), inside) {
                (_, None) | (Pacing::Immediate, _) | (Pacing::Dedupe, Some((_, false))) => {}
                (Pacing::Dedupe | Pacing::Throttle, Some(_)) => return,
                (Pacing::HoldLatest | Pacing::HoldAll, Some((left, _))) => {
                    self.hold(&mut state, class, message, left);
                    return;
                }
            }
            // A window can end before its timer has had the main loop. What it
            // held goes out with this one: a newer connection state replaces
            // the older, messages are all still owed.
            let message = match state.held.remove(&class) {
                Some((held, timer)) => {
                    timer.remove();
                    if class.pacing() == Pacing::HoldAll {
                        format!("{held}\n{message}")
                    } else {
                        message.to_owned()
                    }
                }
                None => message.to_owned(),
            };
            state.last.insert(class, (now, message.clone()));
            message
        };
        self.emit(class, &message);
    }

    /// Drops whatever a class is holding for the end of its window, unsaid —
    /// for a change that has made it untrue, or someone else's business.
    pub fn withdraw(&self, class: Class) {
        // Out of the state before the timer goes, as in `flush`: the borrow
        // ends here rather than across the source's teardown.
        let held = self.state.borrow_mut().held.remove(&class);
        if let Some((_, timer)) = held {
            timer.remove();
        }
    }

    /// The last sentence this class said, for a test of what is and is not
    /// spoken.
    #[cfg(test)]
    pub(crate) fn last_said(&self, class: Class) -> Option<String> {
        self.state
            .borrow()
            .last
            .get(&class)
            .map(|(_, text)| text.clone())
    }

    fn speaks(&self, class: Class) -> bool {
        tier(class.min_verbosity()) <= tier(self.verbosity.get())
    }

    /// Keeps `message` for when the window ends, `left` from now.
    fn hold(&self, state: &mut State, class: Class, message: &str, left: Duration) {
        if let Some((held, _)) = state.held.get_mut(&class) {
            if class.pacing() == Pacing::HoldAll {
                held.push('\n');
                held.push_str(message);
            } else {
                message.clone_into(held);
            }
            return;
        }
        let announcer = self.downgrade();
        let timer = glib::timeout_add_local_once(left, move || {
            if let Some(announcer) = announcer.upgrade() {
                announcer.release(class);
            }
        });
        state.held.insert(class, (message.to_owned(), timer));
    }

    /// Says now what a class is holding for the end of its window, for a
    /// change after which it could no longer be placed: messages held from a
    /// conversation the user is leaving carry no chat name, so said in the
    /// next one they would read as that one's.
    pub fn flush(&self, class: Class) {
        let Some((held, timer)) = self.state.borrow_mut().held.remove(&class) else {
            return;
        };
        timer.remove();
        self.say_held(class, held);
    }

    /// The end of a class's window: says what it held, which opens the next
    /// window.
    fn release(&self, class: Class) {
        // The timer that called this has fired; its id is spent.
        let Some((held, _)) = self.state.borrow_mut().held.remove(&class) else {
            return;
        };
        self.say_held(class, held);
    }

    fn say_held(&self, class: Class, held: String) {
        let said = {
            let mut state = self.state.borrow_mut();
            // A connection back where it was last said to be has nothing to
            // correct.
            let unchanged = class == Class::Connection
                && state
                    .last
                    .get(&class)
                    .is_some_and(|(_, last)| *last == held);
            if unchanged || !self.speaks(class) {
                return;
            }
            state.last.insert(class, (Instant::now(), held.clone()));
            held
        };
        self.emit(class, &said);
    }

    fn emit(&self, class: Class, message: &str) {
        self.target().announce(message, class.priority());
        // The class and the length, never the text: announcements carry
        // names, previews and message content, and a desktop launch sends
        // stderr to the systemd journal. The same rule as td-client, which
        // logs a request's `@type` and nothing else.
        tracing::debug!(?class, chars = message.chars().count(), "announced");
    }
}
