//! Pure calendar recurrence evaluation (`daily`, `weekdays`, `weekly`, `monthly`).

use chrono::{Datelike, NaiveDate, Weekday};

/// Parsed `repeat:<rule>` schedule specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatRule {
    /// Every calendar day.
    Daily,
    /// Monday through Friday.
    Weekdays,
    /// Once per week on the specified weekday (`weekly` defaults to Monday).
    Weekly(Weekday),
    /// Once per month on the specified day-of-month (`monthly` defaults to 1, clamped to month length).
    Monthly(u32),
}

/// Parse a `repeat:` value string into a [`RepeatRule`].
///
/// Supported formats:
/// - `daily`
/// - `weekdays`
/// - `weekly` or `weekly:<mon|tue|wed|thu|fri|sat|sun>`
/// - `monthly` or `monthly:<1..=31>`
pub fn parse_repeat_rule(rule: &str) -> Option<RepeatRule> {
    let lower = rule.trim().to_ascii_lowercase();
    if lower == "daily" {
        return Some(RepeatRule::Daily);
    }
    if lower == "weekdays" {
        return Some(RepeatRule::Weekdays);
    }
    if lower == "weekly" {
        return Some(RepeatRule::Weekly(Weekday::Mon));
    }
    if let Some(day) = lower.strip_prefix("weekly:") {
        let wd = match day.trim() {
            "mon" | "monday" => Weekday::Mon,
            "tue" | "tuesday" => Weekday::Tue,
            "wed" | "wednesday" => Weekday::Wed,
            "thu" | "thursday" => Weekday::Thu,
            "fri" | "friday" => Weekday::Fri,
            "sat" | "saturday" => Weekday::Sat,
            "sun" | "sunday" => Weekday::Sun,
            _ => return None,
        };
        return Some(RepeatRule::Weekly(wd));
    }
    if lower == "monthly" {
        return Some(RepeatRule::Monthly(1));
    }
    if let Some(dom) = lower.strip_prefix("monthly:") {
        let day: u32 = dom.trim().parse().ok()?;
        if (1..=31).contains(&day) {
            return Some(RepeatRule::Monthly(day));
        }
        return None;
    }
    None
}

/// Return the number of days in `(year, month)`.
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
            if is_leap { 29 } else { 28 }
        }
        _ => 30,
    }
}

/// Determine whether a recurring template with `rule` should spawn an instance on `today`,
/// given `last_spawn_date`.
pub fn should_spawn(rule: &str, today: NaiveDate, last_spawn_date: Option<NaiveDate>) -> bool {
    if last_spawn_date.is_some_and(|d| d >= today) {
        return false;
    }

    let Some(parsed) = parse_repeat_rule(rule) else {
        return false;
    };

    match parsed {
        RepeatRule::Daily => true,
        RepeatRule::Weekdays => !matches!(today.weekday(), Weekday::Sat | Weekday::Sun),
        RepeatRule::Weekly(target_wd) => {
            if today.weekday() != target_wd {
                return false;
            }
            !last_spawn_date.is_some_and(|d| d.iso_week() == today.iso_week())
        }
        RepeatRule::Monthly(target_day) => {
            let effective_day = target_day.min(days_in_month(today.year(), today.month()));
            if today.day() != effective_day {
                return false;
            }
            !last_spawn_date.is_some_and(|d| d.year() == today.year() && d.month() == today.month())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn daily_spawns_once_per_day() {
        let today = d(2026, 12, 16);
        assert!(should_spawn("daily", today, None));
        assert!(should_spawn("daily", today, Some(d(2026, 12, 15))));
        assert!(!should_spawn("daily", today, Some(today)));
        assert!(!should_spawn("daily", today, Some(d(2026, 12, 17))));
    }

    #[test]
    fn weekdays_skips_saturday_and_sunday() {
        // 2026-12-14 is Monday .. 2026-12-20 is Sunday.
        for day in 14..=18 {
            assert!(should_spawn("weekdays", d(2026, 12, day), None));
        }
        assert!(!should_spawn("weekdays", d(2026, 12, 19), None));
        assert!(!should_spawn("weekdays", d(2026, 12, 20), None));
    }

    #[test]
    fn weekly_matches_weekday_and_dedups_iso_week() {
        let mon = d(2026, 12, 14);
        let tue = d(2026, 12, 15);
        let fri = d(2026, 12, 18);
        let prev_mon = d(2026, 12, 7);

        assert!(should_spawn("weekly", mon, None));
        assert!(should_spawn("weekly", mon, Some(prev_mon)));
        assert!(!should_spawn("weekly", mon, Some(mon)));
        assert!(!should_spawn("weekly", tue, None));

        assert!(should_spawn("weekly:fri", fri, None));
        assert!(!should_spawn("weekly:fri", mon, None));
    }

    #[test]
    fn monthly_matches_day_and_clamps_end_of_month() {
        assert!(should_spawn("monthly", d(2026, 12, 1), None));
        assert!(!should_spawn("monthly", d(2026, 12, 2), None));
        assert!(!should_spawn(
            "monthly",
            d(2026, 12, 1),
            Some(d(2026, 12, 1))
        ));

        // 15th of month
        assert!(should_spawn("monthly:15", d(2026, 12, 15), None));
        assert!(!should_spawn("monthly:15", d(2026, 12, 16), None));

        // 31st clamped to Feb 28 (non-leap), Feb 29 (leap), Apr 30.
        assert!(should_spawn("monthly:31", d(2026, 2, 28), None));
        assert!(!should_spawn("monthly:31", d(2026, 2, 27), None));
        assert!(should_spawn("monthly:31", d(2024, 2, 29), None));
        assert!(!should_spawn("monthly:31", d(2024, 2, 28), None));
        assert!(should_spawn("monthly:31", d(2026, 4, 30), None));
        assert!(!should_spawn(
            "monthly:31",
            d(2026, 4, 30),
            Some(d(2026, 4, 1))
        ));
    }

    #[test]
    fn invalid_rule_returns_false() {
        assert!(!should_spawn("biannually", d(2026, 12, 16), None));
        assert!(!should_spawn("monthly:0", d(2026, 12, 1), None));
        assert!(!should_spawn("monthly:32", d(2026, 12, 31), None));
        assert!(!should_spawn("weekly:funday", d(2026, 12, 16), None));
    }
}
