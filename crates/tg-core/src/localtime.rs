//! Calendar arithmetic in the process time zone.
//!
//! The only place in the workspace that calls libc. `localtime_r` is the
//! canonical answer to "what day/hour is this timestamp here" without taking
//! a chrono dependency, and confining the single `unsafe` block to this
//! module keeps the history window and the whole summary layer in safe Rust.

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
    let t = unix as libc::time_t;
    // SAFETY: `localtime_r` writes only into `tm`, which is a valid,
    // fully-initialized `libc::tm` for the duration of the call, and reads
    // `t` by pointer for the same duration. The reentrant form touches no
    // shared buffer, so this is sound from any thread.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some(LocalTime {
        year: 1900 + i64::from(tm.tm_year),
        month: tm.tm_mon.clamp(0, 11) as u32 + 1,
        day: i64::from(tm.tm_mday),
        hour: i64::from(tm.tm_hour),
        minute: i64::from(tm.tm_min),
        utc_offset_secs: tm.tm_gmtoff,
    })
}

/// Local calendar day for a unix timestamp, as a day ordinal.
pub fn local_day(unix: i64) -> i64 {
    let offset = local_time(unix).map_or(0, |local| local.utc_offset_secs);
    (unix + offset).div_euclid(86400)
}

/// The local noon of a day ordinal, the safe instant to name a calendar date
/// from: midnight can fall inside a daylight-saving jump.
///
/// UTC noon of the ordinal, moved back by the local offset there. Without
/// that, from UTC+12 eastwards UTC noon is already the next local day, and
/// every date named from an ordinal came out a day late.
pub fn midday_of(day: i64) -> i64 {
    let utc_noon = day * 86400 + 12 * 3600;
    let offset = local_time(utc_noon).map_or(0, |local| local.utc_offset_secs);
    utc_noon - offset
}

/// Now, as unix seconds. Seven surfaces render a relative time and none of
/// them may read the clock differently: `tg-summary` takes the instant as an
/// argument precisely so there is one place that answers "what time is it".
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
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
}
