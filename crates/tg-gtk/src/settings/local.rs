//! The categories backed by this client's own preferences rather than by
//! Telegram: appearance, accessibility and behaviour, and About.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use glib::clone;
use tg_core::settings::{
    nearest_playback_speed, AppSettings, ColorScheme, TimeFormat, Verbosity, PLAYBACK_SPEEDS,
};
use tg_i18n::t;

use super::{action_row, category, Category, ChoiceRow, Ctx};
use crate::announcer::Class;

/// How long the text size has to stay put before it is applied.
///
/// Every step of the spin row — and a held arrow key or a held + button is
/// a step per repeat — used to write `settings.json` and re-run every
/// preference listener, the CSS reload among them, on the main thread. The
/// value itself is recorded at once, so a quit inside this wait keeps it.
const TEXT_SIZE_SETTLE: Duration = Duration::from_millis(300);

/// The text size waiting for the spin row to settle.
#[derive(Default)]
struct PendingTextSize {
    timer: RefCell<Option<glib::SourceId>>,
}

/// Where `value` is in `options`, or where `default` is when `value` is not
/// there. Looked up rather than written as an index, so a list put in a new
/// order cannot start its picker on the wrong entry.
fn position_or<T: PartialEq>(options: &[T], value: &T, default: &T) -> u32 {
    options
        .iter()
        .position(|option| option == value)
        .or_else(|| options.iter().position(|option| option == default))
        .unwrap_or(0) as u32
}

/// The clock choice: which of 12-hour, 24-hour and the system's times are
/// written on, named "Time format" by a persistent label.
fn time_format_choice(selected: TimeFormat) -> (ChoiceRow, gtk::DropDown) {
    let labels: Vec<String> = TimeFormat::ALL.iter().map(|f| f.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    super::choice_row(
        &t!("settings-appearance-time-format"),
        &t!("settings-appearance-time-format-subtitle"),
        &labels,
        position_or(&TimeFormat::ALL, &selected, &TimeFormat::default()),
    )
}

/// The clock choice as the accessibility fixture shows it, built by the real
/// builder with nothing chosen yet.
pub(super) fn time_format_fixture() -> gtk::Box {
    let (choice, _) = time_format_choice(TimeFormat::default());
    choice.widget().clone()
}

pub(super) fn appearance(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "appearance",
        &t!("settings-appearance-title"),
        &t!("settings-appearance-subtitle"),
    )
    .with_icon(
        &[
            "applications-graphics-symbolic",
            "preferences-desktop-appearance-symbolic",
        ],
        2,
    );
    let settings = ctx.prefs.get();

    let scheme_labels: Vec<String> = ColorScheme::ALL.iter().map(|s| s.label()).collect();
    let scheme_labels: Vec<&str> = scheme_labels.iter().map(String::as_str).collect();
    let (scheme_row, scheme) = super::choice_row(
        &t!("settings-appearance-theme"),
        &t!("settings-appearance-theme-subtitle"),
        &scheme_labels,
        position_or(
            &ColorScheme::ALL,
            &settings.color_scheme,
            &ColorScheme::default(),
        ),
    );
    row.add_row(scheme_row.widget());
    // Every handler here checks the echo guard, as the server-backed
    // categories do: nothing writes these widgets from outside today, but a
    // value put into one quietly must never come back as the user's choice.
    scheme.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(value) = ColorScheme::ALL.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.color_scheme = value);
        }
    ));

    // Applied at once: every surface redraws its times when the clock in
    // force changes (`crate::clock`).
    let (time_format_row, time_format) = time_format_choice(settings.time_format);
    row.add_row(time_format_row.widget());
    time_format.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(value) = TimeFormat::ALL.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.time_format = value);
        }
    ));

    let (min, max) = AppSettings::FONT_SCALE_RANGE;
    let scale = adw::SpinRow::builder()
        .title(t!("settings-appearance-text-size"))
        .subtitle(t!("settings-appearance-text-size-subtitle"))
        .adjustment(&gtk::Adjustment::new(
            settings.font_scale,
            min,
            max,
            0.05,
            0.1,
            0.0,
        ))
        .digits(2)
        .build();
    row.add_row(&scale);
    let pending = Rc::new(PendingTextSize::default());
    scale.connect_value_notify(clone!(
        #[strong]
        ctx,
        move |spin| {
            if ctx.syncing.get() {
                return;
            }
            let value = spin.value();
            ctx.prefs.record(|settings| settings.font_scale = value);
            let ctx = Rc::clone(&ctx);
            // The timer holds the pending size itself, not only this handler:
            // `debounce` reaches its owner weakly, and a page dropped inside
            // the wait would otherwise leave the new size recorded but never
            // applied for the rest of the session.
            let pending_until_fired = Rc::clone(&pending);
            crate::timers::debounce(
                &pending,
                |pending| &pending.timer,
                TEXT_SIZE_SETTLE,
                move |_| {
                    drop(pending_until_fired);
                    ctx.prefs.notify_in_force();
                },
            );
        }
    ));

    // Split view is here rather than under Accessibility because it is about
    // where the conversation is drawn. What it buys is a keyboard promise: a
    // window of its own is the only container Tab cannot leave, so nothing
    // outside the conversation is reachable until Escape closes it.
    let split_view = adw::SwitchRow::builder()
        .title(t!("settings-appearance-split-view"))
        .subtitle(t!("settings-appearance-split-view-subtitle"))
        .active(settings.split_view)
        .build();
    row.add_row(&split_view);
    split_view.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            if ctx.syncing.get() {
                return;
            }
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.split_view = on);
        }
    ));
    super::follow_preferences(
        ctx,
        &split_view,
        clone!(
            #[weak]
            scheme,
            #[weak]
            time_format,
            #[weak]
            scale,
            #[weak]
            split_view,
            move |settings: &AppSettings| {
                scheme.set_selected(position_or(
                    &ColorScheme::ALL,
                    &settings.color_scheme,
                    &ColorScheme::default(),
                ));
                time_format.set_selected(position_or(
                    &TimeFormat::ALL,
                    &settings.time_format,
                    &TimeFormat::default(),
                ));
                scale.set_value(settings.font_scale);
                split_view.set_active(settings.split_view);
            }
        ),
    );

    row
}

pub(super) fn accessibility(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "accessibility-and-behaviour",
        &t!("settings-accessibility-title"),
        &t!("settings-accessibility-subtitle"),
    )
    .with_icon(&["preferences-desktop-accessibility-symbolic"], 5);
    let settings = ctx.prefs.get();

    let verbosity_labels: Vec<String> = Verbosity::ALL.iter().map(|v| v.label()).collect();
    let verbosity_labels: Vec<&str> = verbosity_labels.iter().map(String::as_str).collect();
    let (verbosity_row, verbosity) = super::choice_row(
        &t!("settings-accessibility-announcements"),
        &t!("settings-accessibility-announcements-subtitle"),
        &verbosity_labels,
        position_or(&Verbosity::ALL, &settings.verbosity, &Verbosity::default()),
    );
    row.add_row(verbosity_row.widget());
    verbosity.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(value) = Verbosity::ALL.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.verbosity = value);
            // Announced as urgent so it is heard even when the new tier would
            // otherwise silence it.
            ctx.announcer.announce(
                Class::Urgent,
                &t!(
                    "settings-accessibility-announcements-changed",
                    level = value.label()
                ),
            );
        }
    ));

    let enter = adw::SwitchRow::builder()
        .title(t!("settings-accessibility-enter-sends"))
        .subtitle(t!("settings-accessibility-enter-sends-subtitle"))
        .active(settings.send_by_enter)
        .build();
    row.add_row(&enter);
    enter.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            if ctx.syncing.get() {
                return;
            }
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.send_by_enter = on);
        }
    ));

    // The rate a voice message *starts* at. Shift+Left/Right still change the
    // one in hand; that is deliberately not written back here, because a rate
    // picked for one long message is not a decision about every future one.
    let speed_labels: Vec<String> = PLAYBACK_SPEEDS
        .iter()
        .map(|s| tg_summary::playback_speed_label(*s))
        .collect();
    let speed_refs: Vec<&str> = speed_labels.iter().map(String::as_str).collect();
    let (speed_row, speed) = super::choice_row(
        &t!("settings-accessibility-voice-speed"),
        &t!("settings-accessibility-voice-speed-subtitle"),
        &speed_refs,
        position_or(
            &PLAYBACK_SPEEDS,
            &nearest_playback_speed(settings.voice_playback_speed),
            &AppSettings::default().voice_playback_speed,
        ),
    );
    row.add_row(speed_row.widget());
    speed.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(value) = PLAYBACK_SPEEDS.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs
                .update(|settings| settings.voice_playback_speed = value);
            ctx.announcer
                .announce(Class::Info, &tg_summary::playback_speed_announcement(value));
        }
    ));

    let mark_read = adw::SwitchRow::builder()
        .title(t!("settings-accessibility-mark-read"))
        .subtitle(t!("settings-accessibility-mark-read-subtitle"))
        .active(settings.mark_read_on_scroll)
        .build();
    row.add_row(&mark_read);
    mark_read.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            if ctx.syncing.get() {
                return;
            }
            let on = switch.is_active();
            ctx.prefs
                .update(|settings| settings.mark_read_on_scroll = on);
        }
    ));
    super::follow_preferences(
        ctx,
        &mark_read,
        clone!(
            #[weak]
            verbosity,
            #[weak]
            enter,
            #[weak]
            speed,
            #[weak]
            mark_read,
            move |settings: &AppSettings| {
                verbosity.set_selected(position_or(
                    &Verbosity::ALL,
                    &settings.verbosity,
                    &Verbosity::default(),
                ));
                enter.set_active(settings.send_by_enter);
                speed.set_selected(position_or(
                    &PLAYBACK_SPEEDS,
                    &nearest_playback_speed(settings.voice_playback_speed),
                    &AppSettings::default().voice_playback_speed,
                ));
                mark_read.set_active(settings.mark_read_on_scroll);
            }
        ),
    );

    row
}

pub(super) fn about(ctx: &Rc<Ctx>) -> Category {
    // "Lingram" and the version are data; only the sentence around them is
    // wording.
    let row = category(
        "about",
        &t!("settings-about-title"),
        concat!("Lingram ", env!("CARGO_PKG_VERSION")),
    )
    .with_icon(&["help-about-symbolic"], 4);
    row.add_row(&action_row(
        "Lingram",
        &t!(
            "settings-about-version",
            version = env!("CARGO_PKG_VERSION")
        ),
    ));
    // The file really in use, not where it usually is: the data directory
    // follows `XDG_DATA_HOME`, and the user reading this is usually about to
    // go and look at it. Preferences held only in memory have no file: said
    // so, rather than a row with nothing after its name.
    let file = match ctx.prefs.file() {
        Some(file) => file.display().to_string(),
        None => t!("settings-about-settings-file-none"),
    };
    row.add_row(&action_row(&t!("settings-about-settings-file"), &file));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picker_falls_back_to_the_default_entry_wherever_it_is() {
        assert_eq!(
            position_or(&Verbosity::ALL, &Verbosity::Verbose, &Verbosity::default()),
            2
        );
        // A value the list lacks lands on the default, found by value.
        assert_eq!(position_or(&[3, 1, 2], &9, &1), 1);
        assert_eq!(position_or(&PLAYBACK_SPEEDS, &9.0, &1.0), 3);
        // With neither there, the first entry.
        assert_eq!(position_or(&[3, 1, 2], &9, &8), 0);
    }
}
