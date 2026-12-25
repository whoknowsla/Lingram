//! Which clock Lingram writes times on, the 12-hour or the 24-hour one, and
//! when what is on screen has to be drawn again because that changed.
//!
//! `tg_summary` writes every time; this module only tells it which clock is
//! in force: the one chosen in Settings > Appearance, or the system's.

use std::cell::Cell;

use gtk::gio;
use gtk::prelude::*;
use tg_core::localtime::HourCycle;

use crate::prefs::{ListenerId, Prefs};

/// Where GNOME, and the desktops that follow its settings, keep the clock
/// chosen in their own date and time settings.
const DESKTOP_SCHEMA: &str = "org.gnome.desktop.interface";
const DESKTOP_KEY: &str = "clock-format";

/// Puts the user's clock in force, and keeps it in force as the preference
/// or the desktop's own setting changes.
///
/// Called before any surface is built. Preference listeners run in the order
/// they were registered, so every surface's own listener already finds the
/// new clock in force when it asks [`DrawnClock::changed`].
pub(crate) fn install(prefs: &Prefs) {
    let desktop = desktop_settings();
    if let Some(desktop) = &desktop {
        let prefs = prefs.clone();
        desktop.connect_changed(Some(DESKTOP_KEY), move |_, _| prefs.notify_in_force());
    }
    let locale = HourCycle::of_locale();
    // The listener owns the desktop's settings object, which reports changes
    // only while something holds it: for the life of the process, like the
    // preferences.
    prefs.connect_changed(move |settings| {
        let chosen = desktop.as_ref().and_then(desktop_choice);
        let system = HourCycle::of_system(chosen.as_deref(), locale);
        tg_summary::set_hour_cycle(settings.time_format.hour_cycle(system));
    });
}

/// The desktop's interface settings, where they are installed and have the
/// key. Looked up first because `gio::Settings::new` aborts the process for
/// a schema that is not there.
fn desktop_settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(DESKTOP_SCHEMA, true)?;
    schema
        .has_key(DESKTOP_KEY)
        .then(|| gio::Settings::new(DESKTOP_SCHEMA))
}

/// The clock the user chose on the desktop, and `None` when they never did.
/// The key's default is not asked: it is "24h" for every locale whose
/// translators did not say otherwise, on desktops that never show it too.
fn desktop_choice(desktop: &gio::Settings) -> Option<String> {
    desktop.user_value(DESKTOP_KEY)?.get::<String>()
}

/// The clock a surface's times were last drawn on, so that its preference
/// listener redraws them when the clock changes and not on every change of
/// any preference.
pub(crate) struct DrawnClock(Cell<HourCycle>);

impl DrawnClock {
    /// For a surface about to draw on the clock in force.
    pub(crate) fn new() -> DrawnClock {
        DrawnClock(Cell::new(tg_summary::hour_cycle()))
    }

    /// Whether the clock in force is no longer the one drawn. Answers `true`
    /// once per change: the caller redraws.
    pub(crate) fn changed(&self) -> bool {
        self.differs_from(tg_summary::hour_cycle())
    }

    fn differs_from(&self, in_force: HourCycle) -> bool {
        self.0.replace(in_force) != in_force
    }
}

/// Runs `redraw` each time the clock in force changes, and on no other
/// change of a preference, until the listener is disconnected. A surface
/// with a preference listener already asks a [`DrawnClock`] there instead.
pub(crate) fn on_change(prefs: &Prefs, redraw: impl Fn() + 'static) -> ListenerId {
    let clock = DrawnClock::new();
    prefs.connect_changed_until(move |_| {
        if clock.changed() {
            redraw();
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use tg_core::settings::TimeFormat;

    use super::*;
    use HourCycle::{Twelve, TwentyFour};

    #[test]
    fn a_change_of_clock_is_answered_once() {
        let drawn = DrawnClock(Cell::new(TwentyFour));
        assert!(!drawn.differs_from(TwentyFour));
        assert!(drawn.differs_from(Twelve));
        assert!(!drawn.differs_from(Twelve), "already redrawn");
        assert!(drawn.differs_from(TwentyFour));
    }

    /// The clock is in force before any surface's own listener runs, so a
    /// surface that redraws on the change draws the new clock, once, and an
    /// unrelated preference redraws nothing.
    #[test]
    fn a_surface_redraws_on_the_clock_just_chosen() {
        // The clock in force is one value for the process.
        let _guard = crate::process_globals::lock();
        crate::test_support::with_private_context(|_| {
            let prefs = Prefs::in_memory();
            prefs.update(|settings| settings.time_format = TimeFormat::TwentyFourHour);
            install(&prefs);
            let drawn: Rc<RefCell<Vec<HourCycle>>> = Rc::default();
            let listener = on_change(&prefs, {
                let drawn = Rc::clone(&drawn);
                move || drawn.borrow_mut().push(tg_summary::hour_cycle())
            });
            prefs.update(|settings| settings.time_format = TimeFormat::TwelveHour);
            prefs.update(|settings| settings.sound_cues = !settings.sound_cues);
            prefs.update(|settings| settings.time_format = TimeFormat::TwentyFourHour);
            assert_eq!(*drawn.borrow(), [Twelve, TwentyFour]);

            prefs.disconnect(listener);
            prefs.update(|settings| settings.time_format = TimeFormat::TwelveHour);
            prefs.update(|settings| settings.time_format = TimeFormat::TwentyFourHour);
            assert_eq!(
                drawn.borrow().len(),
                2,
                "a surface that is gone is left alone"
            );
        });
    }
}
