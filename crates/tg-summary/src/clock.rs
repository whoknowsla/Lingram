//! The clock: how a time of day is written, on the 12-hour or the 24-hour
//! clock.
//!
//! Every sentence and column that says an hour gets it here, so one screen
//! can never mix the two, and what is read out is what is shown.
//!
//! The clock in force is one value for the process, like the interface
//! language (`tg_i18n`): it is the reader's habit, not a fact about any one
//! message, and handing it to every narration would only make it possible
//! to forget. Unlike the language it may change while Lingram runs;
//! whoever changes it redraws what is on screen (`tg-gtk`'s `clock.rs`).

use std::sync::atomic::{AtomicBool, Ordering};

use tg_core::localtime::{local_time, HourCycle};
use tg_i18n::t;

/// Whether the clock in force is the 12-hour one. The 24-hour clock until
/// [`set_hour_cycle`] says otherwise.
static TWELVE_HOUR: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    /// A per-thread override: tests share the process, and with it the value
    /// above, with every other test running beside them.
    static OVERRIDE: std::cell::Cell<Option<HourCycle>> = const { std::cell::Cell::new(None) };
}

/// Puts `cycle` in force for every time written from now on.
pub fn set_hour_cycle(cycle: HourCycle) {
    TWELVE_HOUR.store(cycle == HourCycle::Twelve, Ordering::Relaxed);
}

/// The clock in force.
pub fn hour_cycle() -> HourCycle {
    #[cfg(test)]
    if let Some(cycle) = OVERRIDE.with(std::cell::Cell::get) {
        return cycle;
    }
    if TWELVE_HOUR.load(Ordering::Relaxed) {
        HourCycle::Twelve
    } else {
        HourCycle::TwentyFour
    }
}

/// The hour and minute of `unix` in the local time zone.
pub(crate) fn format_clock(unix: i64) -> String {
    let (h, m) = local_time(unix).map_or((0, 0), |local| (local.hour, local.minute));
    clock(hour_cycle(), h, m, None)
}

/// A time of day on `cycle`'s clock, to the minute, or to the second when
/// one is given.
pub(crate) fn clock(cycle: HourCycle, hour: i64, minute: i64, second: Option<i64>) -> String {
    let minute = format!("{minute:02}");
    let second = second.map(|second| format!("{second:02}"));
    match cycle {
        HourCycle::TwentyFour => match second {
            Some(second) => format!("{hour:02}:{minute}:{second}"),
            None => format!("{hour:02}:{minute}"),
        },
        HourCycle::Twelve => {
            let period = if hour < 12 { "am" } else { "pm" };
            // Midnight and noon are both twelve on this clock.
            let hour = match hour % 12 {
                0 => 12,
                hour => hour,
            };
            match second {
                Some(second) => t!(
                    "chats-clock-twelve-hour-seconds",
                    period = period,
                    hour = hour,
                    minute = minute,
                    second = second
                ),
                None => t!(
                    "chats-clock-twelve-hour",
                    period = period,
                    hour = hour,
                    minute = minute
                ),
            }
        }
    }
}

/// Runs `f` with `cycle` in force on this thread only, so a test can read a
/// sentence on the 12-hour clock beside tests reading the 24-hour one.
#[cfg(test)]
pub(crate) fn with_hour_cycle<R>(cycle: HourCycle, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<HourCycle>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(OVERRIDE.with(|cell| cell.replace(Some(cycle))));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;
    use HourCycle::{Twelve, TwentyFour};

    /// Midnight and noon are both twelve, and neither is ever "0:05".
    #[test]
    fn the_twelve_hour_clock_turns_at_midnight_and_noon() {
        for (hour, minute, said) in [
            (0, 5, "12:05 AM"),
            (1, 0, "1:00 AM"),
            (11, 59, "11:59 AM"),
            (12, 0, "12:00 PM"),
            (14, 5, "2:05 PM"),
            (23, 59, "11:59 PM"),
        ] {
            assert_eq!(clock(Twelve, hour, minute, None), said);
        }
        assert_eq!(clock(Twelve, 0, 5, Some(7)), "12:05:07 AM");
        assert_eq!(clock(Twelve, 14, 5, Some(7)), "2:05:07 PM");
    }

    #[test]
    fn the_twenty_four_hour_clock_keeps_two_digits() {
        assert_eq!(clock(TwentyFour, 0, 5, None), "00:05");
        assert_eq!(clock(TwentyFour, 14, 5, None), "14:05");
        assert_eq!(clock(TwentyFour, 9, 5, Some(7)), "09:05:07");
    }

    /// Turkish puts the half of the day first.
    #[test]
    fn turkish_names_the_half_of_the_day_before_the_hour() {
        tg_i18n::with_language("tr", || {
            assert_eq!(clock(Twelve, 0, 5, None), "ÖÖ 12:05");
            assert_eq!(clock(Twelve, 14, 5, None), "ÖS 2:05");
            assert_eq!(clock(Twelve, 14, 5, Some(7)), "ÖS 2:05:07");
            assert_eq!(clock(TwentyFour, 14, 5, None), "14:05");
        });
    }

    /// Everything that says an hour follows the clock in force: narrations,
    /// the list's time column, the bubble's corner and the exact times.
    #[test]
    fn every_surface_follows_the_clock_in_force() {
        // Local noon, so the hour is the same in every time zone.
        let noon = tg_core::localtime::midday_of(19_675);
        let surfaces = || {
            [
                crate::relative_time(noon, noon),
                crate::relative_time(noon, noon + 86_400),
                crate::chat_row_time(noon, noon),
                crate::bubble_time(noon, false),
                crate::bubble_time(noon, true),
                crate::exact_time(noon),
            ]
        };
        assert_eq!(
            with_hour_cycle(Twelve, surfaces),
            [
                "at 12:00 PM",
                "yesterday at 12:00 PM",
                "12:00 PM",
                "12:00 PM",
                "edited 12:00 PM",
                "2023-11-14 12:00:00 PM",
            ]
        );
        assert_eq!(
            with_hour_cycle(TwentyFour, surfaces),
            [
                "at 12:00",
                "yesterday at 12:00",
                "12:00",
                "12:00",
                "edited 12:00",
                "2023-11-14 12:00:00",
            ]
        );
    }
}
