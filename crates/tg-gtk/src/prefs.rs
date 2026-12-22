//! Live view of this client's own preferences.
//!
//! One instance is shared by everything that reacts to a preference — the
//! announcer's verbosity gate, the sound cues, the theme, the composer's send
//! key. Changing a preference writes it to disk and notifies the listeners, so
//! settings take effect immediately instead of at the next start.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use tg_core::settings::AppSettings;
use tg_core::shortcuts::Keymap;

type Listener = Rc<dyn Fn(&AppSettings)>;

/// Names a listener registered with [`Prefs::connect_changed_until`], for
/// [`Prefs::disconnect`].
///
/// Ordered by registration: ids are handed out increasing, which keeps the
/// listener list sorted by id, so a notification finds one by searching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListenerId(u64);

/// How long [`Prefs::record`] waits for the next step of a held key before it
/// writes. Long enough to cover key repeat, short enough that a quit soon
/// after is still caught by [`Prefs::flush`] rather than racing it.
const RECORD_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct Prefs {
    inner: Rc<Inner>,
}

struct Inner {
    /// Where the settings file lives; `None` for preferences held only in
    /// memory, which are never written anywhere.
    dir: Option<PathBuf>,
    settings: RefCell<AppSettings>,
    /// The shortcuts in force, rebuilt only when the user changes one: every
    /// key handler asks for it on every key press.
    keymap: RefCell<Rc<Keymap>>,
    /// In registration order, so sorted by id: a listener is only ever
    /// appended, with an id higher than any before it, and a disconnect
    /// removes without reordering.
    listeners: RefCell<Vec<(ListenerId, Listener)>>,
    next_listener: Cell<u64>,
    /// Counts notifications, so one that a listener starts from inside
    /// another can stop the outer one going on with older values.
    generation: Cell<u64>,
    /// A [`Prefs::record`]ed change that is not on disk yet: the timer that
    /// will write it.
    pending_save: RefCell<Option<glib::SourceId>>,
}

impl Prefs {
    pub fn load(dir: PathBuf) -> Prefs {
        let settings = AppSettings::load(&dir);
        Prefs::with(Some(dir), settings)
    }

    /// Defaults that live and die with this value and never touch the disk —
    /// for the accessibility fixture, which must start from the same
    /// preferences on every run and must not leave any behind.
    pub fn in_memory() -> Prefs {
        Prefs::with(None, AppSettings::default())
    }

    fn with(dir: Option<PathBuf>, settings: AppSettings) -> Prefs {
        let keymap = Rc::new(Keymap::new(&settings.shortcuts));
        Prefs {
            inner: Rc::new(Inner {
                dir,
                settings: RefCell::new(settings),
                keymap: RefCell::new(keymap),
                listeners: RefCell::new(Vec::new()),
                next_listener: Cell::new(0),
                generation: Cell::new(0),
                pending_save: RefCell::new(None),
            }),
        }
    }

    /// Where these preferences are stored, for Settings > About to say.
    /// `None` for preferences held only in memory, which have no file.
    pub fn file(&self) -> Option<PathBuf> {
        self.inner.dir.as_deref().map(AppSettings::path)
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

    /// Reads part of the preferences in force without copying the rest, as
    /// [`Prefs::get`] does. `read` must not change these preferences: they
    /// are borrowed while it runs.
    pub fn read<R>(&self, read: impl FnOnce(&AppSettings) -> R) -> R {
        read(&self.inner.settings.borrow())
    }

    /// Applies an edit, persists it, and notifies listeners — but only when
    /// something actually changed, so a listener cannot loop through a write.
    ///
    /// `edit` works on a copy, so it may read these preferences; it must not
    /// change them through another call, which its own result would undo.
    pub fn update(&self, edit: impl FnOnce(&mut AppSettings)) {
        if !self.edit(edit) {
            return;
        }
        if let Err(e) = self.save() {
            tracing::warn!(error = %e, "could not save settings");
        }
        self.notify(&self.get());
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
        if !self.edit(edit) {
            return Ok(());
        }
        if let Err(error) = self.save() {
            self.replace(before);
            return Err(error);
        }
        self.notify(&self.get());
        Ok(())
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
    ///
    /// The value is in force at once, for the next [`Prefs::get`]; the write
    /// waits until the key has been still for [`RECORD_DELAY`] — every step
    /// that changes something starts the wait again — because a synchronous,
    /// `fsync`ed save on the main thread for every key repeat is a stutter on
    /// a slow disk. [`Prefs::flush`] writes a waiting one at once.
    pub fn record(&self, edit: impl FnOnce(&mut AppSettings)) {
        if !self.edit(edit) {
            return;
        }
        crate::timers::debounce(
            &self.inner,
            |inner| &inner.pending_save,
            RECORD_DELAY,
            |inner| {
                if let Err(e) = inner.save() {
                    tracing::warn!(error = %e, "could not save settings");
                }
            },
        );
    }

    /// Hands every listener what is in force, for a [`Prefs::record`]ed
    /// change whose effect was held back on purpose: the text size is kept
    /// from its first step, so a quit before the spin row settles still
    /// finds it on disk, but restyling the window waits until it has.
    pub fn notify_in_force(&self) {
        self.notify(&self.get());
    }

    /// Writes a [`Prefs::record`]ed change that is still waiting, now — for
    /// the application's shutdown, after which no timer runs.
    pub fn flush(&self) {
        let Some(timer) = self.inner.pending_save.borrow_mut().take() else {
            return;
        };
        crate::timers::cancel(timer);
        if let Err(e) = self.inner.save() {
            tracing::warn!(error = %e, "could not save settings");
        }
    }

    /// Runs `edit` on a copy and, when it changed something, puts the copy in
    /// force. Answers whether it changed anything; a caller that hands the
    /// new values on reads them with [`Prefs::get`], so [`Prefs::record`],
    /// run on every key repeat, does not copy them a third time.
    ///
    /// No borrow is held while `edit` runs, so an edit that reads these
    /// preferences reads them rather than panicking on a `RefCell`.
    fn edit(&self, edit: impl FnOnce(&mut AppSettings)) -> bool {
        let before = self.get();
        let mut edited = before.clone();
        edit(&mut edited);
        debug_assert!(
            *self.inner.settings.borrow() == before,
            "a preference edit changed the preferences it was editing"
        );
        if edited == before {
            return false;
        }
        self.replace(edited);
        true
    }

    /// Puts `settings` in force, rebuilding the keymap when the shortcuts
    /// differ.
    fn replace(&self, settings: AppSettings) {
        let mut current = self.inner.settings.borrow_mut();
        if current.shortcuts != settings.shortcuts {
            *self.inner.keymap.borrow_mut() = Rc::new(Keymap::new(&settings.shortcuts));
        }
        *current = settings;
    }

    /// Writes everything in force, a waiting [`Prefs::record`]ed change
    /// included — so once the write succeeds its timer has nothing left to
    /// do. A write that fails leaves the timer waiting: the recorded change
    /// is still only in memory, and the timer (or [`Prefs::flush`] at
    /// shutdown) is what will try to write it again.
    fn save(&self) -> std::io::Result<()> {
        let pending = self.inner.pending_save.borrow_mut().take();
        let result = self.inner.save();
        if let Some(timer) = pending {
            if result.is_ok() {
                crate::timers::cancel(timer);
            } else {
                *self.inner.pending_save.borrow_mut() = Some(timer);
            }
        }
        result
    }

    fn notify(&self, updated: &AppSettings) {
        let generation = self.inner.generation.get() + 1;
        self.inner.generation.set(generation);
        // Clone the list before calling out: a listener may add another.
        let listeners = self.inner.listeners.borrow().clone();
        for (id, listener) in listeners {
            // A listener that changed a preference itself has started a newer
            // notification, which has already given every listener the newer
            // values; the rest of this one would hand them older ones.
            if self.inner.generation.get() != generation {
                return;
            }
            // One an earlier listener disconnected is gone already. Asked
            // of the live list rather than of the copy, which still has it;
            // the list is sorted by id, so this is a search, not a scan.
            if self
                .inner
                .listeners
                .borrow()
                .binary_search_by_key(&id, |(live, _)| *live)
                .is_err()
            {
                continue;
            }
            listener(updated);
        }
    }

    /// Registers a listener and runs it once with the current values, so
    /// callers have a single code path for "apply this preference".
    ///
    /// The listener lives as long as the preferences do — the whole process —
    /// so it holds what it updates weakly, or uses
    /// [`Prefs::connect_changed_until`].
    pub fn connect_changed(&self, listener: impl Fn(&AppSettings) + 'static) {
        self.connect_changed_until(listener);
    }

    /// [`Prefs::connect_changed`] for a listener that has to stop before the
    /// preferences do: one that drives a surface which can be thrown away,
    /// and must not go on acting on it afterwards.
    pub fn connect_changed_until(&self, listener: impl Fn(&AppSettings) + 'static) -> ListenerId {
        let listener: Listener = Rc::new(listener);
        listener(&self.get());
        let id = ListenerId(self.inner.next_listener.get());
        self.inner.next_listener.set(id.0 + 1);
        self.inner.listeners.borrow_mut().push((id, listener));
        id
    }

    /// Stops a listener; it is not called again, not even by a notification
    /// already under way.
    pub fn disconnect(&self, id: ListenerId) {
        self.inner
            .listeners
            .borrow_mut()
            .retain(|(listener, _)| *listener != id);
    }
}

impl Inner {
    fn save(&self) -> std::io::Result<()> {
        match &self.dir {
            Some(dir) => self.settings.borrow().save(dir),
            None => Ok(()),
        }
    }
}

impl Drop for Inner {
    /// The last chance for a [`Prefs::record`]ed change nobody flushed.
    fn drop(&mut self) {
        if let Some(timer) = self.pending_save.get_mut().take() {
            crate::timers::cancel(timer);
            if let Err(e) = self.save() {
                tracing::warn!(error = %e, "could not save settings");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::private_files::Scratch;

    /// The settings "directory" is a plain file, so nothing can be written
    /// under it: the choice must be refused, and not linger in memory for
    /// the next successful save of something else to write after all.
    #[test]
    fn a_change_that_cannot_be_saved_is_not_kept() {
        let scratch = Scratch::new("prefs-blocker");
        let blocker = scratch.join("settings");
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
    }

    /// A save that fails must not cancel the write a recorded change is
    /// waiting for: that change is still only in memory, and nothing else
    /// would ever write it — not even the flush at shutdown.
    #[test]
    fn a_failed_save_leaves_a_recorded_change_waiting() {
        // The save timer is a source of this thread's default context: a
        // private one, so the test does not depend on the process default.
        crate::test_support::with_private_context(|_| {
            let scratch = Scratch::new("prefs-retry");
            let path = scratch.join("settings");
            std::fs::write(&path, b"").expect("scratch file");
            let prefs = Prefs::load(path.clone());
            let chosen = prefs.get().font_scale + 0.25;

            prefs.record(|settings| settings.font_scale = chosen);
            assert!(prefs
                .update_and_save(|settings| settings.split_view = !settings.split_view)
                .is_err());

            // The disk takes writes again; the shutdown flush still has the
            // recorded change to write, and the refused one stays refused.
            std::fs::remove_file(&path).expect("scratch file");
            std::fs::create_dir_all(&path).expect("scratch directory");
            prefs.flush();
            let saved = AppSettings::load(&path);
            assert_eq!(saved.font_scale, chosen);
            assert_eq!(saved.split_view, AppSettings::default().split_view);
        });
    }

    /// The first listener turns split view back off whenever it is turned
    /// on. The listener after it must end on what is actually in force, not
    /// on the value the outer notification started with.
    #[test]
    fn a_listener_that_changes_a_preference_leaves_nobody_on_old_values() {
        let prefs = Prefs::in_memory();
        let first_seen = Rc::new(Cell::new(None));
        let second_seen = Rc::new(Cell::new(None));
        {
            let prefs_for_listener = prefs.clone();
            let first_seen = Rc::clone(&first_seen);
            prefs.connect_changed(move |settings| {
                first_seen.set(Some(settings.split_view));
                if settings.split_view {
                    prefs_for_listener.update(|settings| settings.split_view = false);
                }
            });
        }
        {
            let second_seen = Rc::clone(&second_seen);
            prefs.connect_changed(move |settings| second_seen.set(Some(settings.split_view)));
        }

        prefs.update(|settings| settings.split_view = true);

        assert!(!prefs.get().split_view);
        assert_eq!(first_seen.get(), Some(false));
        assert_eq!(second_seen.get(), Some(false));
    }

    /// An edit that reads the preferences it is editing must not panic on a
    /// borrow that `update` is still holding.
    #[test]
    fn an_edit_may_read_the_preferences() {
        let prefs = Prefs::in_memory();
        let reader = prefs.clone();
        prefs.update(|settings| settings.split_view = !reader.get().split_view);
        assert!(prefs.get().split_view);
    }

    /// A disconnected listener hears nothing more, the rest still do.
    #[test]
    fn a_disconnected_listener_hears_no_more() {
        let prefs = Prefs::in_memory();
        let gone = Rc::new(Cell::new(0));
        let kept = Rc::new(Cell::new(0));
        let id = prefs.connect_changed_until({
            let gone = Rc::clone(&gone);
            move |_| gone.set(gone.get() + 1)
        });
        prefs.connect_changed({
            let kept = Rc::clone(&kept);
            move |_| kept.set(kept.get() + 1)
        });
        prefs.disconnect(id);
        prefs.update(|settings| settings.split_view = true);
        assert_eq!((gone.get(), kept.get()), (1, 2));
    }

    /// Preferences held in memory are in force like any others and leave no
    /// file behind.
    #[test]
    fn in_memory_preferences_are_never_written() {
        let prefs = Prefs::in_memory();
        assert_eq!(prefs.file(), None);
        assert!(prefs
            .update_and_save(|settings| settings.split_view = true)
            .is_ok());
        assert!(prefs.get().split_view);
    }

    /// The text size's path: a recorded change is in force and, once
    /// flushed at shutdown, on disk, but no listener hears it until it is
    /// handed on.
    #[test]
    fn a_recorded_change_is_kept_by_flush_and_heard_only_when_handed_on() {
        // The save timer is a source of this thread's default context: a
        // private one, so the test does not depend on the process default.
        crate::test_support::with_private_context(|_| {
            // Empty and this run's own, so no earlier run can hand it settings.
            let dir = Scratch::new("prefs-record");
            let prefs = Prefs::load(dir.to_path_buf());
            let heard = Rc::new(RefCell::new(Vec::new()));
            prefs.connect_changed({
                let heard = Rc::clone(&heard);
                move |settings| heard.borrow_mut().push(settings.font_scale)
            });
            let before = prefs.get().font_scale;
            let chosen = before + 0.25;

            prefs.record(|settings| settings.font_scale = chosen);
            assert_eq!(prefs.get().font_scale, chosen);
            assert_eq!(*heard.borrow(), [before]);

            prefs.flush();
            assert_eq!(AppSettings::load(&dir).font_scale, chosen);

            prefs.notify_in_force();
            assert_eq!(*heard.borrow(), [before, chosen]);
        });
    }
}
