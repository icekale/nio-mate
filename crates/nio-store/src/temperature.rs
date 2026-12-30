//! Inside and outside temperature and the battery level over time.

use nio_core::{local_day_key, start_of_local_day, VehicleLogPosition, DAY_MS, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::{Result, Store};

const RECENT_DAYS: i64 = 7;
const MINUTE_MS: i64 = 60_000;
/// A sample speaks for the time until the next one, but not for a long silence.
const MAX_WEIGHT_MS: i64 = 60 * MINUTE_MS;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureSample {
    pub at: i64,
    pub outside: Option<f64>,
    pub inside: Option<f64>,
    pub soc: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureSpan {
    pub low: f64,
    pub high: f64,
    /// Weighted by time: a moving car is sampled far more often than a parked one.
    pub mean: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureDay {
    pub day: String,
    pub outside: Option<TemperatureSpan>,
    pub inside: Option<TemperatureSpan>,
    pub soc: Option<TemperatureSpan>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemperatureHistory {
    /// Every sample of the last seven days, oldest first.
    pub samples: Vec<TemperatureSample>,
    /// Every recorded day, oldest first. Days without a sample have what NIO's trips say: the
    /// weather on the way, and the battery level.
    pub days: Vec<TemperatureDay>,
    /// The first day with a sample.
    pub recorded_since: Option<String>,
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn span(values: &[(f64, i64)]) -> Option<TemperatureSpan> {
    let of = |pick: fn(f64, f64) -> f64| values.iter().map(|(value, _)| *value).reduce(pick);
    let weight: i64 = values.iter().map(|(_, weight)| weight).sum();
    let sum: f64 = values.iter().map(|(value, w)| value * *w as f64).sum();
    Some(TemperatureSpan {
        low: of(f64::min)?,
        high: of(f64::max)?,
        mean: round1(sum / weight as f64),
    })
}

impl Store {
    pub fn temperature_history(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<TemperatureHistory> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let known = |pos: &&VehicleLogPosition| {
            pos.outside_temp.is_some() || pos.inside_temp.is_some() || pos.soc.is_some()
        };
        let positions: Vec<&VehicleLogPosition> = positions.iter().filter(known).collect();
        type Values = Vec<(f64, i64)>;
        let mut days: BTreeMap<String, (Values, Values, Values)> = BTreeMap::new();
        for (i, pos) in positions.iter().enumerate() {
            let gap = positions
                .get(i + 1)
                .map_or(MINUTE_MS, |next| next.ts - pos.ts);
            let weight = gap.clamp(MINUTE_MS, MAX_WEIGHT_MS);
            let (outside, inside, soc) = days
                .entry(local_day_key(pos.ts, SHANGHAI_OFFSET_MS))
                .or_default();
            outside.extend(pos.outside_temp.map(|value| (value, weight)));
            inside.extend(pos.inside_temp.map(|value| (value, weight)));
            soc.extend(pos.soc.map(|value| (value, weight)));
        }
        let recorded_since = days.keys().next().cloned();
        let mut weather: BTreeMap<String, Values> = BTreeMap::new();
        for trip in self.earlier_drives(profile, vehicle_id)? {
            let day = local_day_key(trip.start_at, SHANGHAI_OFFSET_MS);
            if let Some(outside) = trip.outside_temp_avg.filter(|_| !days.contains_key(&day)) {
                let entry = weather.entry(day).or_default();
                entry.push((outside, trip.duration_min));
            }
        }
        let mut levels: BTreeMap<String, Values> = BTreeMap::new();
        for (mut from, to) in self.earlier_levels(profile, vehicle_id)? {
            // A stay goes on over several days.
            while from.0 < to.0 {
                let (start, end) = (from.0, to.0);
                let midnight = start_of_local_day(start, SHANGHAI_OFFSET_MS) + DAY_MS;
                let until = midnight.min(end);
                let share = (until - start) as f64 / (end - start) as f64;
                let soc = from.1 + (to.1 - from.1) * share;
                let day = local_day_key(start, SHANGHAI_OFFSET_MS);
                if !days.contains_key(&day) {
                    let weight = until - start;
                    let entry = levels.entry(day).or_default();
                    entry.extend([(round1(from.1), weight), (round1(soc), weight)]);
                }
                from = (until, soc);
            }
        }
        for (day, outside) in weather {
            days.entry(day).or_default().0 = outside;
        }
        for (day, soc) in levels {
            days.entry(day).or_default().2 = soc;
        }
        Ok(TemperatureHistory {
            recorded_since,
            samples: positions
                .iter()
                .filter(|pos| pos.ts >= now - RECENT_DAYS * DAY_MS)
                .map(|pos| TemperatureSample {
                    at: pos.ts,
                    outside: pos.outside_temp,
                    inside: pos.inside_temp,
                    soc: pos.soc,
                })
                .collect(),
            days: days
                .into_iter()
                .map(|(day, (outside, inside, soc))| TemperatureDay {
                    day,
                    outside: span(&outside),
                    inside: span(&inside),
                    soc: span(&soc),
                })
                .collect(),
        })
    }
}
