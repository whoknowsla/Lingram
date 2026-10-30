//! Calendar arithmetic in the process time zone.
//!
//! The only place in the workspace that calls libc. `localtime_r` is the
//! canonical answer to "what day/hour is this timestamp here" without taking
//! a chrono dependency, and confining the `unsafe` code to this module keeps
//! the history window and the whole summary layer in safe Rust.

/// A unix timestamp broken down in the local time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Full year (`tm_year + 1900`).
    pub year: i64,
    /// Month of the year, 1–12.
    pub month: u32,
    /// Day of the month, 1–31.
    pub day: i64,
    pub hour: i64,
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
    // state (and, the first time, `TZ` from the environment), which
    // `setenv` or `tzset` on another thread would race. This process never
    // sets `TZ` and changes its environment only before any thread exists
    // (`tg-gtk`'s `choose_language`).
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    // A `c_long`: 32 bits on 32-bit targets, where this widens it, and never
    // more than 64, so the conversion is lossless everywhere.
    let utc_offset: libc::c_long = tm.tm_gmtoff;
    Some(LocalTime {
        year: 1900 + i64::from(tm.tm_year),
        month: tm.tm_mon.clamp(0, 11) as u32 + 1,
        day: i64::from(tm.tm_mday),
        hour: i64::from(tm.tm_hour),
        minute: i64::from(tm.tm_min),
        utc_offset_secs: utc_offset as i64,
    })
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
/// UTC noon of the ordinal, moved back by the local offset there. Without
/// that, from UTC+12 eastwards UTC noon is already the next local day, and
/// every date named from an ordinal came out a day late. In UTC when the
/// local time zone cannot answer, like [`local_day`].
pub fn midday_of(day: i64) -> i64 {
    let utc_noon = day.saturating_mul(86400).saturating_add(12 * 3600);
    utc_noon.saturating_sub(offset_or_utc(utc_noon))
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
