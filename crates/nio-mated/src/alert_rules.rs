//! Which alerts the owner wants, and the hours in which nothing is sent.

use nio_core::{DAY_MS, SHANGHAI_OFFSET_MS};
use std::collections::BTreeSet;

const MINUTE_MS: i64 = 60_000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlertRules {
    off: BTreeSet<String>,
    /// First minute of the quiet hours in China, and how many minutes they last.
    quiet: Option<(i64, i64)>,
    /// What is sent is in English, see `NIO_LANG`.
    english: bool,
}

/// The Mac app passes the language of the system along; what is set on the page comes first.
pub fn wants_english(get: impl Fn(&str) -> Option<String>) -> bool {
    get("NIO_LANG").is_some_and(|lang| lang.trim() == "en")
}

fn minute_of_day(text: &str) -> Option<i64> {
    let (hour, minute) = text.trim().split_once(':')?;
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some(hour * 60 + minute)
}

fn quiet_hours(text: &str) -> Option<(i64, i64)> {
    let (from, to) = text.split_once('-')?;
    let (from, to) = (minute_of_day(from)?, minute_of_day(to)?);
    // 23:00-07:00 ends on the next day.
    let minutes = (to - from).rem_euclid(24 * 60);
    (minutes > 0).then_some((from, minutes))
}

impl AlertRules {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let off = get("NIO_ALERT_OFF").unwrap_or_default();
        Self {
            off: off
                .split(',')
                .map(|kind| kind.trim().to_string())
                .filter(|kind| !kind.is_empty())
                .collect(),
            quiet: quiet_hours(&get("NIO_ALERT_QUIET").unwrap_or_default()),
            english: wants_english(&get),
        }
    }

    /// The same language, but no quiet hours and nothing switched off.
    pub fn at_any_time(&self) -> Self {
        Self {
            english: self.english,
            ..Default::default()
        }
    }

    pub fn english(&self) -> bool {
        self.english
    }

    /// A text in the language the owner wants.
    pub fn say(&self, text: &str) -> String {
        match self.english {
            true => nio_core::words::english(text),
            false => text.to_string(),
        }
    }

    pub fn wants(&self, kind: &str) -> bool {
        !self.off.contains(kind)
    }

    /// Milliseconds until alerts may be sent again; 0 outside the quiet hours.
    pub fn quiet_ms(&self, now: i64) -> i64 {
        let Some((from, minutes)) = self.quiet else {
            return 0;
        };
        let since = (now + SHANGHAI_OFFSET_MS - from * MINUTE_MS).rem_euclid(DAY_MS);
        (minutes * MINUTE_MS - since).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_may_pass_midnight() {
        let left = |quiet: &str, hour: i64, minute: i64| {
            let rules = AlertRules::from_lookup(|key| {
                (key == "NIO_ALERT_QUIET").then(|| quiet.to_string())
            });
            let at = 20_000 * DAY_MS - SHANGHAI_OFFSET_MS + (hour * 60 + minute) * MINUTE_MS;
            rules.quiet_ms(at) / MINUTE_MS
        };
        assert_eq!(left("23:00-07:00", 22, 59), 0);
        assert_eq!(left("23:00-07:00", 23, 0), 8 * 60);
        assert_eq!(left("23:00-07:00", 6, 30), 30);
        assert_eq!(left("23:00-07:00", 7, 0), 0);
        assert_eq!(left("12:30-14:00", 13, 0), 60);
        for broken in ["", "23:00", "25:00-07:00", "07:00-07:00"] {
            assert_eq!(left(broken, 23, 30), 0, "{broken}");
        }
    }
}
