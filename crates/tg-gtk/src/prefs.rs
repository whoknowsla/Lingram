//! Live view of this client's own preferences.
//!
//! One instance is shared by everything that reacts to a preference — the
//! announcer's verbosity gate, the sound cues, the theme, the composer's send
//! key. Changing a preference writes it to disk and notifies the listeners, so
//! settings take effect immediately instead of at the next start.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use tg_core::settings::AppSettings;

type Listener = Rc<dyn Fn(&AppSettings)>;

#[derive(Clone)]
pub struct Prefs {
    inner: Rc<Inner>,
}

struct Inner {
    dir: PathBuf,
    settings: RefCell<AppSettings>,
    listeners: RefCell<Vec<Listener>>,
}

impl Prefs {
    pub fn load(dir: PathBuf) -> Prefs {
        let settings = AppSettings::load(&dir);
        Prefs {
            inner: Rc::new(Inner {
                dir,
                settings: RefCell::new(settings),
                listeners: RefCell::new(Vec::new()),
            }),
        }
    }

    pub fn get(&self) -> AppSettings {
        self.inner.settings.borrow().clone()
    }

    /// Applies an edit, persists it, and notifies listeners — but only when
    /// something actually changed, so a listener cannot loop through a write.
    pub fn update(&self, edit: impl FnOnce(&mut AppSettings)) {
        let updated = {
            let mut settings = self.inner.settings.borrow_mut();
            let before = settings.clone();
            edit(&mut settings);
            if *settings == before {
                return;
            }
            settings.clone()
        };
        if let Err(e) = updated.save(&self.inner.dir) {
            tracing::warn!(error = %e, "could not save settings");
        }
        // Clone the list before calling out: a listener may add another.
        let listeners = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener(&updated);
        }
    }

    /// Registers a listener and runs it once with the current values, so
    /// callers have a single code path for "apply this preference".
    pub fn connect_changed(&self, listener: impl Fn(&AppSettings) + 'static) {
        let listener: Listener = Rc::new(listener);
        listener(&self.get());
        self.inner.listeners.borrow_mut().push(listener);
    }
}
