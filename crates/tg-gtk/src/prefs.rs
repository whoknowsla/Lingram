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
use tg_core::shortcuts::Keymap;

type Listener = Rc<dyn Fn(&AppSettings)>;

#[derive(Clone)]
pub struct Prefs {
    inner: Rc<Inner>,
}

struct Inner {
    dir: PathBuf,
    settings: RefCell<AppSettings>,
    /// The shortcuts in force, rebuilt only when the user changes one: every
    /// key handler asks for it on every key press.
    keymap: RefCell<Rc<Keymap>>,
    listeners: RefCell<Vec<Listener>>,
}

impl Prefs {
    pub fn load(dir: PathBuf) -> Prefs {
        let settings = AppSettings::load(&dir);
        let keymap = Rc::new(Keymap::new(&settings.shortcuts));
        Prefs {
            inner: Rc::new(Inner {
                dir,
                settings: RefCell::new(settings),
                keymap: RefCell::new(keymap),
                listeners: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Where these preferences are stored, for Settings > About to say.
    pub fn file(&self) -> PathBuf {
        AppSettings::path(&self.inner.dir)
    }

    pub fn get(&self) -> AppSettings {
        self.inner.settings.borrow().clone()
    }

    /// The keyboard shortcuts in force. Every key handler that answers a
    /// changeable shortcut asks this at the moment of the key press, so a
    /// change in Settings applies to the next key without anything having to
    /// be rebuilt.
    pub fn keymap(&self) -> Rc<Keymap> {
        Rc::clone(&self.inner.keymap.borrow())
    }

    /// Applies an edit, persists it, and notifies listeners — but only when
    /// something actually changed, so a listener cannot loop through a write.
    pub fn update(&self, edit: impl FnOnce(&mut AppSettings)) {
        let (updated, saved) = self.apply(edit);
        if let Err(e) = saved {
            tracing::warn!(error = %e, "could not save settings");
        }
        if let Some(updated) = updated {
            self.notify(&updated);
        }
    }

    /// [`Prefs::update`] for a preference whose whole effect is what is
    /// written down: one that only applies at the next start, where a failed
    /// save means the choice is simply gone. Answers whether it reached the
    /// disk, so the caller can say so.
    ///
    /// A change that did not reach the disk is undone in memory too:
    /// otherwise the next save of any other preference would write it after
    /// all, and the user was told it was not kept.
    pub fn update_and_save(&self, edit: impl FnOnce(&mut AppSettings)) -> std::io::Result<()> {
        let before = self.get();
        let (updated, saved) = self.apply(edit);
        if saved.is_err() {
            let mut settings = self.inner.settings.borrow_mut();
            if settings.shortcuts != before.shortcuts {
                *self.inner.keymap.borrow_mut() = Rc::new(Keymap::new(&before.shortcuts));
            }
            *settings = before;
            return saved;
        }
        if let Some(updated) = updated {
            self.notify(&updated);
        }
        saved
    }

    fn notify(&self, updated: &AppSettings) {
        // Clone the list before calling out: a listener may add another.
        let listeners = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener(updated);
        }
    }

    /// Persists an edit without notifying anyone.
    ///
    /// For a preference whose live value is already where it needs to be, so
    /// that writing it down is the whole job. The player volume is why this
    /// exists: it is stepped by a held-down arrow key, every listener here is
    /// written for a settings page — reloading the CSS provider, re-setting
    /// the colour scheme, rewriting an accessible description — and none of
    /// them reads the volume. Broadcasting would restyle the window on every
    /// five per cent while the user is listening to something.
    pub fn record(&self, edit: impl FnOnce(&mut AppSettings)) {
        if let (_, Err(e)) = self.apply(edit) {
            tracing::warn!(error = %e, "could not save settings");
        }
    }

    /// Edits and saves, returning the new settings when something changed,
    /// and whether they were saved.
    fn apply(
        &self,
        edit: impl FnOnce(&mut AppSettings),
    ) -> (Option<AppSettings>, std::io::Result<()>) {
        let updated = {
            let mut settings = self.inner.settings.borrow_mut();
            let before = settings.clone();
            edit(&mut settings);
            if *settings == before {
                return (None, Ok(()));
            }
            if settings.shortcuts != before.shortcuts {
                *self.inner.keymap.borrow_mut() = Rc::new(Keymap::new(&settings.shortcuts));
            }
            settings.clone()
        };
        let saved = updated.save(&self.inner.dir);
        (Some(updated), saved)
    }

    /// Registers a listener and runs it once with the current values, so
    /// callers have a single code path for "apply this preference".
    pub fn connect_changed(&self, listener: impl Fn(&AppSettings) + 'static) {
        let listener: Listener = Rc::new(listener);
        listener(&self.get());
        self.inner.listeners.borrow_mut().push(listener);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings "directory" is a plain file, so nothing can be written
    /// under it: the choice must be refused, and not linger in memory for
    /// the next successful save of something else to write after all.
    #[test]
    fn a_change_that_cannot_be_saved_is_not_kept() {
        let blocker =
            std::env::temp_dir().join(format!("lingram-prefs-blocker-{}", std::process::id()));
        std::fs::write(&blocker, b"").expect("scratch file");
        let prefs = Prefs::load(blocker.clone());
        let heard = Rc::new(RefCell::new(Vec::new()));
        prefs.connect_changed({
            let heard = Rc::clone(&heard);
            move |settings| heard.borrow_mut().push(settings.language.clone())
        });

        assert!(prefs
            .update_and_save(|settings| settings.language = Some("tr".to_owned()))
            .is_err());
        assert_eq!(prefs.get().language, None);
        // Listeners heard only the initial call, never the refused value.
        assert_eq!(*heard.borrow(), [None]);

        std::fs::remove_file(&blocker).ok();
    }
}
