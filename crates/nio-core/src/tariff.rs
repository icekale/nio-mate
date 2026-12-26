//! Time-of-use electricity prices. Each version starts on a date, so a price change leaves older
//! bills alone.

use serde::{Deserialize, Serialize};

use crate::date::{day_bounds_from_key, local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use crate::energy::EnergySample;

const MINUTE_MS: i64 = 60_000;
const MAX_VERSIONS: usize = 50;
const MAX_PERIODS: usize = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tariff {
    /// First local day (`YYYY-MM-DD`) of these prices; without it they apply from the beginning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Price per kWh outside every period.
    pub cost_per_kwh: f64,
    #[serde(default)]
    pub periods: Vec<TariffPeriod>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TariffPeriod {
    pub days: TariffDays,
    /// `HH:MM`; a period that ends before it starts runs past midnight.
    pub start: String,
    pub end: String,
    pub cost_per_kwh: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TariffDays {
    All,
    Weekday,
    Weekend,
}

fn minute_of_day(text: &str) -> Option<i64> {
    let (hour, minute) = text.split_once(':')?;
    if hour.len() != 2 || minute.len() != 2 {
        return None;
    }
    let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    ((0..=24).contains(&hour) && (0..60).contains(&minute) && hour * 60 + minute <= 1440)
        .then_some(hour * 60 + minute)
}

impl TariffPeriod {
    fn contains(&self, weekend: bool, minute: i64) -> bool {
        let day_matches = match self.days {
            TariffDays::All => true,
            TariffDays::Weekday => !weekend,
            TariffDays::Weekend => weekend,
        };
        let (Some(start), Some(end)) = (minute_of_day(&self.start), minute_of_day(&self.end))
        else {
            return false;
        };
        day_matches
            && if start < end {
                (start..end).contains(&minute)
            } else {
                minute >= start || minute < end
            }
    }
}

/// Checks user input and sorts the versions by date.
pub fn normalize_tariffs(mut tariffs: Vec<Tariff>) -> Option<Vec<Tariff>> {
    let price_ok = |price: f64| price.is_finite() && (0.0..=100_000.0).contains(&price);
    let valid = |tariff: &Tariff| {
        tariff
            .from
            .as_deref()
            .is_none_or(|day| day.len() == 10 && day_bounds_from_key(day, 0).is_some())
            && price_ok(tariff.cost_per_kwh)
            && tariff.periods.len() <= MAX_PERIODS
            && tariff.periods.iter().all(|period| {
                let start = minute_of_day(&period.start);
                let end = minute_of_day(&period.end);
                price_ok(period.cost_per_kwh) && start.is_some() && end.is_some() && start != end
            })
    };
    if tariffs.len() > MAX_VERSIONS || !tariffs.iter().all(valid) {
        return None;
    }
    tariffs.sort_by(|a, b| a.from.cmp(&b.from));
    let unique = tariffs.windows(2).all(|pair| pair[0].from != pair[1].from);
    unique.then_some(tariffs)
}

fn price_at(tariffs: &[Tariff], fallback: f64, ts: i64) -> f64 {
    let day = local_day_key(ts, SHANGHAI_OFFSET_MS);
    let current = tariffs
        .iter()
        .rfind(|tariff| tariff.from.as_ref().is_none_or(|from| *from <= day));
    let Some(tariff) = current else {
        return fallback;
    };
    let local = ts + SHANGHAI_OFFSET_MS;
    let minute = local.rem_euclid(DAY_MS) / MINUTE_MS;
    // 1970-01-01 was a Thursday, so day 0 maps to 3 and Saturday to 5.
    let weekend = (local.div_euclid(DAY_MS) + 3).rem_euclid(7) >= 5;
    tariff
        .periods
        .iter()
        .find(|period| period.contains(weekend, minute))
        .map_or(tariff.cost_per_kwh, |period| period.cost_per_kwh)
}

/// Average price of a session. Energy is placed in time by the battery level samples; without
/// usable samples it counts as spread evenly over the session.
pub fn average_price(
    tariffs: &[Tariff],
    fallback: f64,
    start_at: i64,
    end_at: Option<i64>,
    samples: &[EnergySample],
) -> f64 {
    let average = |from: i64, to: i64| {
        let minutes = ((to - from + MINUTE_MS - 1) / MINUTE_MS).max(1);
        let total: f64 = (0..minutes)
            .map(|i| price_at(tariffs, fallback, from + i * MINUTE_MS))
            .sum();
        total / minutes as f64
    };
    let (mut weighted, mut gained) = (0.0, 0.0);
    for pair in samples.windows(2) {
        let (Some(before), Some(after)) = (pair[0].soc, pair[1].soc) else {
            continue;
        };
        if after > before {
            weighted += (after - before) * average(pair[0].sampled_at, pair[1].sampled_at);
            gained += after - before;
        }
    }
    if gained > 0.0 {
        weighted / gained
    } else {
        average(start_at, end_at.unwrap_or(start_at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;
    /// Friday 2026-01-02 20:00 in Shanghai.
    const FRIDAY_EVENING: i64 = 1_767_355_200_000;

    fn period(days: TariffDays, start: &str, end: &str, cost_per_kwh: f64) -> TariffPeriod {
        TariffPeriod {
            days,
            start: start.into(),
            end: end.into(),
            cost_per_kwh,
        }
    }

    fn sample(sampled_at: i64, soc: f64) -> EnergySample {
        EnergySample {
            sampled_at,
            power_w: None,
            soc: Some(soc),
            range_km: None,
            inside_temp: None,
            outside_temp: None,
        }
    }

    #[test]
    fn energy_is_priced_by_the_period_it_was_charged_in() {
        let tariffs = [Tariff {
            from: None,
            cost_per_kwh: 1.0,
            periods: vec![period(TariffDays::All, "22:00", "08:00", 0.4)],
        }];
        let end = Some(FRIDAY_EVENING + 4 * HOUR);
        // Two hours at each price.
        let even = average_price(&tariffs, 9.0, FRIDAY_EVENING, end, &[]);
        assert!((even - 0.7).abs() < 1e-9);
        // Only 10 of the 40 points were gained before 22:00.
        let samples = [
            sample(FRIDAY_EVENING, 40.0),
            sample(FRIDAY_EVENING + 2 * HOUR, 50.0),
            sample(FRIDAY_EVENING + 4 * HOUR, 80.0),
        ];
        let measured = average_price(&tariffs, 9.0, FRIDAY_EVENING, end, &samples);
        assert!((measured - 0.55).abs() < 1e-9);
    }

    #[test]
    fn price_follows_the_date_and_the_day_of_the_week() {
        let tariffs = normalize_tariffs(vec![
            Tariff {
                from: Some("2026-01-03".into()),
                cost_per_kwh: 2.0,
                periods: vec![period(TariffDays::Weekend, "00:00", "24:00", 1.5)],
            },
            Tariff {
                from: Some("2026-01-02".into()),
                cost_per_kwh: 1.0,
                periods: vec![period(TariffDays::Weekend, "00:00", "24:00", 9.0)],
            },
        ])
        .unwrap();
        let price = |ts| price_at(&tariffs, 0.3, ts);
        assert_eq!(price(FRIDAY_EVENING - 24 * HOUR), 0.3, "before any version");
        assert_eq!(price(FRIDAY_EVENING), 1.0);
        assert_eq!(price(FRIDAY_EVENING + 5 * HOUR), 1.5, "Saturday 01:00");
        assert_eq!(price(FRIDAY_EVENING + 3 * 24 * HOUR), 2.0, "Monday");
    }

    #[test]
    fn invalid_tariffs_are_rejected() {
        let tariff = |from: Option<&str>, start: &str, end: &str, price: f64| Tariff {
            from: from.map(str::to_string),
            cost_per_kwh: 1.0,
            periods: vec![period(TariffDays::All, start, end, price)],
        };
        assert!(normalize_tariffs(vec![tariff(None, "22:00", "08:00", 0.4)]).is_some());
        for bad in [
            tariff(Some("2026-02-30"), "22:00", "08:00", 0.4),
            tariff(None, "25:00", "08:00", 0.4),
            tariff(None, "08:00", "08:00", 0.4),
            tariff(None, "22:00", "08:00", -1.0),
        ] {
            assert!(normalize_tariffs(vec![bad]).is_none());
        }
        let twice = tariff(None, "22:00", "08:00", 0.4);
        assert!(normalize_tariffs(vec![twice.clone(), twice]).is_none());
    }
}
