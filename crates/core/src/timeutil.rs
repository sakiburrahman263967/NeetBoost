//! Minimal date/time helpers (no chrono): UTC civil conversion + local offset via libc.

/// (year, month, day, hour, minute) for a unix timestamp shifted by `offset` seconds.
pub fn civil(ts: i64, offset: i64) -> (i32, u32, u32, u32, u32) {
    let t = ts + offset;
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (if m <= 2 { y + 1 } else { y }) as i32;
    (y, m, d, (secs / 3600) as u32, ((secs % 3600) / 60) as u32)
}

/// "12-09 09:06"
pub fn fmt_ts(ts: i64, offset: i64) -> String {
    let (_, m, d, h, mi) = civil(ts, offset);
    format!("{m:02}-{d:02} {h:02}:{mi:02}")
}

/// "2026-12-09"
pub fn date_of(ts: i64, offset: i64) -> String {
    let (y, m, d, _, _) = civil(ts, offset);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn hour_of(ts: i64, offset: i64) -> usize {
    civil(ts, offset).3 as usize
}

/// Seconds east of UTC for the device's current local time zone.
pub fn local_offset(ts: i64) -> i64 {
    let t: libc::time_t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(civil(0, 0), (1970, 1, 1, 0, 0));
        assert_eq!(civil(951_782_400, 0), (2000, 2, 29, 0, 0)); // leap day
        assert_eq!(civil(1_765_184_760, 0), (2025, 12, 8, 9, 6));
        assert_eq!(date_of(1_765_184_760, 6 * 3600), "2025-12-08");
        assert_eq!(fmt_ts(1_765_184_760, 6 * 3600), "12-08 15:06");
        assert_eq!(hour_of(1_765_184_760, 18 * 3600), 3); // 09:06 UTC + 18h = 03:06 next day
        assert_eq!(civil(-1, 0), (1969, 12, 31, 23, 59));
    }

    #[test]
    fn local_offset_in_range() {
        assert!((-14 * 3600..=14 * 3600).contains(&local_offset(1_765_184_760)));
    }
}
