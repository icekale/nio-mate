//! Small OS/time helpers (no extra crates).

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

pub fn now_secs() -> f64 {
    now_ms() / 1000.0
}

/// Format epoch seconds as `YYYY-MM-DDTHH:MM:SSZ` (UTC). Pure integer civil-date conversion.
pub fn iso8601_utc(epoch_secs: f64) -> String {
    if !epoch_secs.is_finite() {
        return "invalid".into();
    }
    let total = epoch_secs.floor() as i64;
    let days = total.div_euclid(86_400);
    let secs = total.rem_euclid(86_400);
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// macOS product version string (e.g. "27.0"), used for evidence.
pub fn macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// Major version number parsed from `macos_version()`.
pub fn macos_major_version() -> i64 {
    macos_version()
        .split('.')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
}

/// Architecture triple at compile time (e.g. "aarch64").
pub fn arch() -> &'static str {
    std::env::consts::ARCH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_known_timestamps() {
        assert_eq!(iso8601_utc(0.0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(1_700_000_000.0), "2023-11-14T22:13:20Z");
        assert_eq!(iso8601_utc(1_900_000_000.0), "2030-03-17T17:46:40Z");
        assert_eq!(iso8601_utc(1_800_000_000.0), "2027-01-15T08:00:00Z");
        assert_eq!(iso8601_utc(-1.0), "1969-12-31T23:59:59Z");
    }
}
