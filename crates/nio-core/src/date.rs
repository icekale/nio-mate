//! Local-day helpers mirroring `src/lib/date-utils.ts`, with an injected UTC offset
//! instead of reading the process time zone (`docs/rust-tauri-migration-plan.md` §4).

pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The shadow / Docker contract uses `TZ=Asia/Shanghai` (no DST).
pub const SHANGHAI_OFFSET_MS: i64 = 8 * 60 * 60 * 1000;

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year, month as u32, day as u32)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `localDayKey`: `YYYY-MM-DD` for the given epoch milliseconds and fixed UTC offset.
pub fn local_day_key(ts_ms: i64, offset_ms: i64) -> String {
    let days = (ts_ms + offset_ms).div_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `startOfLocalDay`: epoch milliseconds of local midnight for `ts_ms`.
pub fn start_of_local_day(ts_ms: i64, offset_ms: i64) -> i64 {
    let local = ts_ms + offset_ms;
    local.div_euclid(DAY_MS) * DAY_MS - offset_ms
}

/// `dayBoundsFromKey`: `[start, end)` epoch milliseconds for a `YYYY-MM-DD` key.
pub fn day_bounds_from_key(key: &str, offset_ms: i64) -> Option<(i64, i64)> {
    let mut parts = key.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let (check_year, check_month, check_day) = civil_from_days(days);
    if (check_year, check_month, check_day) != (year, month, day) {
        return None;
    }
    let start = days * DAY_MS - offset_ms;
    Some((start, start + DAY_MS))
}

/// The month `by` months after `month`, both `YYYY-MM`.
pub fn shift_month(month: &str, by: i64) -> Option<String> {
    let (year, number) = month.split_once('-')?;
    let months = year.parse::<i64>().ok()? * 12 + number.parse::<i64>().ok()? - 1 + by;
    Some(format!(
        "{:04}-{:02}",
        months.div_euclid(12),
        months.rem_euclid(12) + 1
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shanghai_day_boundaries_round_trip() {
        let june_first = 1_780_243_200_000;
        assert_eq!(local_day_key(june_first, SHANGHAI_OFFSET_MS), "2026-06-01");
        assert_eq!(
            start_of_local_day(june_first, SHANGHAI_OFFSET_MS),
            june_first
        );
        assert_eq!(
            start_of_local_day(june_first - 1, SHANGHAI_OFFSET_MS),
            june_first - DAY_MS
        );
        assert_eq!(
            day_bounds_from_key("2026-06-01", SHANGHAI_OFFSET_MS),
            Some((june_first, june_first + DAY_MS))
        );
        assert_eq!(day_bounds_from_key("2026-02-30", SHANGHAI_OFFSET_MS), None);
        assert_eq!(day_bounds_from_key("2026-13-01", SHANGHAI_OFFSET_MS), None);
        assert_eq!(day_bounds_from_key("bad", SHANGHAI_OFFSET_MS), None);
    }

    #[test]
    fn utc_and_negative_offsets_cross_midnight() {
        assert_eq!(local_day_key(0, 0), "1970-01-01");
        assert_eq!(local_day_key(-1, 0), "1969-12-31");
        assert_eq!(local_day_key(0, -5 * 60 * 60 * 1000), "1969-12-31");
        assert_eq!(start_of_local_day(0, -5 * 60 * 60 * 1000), -68_400_000);
    }
}
