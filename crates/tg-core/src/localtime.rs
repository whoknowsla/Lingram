//! Calendar arithmetic in the process time zone.
//!
//! The only place in the workspace that calls libc. `localtime_r` is the
//! canonical answer to "what day/hour is this timestamp here" without taking
//! a chrono dependency, and confining the `unsafe` code to this module keeps
//! the history window and the whole summary layer in safe Rust. The locale's
//! 12- or 24-hour clock ([`HourCycle::of_locale`]) is asked here for the
//! same reason.
//!
//! Unix only, like the client: `localtime_r` is POSIX, and `tm_gmtoff` is
//! the extension glibc, musl and the BSDs all carry. A target without them
//! fails to build here, by name, rather than computing a wrong date.

/// A unix timestamp broken down in the local time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Full year (`tm_year + 1900`).
    pub year: i64,
    /// Month of the year, 1–12.
    pub month: u32,
    /// Day of the month, 1–31.
    pub day: i64,
    /// Hour of the local day, 0–23.
    pub hour: i64,
    /// Minute of the hour, 0–59.
    pub minute: i64,
    /// Seconds east of UTC at that instant, daylight saving included.
    pub utc_offset_secs: i64,
}

/// Breaks a unix timestamp down locally, or `None` when the C library cannot
/// (an out-of-range timestamp, a broken `TZ`).
pub fn local_time(unix: i64) -> Option<LocalTime> {
    // Checked, not cast: where `time_t` is 32 bits a cast would wrap an
    // out-of-range timestamp into a different, plausible instant. Widening
    // first keeps the conversion fallible whatever width `time_t` has.
    let t = libc::time_t::try_from(i128::from(unix)).ok()?;
    // SAFETY: `libc::tm` is plain old data — integers, and on glibc a
    // `tm_zone` pointer, for which null is a valid value — so the all-zero
    // bit pattern is a valid `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers come from live locals that outlive the call;
    // `localtime_r` reads `t` and writes only into `tm`. The reentrant form
    // uses no shared result buffer, but it does read the process's time zone
    // state (and `TZ` from the environment), which `setenv` or `tzset` on
    // another thread would race — as would any other `getenv` in the
    // process. This process never sets `TZ` and changes its environment only
    // before any thread exists (`tg-gtk`'s `choose_language`); the
    // workspace's `clippy.toml` refuses every other `std::env::set_var` and
    // `remove_var`, so a new one cannot be added without saying why it is
    // sound.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    // A `c_long`: 32 bits on 32-bit targets, where this widens it, and never
    // more than 64, so the conversion is lossless everywhere.
    let utc_offset: libc::c_long = tm.tm_gmtoff;
    // Fields no calendar has are an answer the C library could not give;
    // they are refused like its other failures, not bent into a date.
    let in_range = |value: libc::c_int, range: std::ops::RangeInclusive<libc::c_int>| {
        range.contains(&value).then_some(value)
    };
    Some(LocalTime {
        year: 1900 + i64::from(tm.tm_year),
        month: in_range(tm.tm_mon, 0..=11)?.unsigned_abs() + 1,
        day: i64::from(in_range(tm.tm_mday, 1..=31)?),
        hour: i64::from(in_range(tm.tm_hour, 0..=23)?),
        minute: i64::from(in_range(tm.tm_min, 0..=59)?),
        utc_offset_secs: utc_offset as i64,
    })
}

/// Which clock a time of day is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HourCycle {
    /// "2:05 PM".
    Twelve,
    /// "14:05".
    TwentyFour,
}

impl HourCycle {
    /// The clock the system uses. `desktop` is the one chosen in the
    /// desktop's own settings, as GNOME stores it (`12h` or `24h`), and is
    /// `None` when nothing was chosen there; `locale` is then the answer
    /// ([`HourCycle::of_locale`]).
    pub fn of_system(desktop: Option<&str>, locale: HourCycle) -> HourCycle {
        match desktop {
            Some("12h") => HourCycle::Twelve,
            Some("24h") => HourCycle::TwentyFour,
            _ => locale,
        }
    }

    /// The clock of the user's locale (`LC_ALL`, `LC_TIME`, `LANG`): what
    /// `date` and every program following the locale write times in. The
    /// 24-hour clock when the locale is not installed, as the C library
    /// itself falls back to.
    pub fn of_locale() -> HourCycle {
        // A locale object of its own rather than the process's: this does
        // not depend on GTK having called `setlocale` yet, nor race one.
        //
        // SAFETY: the name is a NUL-terminated literal, "" meaning the
        // environment's locale, and a null base asks for a new object.
        let locale =
            unsafe { libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut()) };
        if locale.is_null() {
            return HourCycle::TwentyFour;
        }
        // SAFETY: `locale` is the valid object just made. The answer is a
        // NUL-terminated string that belongs to it, read here before it is
        // freed and not kept.
        let cycle = unsafe {
            let format = libc::nl_langinfo_l(libc::T_FMT, locale);
            if format.is_null() {
                HourCycle::TwentyFour
            } else {
                HourCycle::of_format(&std::ffi::CStr::from_ptr(format).to_string_lossy())
            }
        };
        // SAFETY: made above, freed once, and nothing borrowed from it is
        // left.
        unsafe { libc::freelocale(locale) };
        cycle
    }

    /// The clock a `strftime` time format writes: 12-hour when it asks for
    /// a 12-hour hour (`%I`, `%l`) or for the locale's time with AM or PM
    /// (`%r`), past any flag, width or modifier (`%-I`, `%OI`).
    fn of_format(format: &str) -> HourCycle {
        let mut chars = format.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                continue;
            }
            let conversion = chars.find(|c| {
                !matches!(c, '-' | '_' | '^' | '#' | '+' | 'E' | 'O') && !c.is_ascii_digit()
            });
            if matches!(conversion, Some('I' | 'l' | 'r')) {
                return HourCycle::Twelve;
            }
        }
        HourCycle::TwentyFour
    }
}

/// The local UTC offset at `unix`, falling back to UTC when the C library
/// cannot say. A day ordinal is still needed to place a date separator, and
/// UTC's is at most a day off; there is nothing better to fall back on.
fn offset_or_utc(unix: i64) -> i64 {
    local_time(unix).map_or(0, |local| local.utc_offset_secs)
}

/// Local calendar day for a unix timestamp, as a day ordinal. In UTC when the
/// local time zone cannot answer (see [`local_time`]).
pub fn local_day(unix: i64) -> i64 {
    unix.saturating_add(offset_or_utc(unix)).div_euclid(86400)
}

/// The local noon of a day ordinal, the safe instant to name a calendar date
/// from: midnight can fall inside a daylight-saving jump.
///
/// UTC noon of the ordinal, moved back by the local offset. Without that,
/// from UTC+12 eastwards UTC noon is already the next local day, and every
/// date named from an ordinal came out a day late. In UTC when the local
/// time zone cannot answer, like [`local_day`].
pub fn midday_of(day: i64) -> i64 {
    midday_with(day, offset_or_utc)
}

/// [`midday_of`] for any zone, given its offset at an instant.
///
/// The offset is sampled twice: first at UTC noon, which gives an instant
/// near local noon, then at that instant. A daylight-saving change between
/// UTC noon and local noon would otherwise leave the answer an hour off
/// noon — still the right date, but not the instant this promises.
fn midday_with(day: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
    let utc_noon = day.saturating_mul(86400).saturating_add(12 * 3600);
    let near_noon = utc_noon.saturating_sub(offset_at(utc_noon));
    utc_noon.saturating_sub(offset_at(near_noon))
}

/// Now, as unix seconds. Seven surfaces render a relative time and none of
/// them may read the clock differently: `tg-summary` takes the instant as an
/// argument precisely so there is one place that answers "what time is it".
///
/// A clock set before 1970 reads as the negative instant it is, not as the
/// epoch itself: every relative time would otherwise be measured from a
/// moment the clock never showed.
pub fn now_unix() -> i64 {
    let seconds =
        |duration: std::time::Duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => seconds(since),
        Err(before) => -seconds(before.duration()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_is_after_the_2020s_began() {
        assert!(now_unix() > 1_577_836_800);
    }

    #[test]
    fn a_day_ordinal_names_the_same_date_it_came_from() {
        let day = local_day(1_700_000_000);
        let noon = local_time(midday_of(day)).expect("local noon");
        assert_eq!(local_day(midday_of(day)), day);
        assert!((1..=12).contains(&noon.month));
        assert!((1..=31).contains(&noon.day));
    }

    /// A clock change between UTC noon and local noon moves the offset under
    /// the first sample; the answer is still local noon, not an hour off it.
    #[test]
    fn midday_is_local_noon_across_a_clock_change() {
        const HOUR: i64 = 3600;
        let day = 19_675;
        let utc_noon = day * 86400 + 12 * HOUR;
        // UTC-5 until two hours after UTC noon, UTC-4 from then on.
        let change = utc_noon + 2 * HOUR;
        let offset = |unix: i64| if unix < change { -5 * HOUR } else { -4 * HOUR };
        let midday = midday_with(day, offset);
        let local_seconds = midday + offset(midday);
        assert_eq!(local_seconds.div_euclid(86400), day);
        assert_eq!(local_seconds.rem_euclid(86400), 12 * HOUR);

        // Without a change both samples agree, east and west of Greenwich.
        for hours in [-11, -5, 0, 5, 13, 14] {
            let midday = midday_with(day, |_| hours * HOUR);
            assert_eq!(midday + hours * HOUR, utc_noon, "UTC{hours:+}");
        }
    }

    /// The formats are glibc's own `T_FMT` values: American, Indian,
    /// Burmese (alternative digits), then British, Turkish, Persian.
    #[test]
    fn a_locales_time_format_says_which_clock_it_uses() {
        for twelve in ["%r", "%I:%M:%S  %p", "%OI:%OM:%OS %p", "%-l:%M %P"] {
            assert_eq!(HourCycle::of_format(twelve), HourCycle::Twelve, "{twelve}");
        }
        for twenty_four in [
            "%T",
            "%H:%M:%S",
            "%OH:%OM:%OS",
            "%k.%M",
            "",
            "%%I %H",
            "I r l",
        ] {
            assert_eq!(
                HourCycle::of_format(twenty_four),
                HourCycle::TwentyFour,
                "{twenty_four}"
            );
        }
    }

    /// A clock chosen on the desktop is the user's own answer; the locale is
    /// only its region's habit.
    #[test]
    fn the_desktops_chosen_clock_wins_over_the_locales() {
        use HourCycle::{Twelve, TwentyFour};
        assert_eq!(HourCycle::of_system(Some("12h"), TwentyFour), Twelve);
        assert_eq!(HourCycle::of_system(Some("24h"), Twelve), TwentyFour);
        for unsaid in [None, Some(""), Some("something newer")] {
            assert_eq!(HourCycle::of_system(unsaid, Twelve), Twelve);
            assert_eq!(HourCycle::of_system(unsaid, TwentyFour), TwentyFour);
        }
    }

    /// Public, and fed timestamps from the network: an extreme one must give
    /// an answer, not overflow.
    #[test]
    fn extreme_inputs_saturate_rather_than_overflow() {
        for unix in [i64::MIN, i64::MAX] {
            let _ = local_day(unix);
            let _ = local_time(unix);
        }
        for day in [i64::MIN, i64::MAX] {
            let _ = midday_of(day);
        }
    }
}
