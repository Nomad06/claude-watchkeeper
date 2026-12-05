//! Quiet hours and quiet days, read once: `quiet_hours` and `quiet_all_day`.

use crate::config::Config;
use crate::localtime::Tm;
use crate::settings::{parse_quiet, parse_weekdays};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Quiet {
    /// `(from, to)` hours, 0-24; `None` is never quiet.
    pub hours: Option<(u32, u32)>,
    /// Index 0 is Sunday.
    pub days: [bool; 7],
}

impl Quiet {
    pub fn from_cfg(cfg: &Config) -> Quiet {
        Quiet {
            hours: cfg.get("quiet_hours").and_then(parse_quiet),
            days: cfg
                .get("quiet_all_day")
                .and_then(parse_weekdays)
                .unwrap_or([false; 7]),
        }
    }

    /// `in_quiet_hours` in `dispatch.sh`, or a quiet weekday.
    pub fn at(&self, tm: &Tm) -> bool {
        if self.days.get(tm.weekday as usize).copied().unwrap_or(false) {
            return true;
        }
        match self.hours {
            Some((from, to)) if from <= to => tm.hour >= from && tm.hour < to,
            Some((from, to)) => tm.hour >= from || tm.hour < to,
            None => false,
        }
    }

    /// The first full hour after `at` that isn't quiet, up to 8 days ahead.
    /// `None` when `at` isn't quiet (or nothing within 8 days is free).
    pub fn end_after(&self, at: i64, local: &dyn Fn(i64) -> Tm) -> Option<i64> {
        let tm = local(at);
        if !self.at(&tm) {
            return None;
        }
        let mut t = at - i64::from(tm.minute) * 60 - i64::from(tm.second) + 3600;
        for _ in 0..8 * 24 {
            if !self.at(&local(t)) {
                return Some(t);
            }
            t += 3600;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localtime::utc;

    fn q(text: &str) -> Quiet {
        Quiet::from_cfg(&Config::parse(text))
    }

    #[test]
    fn hours_wrap_and_edges() {
        let night = q("quiet_hours=22-8");
        assert!(night.at(&utc(1765180800 - 3600))); // 07:00
        assert!(!night.at(&utc(1765180800))); // 08:00
        assert!(night.at(&utc(1765180800 + 14 * 3600))); // 22:00
        assert!(!night.at(&utc(1765180800 + 13 * 3600)));
        let day = q("quiet_hours=8-17");
        assert!(day.at(&utc(1765180800)) && !day.at(&utc(1765180800 + 9 * 3600)));
    }

    #[test]
    fn equal_hours_and_bad_values_are_never_quiet() {
        for t in [
            "quiet_hours=8-8",
            "quiet_hours=22:30-8",
            "quiet_hours=x",
            "",
        ] {
            assert!(!q(t).at(&utc(1765180800)), "{t}");
        }
        assert!(!q("quiet_all_day=sat,xyz").at(&utc(1765022400)));
    }

    #[test]
    fn hour_24_ends() {
        assert!(q("quiet_hours=0-24").at(&utc(1765180800 + 15 * 3600 + 3599)));
        assert!(q("quiet_hours=20-24").at(&utc(1765180800 + 15 * 3600)));
        assert!(!q("quiet_hours=20-24").at(&utc(1765180800 + 17 * 3600)));
        assert!(q("quiet_hours=24-8").at(&utc(1765180800 - 1)));
        assert!(!q("quiet_hours=24-8").at(&utc(1765180800 + 3600)));
    }

    #[test]
    fn end_after_finds_first_free_hour() {
        let sat_noon = 1765022400;
        let days = q("quiet_all_day=sat,sun");
        assert_eq!(days.end_after(sat_noon, &utc), Some(1765152000)); // Monday 00:00
        let both = q("quiet_all_day=sat,sun\nquiet_hours=22-8");
        assert_eq!(both.end_after(sat_noon, &utc), Some(1765180800)); // Monday 08:00
        assert_eq!(days.end_after(1765180800, &utc), None);
        assert_eq!(q("quiet_hours=0-24").end_after(sat_noon, &utc), None);
        assert_eq!(
            q("quiet_hours=22-8").end_after(1765180800 - 1800, &utc),
            Some(1765180800)
        );
    }

    #[test]
    fn end_after_across_a_daylight_saving_shift() {
        // A zone that is UTC-5 until 2026-03-08 07:00 UTC, then UTC-4.
        let shift = 1_772_953_200;
        let local = |t: i64| utc(t - if t < shift { 5 } else { 4 } * 3600);
        let night = q("quiet_hours=22-8");
        let eight_edt = 1_772_971_200; // 08:00 local (12:00 UTC), after the shift
                                       // 01:30 local before the shift (06:30 UTC) and 03:30 after it (07:30 UTC).
        assert_eq!(night.end_after(shift - 1800, &local), Some(eight_edt));
        assert_eq!(night.end_after(shift + 1800, &local), Some(eight_edt));
        // 21:00 local the evening before is not quiet; 22:30 is, and ends at 08:00.
        assert_eq!(night.end_after(shift - 5 * 3600, &local), None);
        assert_eq!(night.end_after(shift - 12600, &local), Some(eight_edt));
        // The hour after the shift is 03:00 local, then 08:00 is 5 hours later.
        assert_eq!(local(eight_edt).hour, 8);
        assert_eq!(local(eight_edt - 3600).hour, 7);
    }
}
