//! Calendar fields for an epoch time: local (libc) or UTC (pure).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tm {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 is Sunday.
    pub weekday: u32,
}

/// Local time of `at`, or `None` when the C library can't convert it.
pub fn local(at: i64) -> Option<Tm> {
    let t = at as libc::time_t;
    // SAFETY: tm is plain data; localtime_r writes only into it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm).is_null() } {
        return None;
    }
    Some(Tm {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        weekday: tm.tm_wday as u32,
    })
}

/// UTC time of `at` (days-from-civil, no libc).
pub fn utc(at: i64) -> Tm {
    let days = at.div_euclid(86400);
    let secs = at.rem_euclid(86400) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    Tm {
        year,
        month,
        day,
        hour: secs / 3600,
        minute: secs % 3600 / 60,
        second: secs % 60,
        weekday: (days + 4).rem_euclid(7) as u32,
    }
}

/// The local day of `at` as `YYYY-MM-DD`; the UTC day when the C library
/// can't convert.
pub fn local_day(at: i64) -> String {
    ymd(&local(at).unwrap_or_else(|| utc(at)))
}

/// `YYYY-MM-DD`
pub fn ymd(tm: &Tm) -> String {
    format!("{:04}-{:02}-{:02}", tm.year, tm.month, tm.day)
}

/// `HH:MM`
pub fn hm(tm: &Tm) -> String {
    format!("{:02}:{:02}", tm.hour, tm.minute)
}

/// `YYYYMMDD`
pub fn ymd_compact(tm: &Tm) -> String {
    format!("{:04}{:02}{:02}", tm.year, tm.month, tm.day)
}

/// `HH:MM`
pub fn hhmm(tm: &Tm) -> String {
    format!("{:02}:{:02}", tm.hour, tm.minute)
}

/// `Day D Mon` (e.g. `Fri 4 Dec`).
pub fn short_day_date(tm: &Tm) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = DAYS.get(tm.weekday as usize).copied().unwrap_or("Sun");
    let mo = MONTHS
        .get(tm.month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Jan");
    format!("{wd} {} {mo}", tm.day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_matches_known_dates() {
        let t = utc(0);
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute, t.second, t.weekday),
            (1970, 1, 1, 0, 0, 0, 4)
        );
        let t = utc(1764847920);
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute, t.second, t.weekday),
            (2025, 12, 4, 11, 32, 0, 4)
        );
    }

    #[test]
    fn ymd_strings() {
        assert_eq!(ymd(&utc(0)), "1970-01-01");
        assert_eq!(ymd_compact(&utc(0)), "19700101");
        assert_eq!(ymd(&utc(1764847920)), "2025-12-04");
        assert_eq!(ymd_compact(&utc(1764847920)), "20251204");
        assert_eq!(hm(&utc(1764847920)), "11:32");
        assert_eq!(hm(&utc(0)), "00:00");
    }

    #[test]
    fn utc_handles_leap_days_and_negative_times() {
        assert_eq!(ymd(&utc(951_782_400)), "2000-02-29");
        assert_eq!(ymd(&utc(-1)), "1969-12-31");
    }

    #[test]
    fn hhmm_and_short_day_date_format() {
        let tm = utc(1764847920);
        assert_eq!(hhmm(&tm), "11:32");
        assert_eq!(short_day_date(&tm), "Thu 4 Dec");
        let fri = utc(1764847920 + 86_400);
        assert_eq!(short_day_date(&fri), "Fri 5 Dec");
    }
}
