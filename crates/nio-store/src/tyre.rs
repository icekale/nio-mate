//! Tyre pressure over time, from the readings kept with each sample.

use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeMap;

use crate::{Result, Store};

const RECENT_DAYS: i64 = 7;
const MINUTE_MS: i64 = 60_000;
/// A sample speaks for the time until the next one, but not for a long silence.
const MAX_WEIGHT_MS: i64 = 60 * MINUTE_MS;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TyreSample {
    pub at: i64,
    /// 左前、右前、左后、右后，单位 bar；没有读数的角为 null。
    pub press: [Option<f64>; 4],
    /// 同上，单位 °C。
    pub temp: [Option<f64>; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TyreSpan {
    pub low: f64,
    pub high: f64,
    pub mean: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TyreDay {
    pub day: String,
    pub press: [Option<TyreSpan>; 4],
    pub temp: [Option<TyreSpan>; 4],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TyreHistory {
    /// Every sample of the last seven days, oldest first.
    pub samples: Vec<TyreSample>,
    /// Every recorded day, oldest first.
    pub days: Vec<TyreDay>,
}

fn span(values: &[(f64, i64)]) -> Option<TyreSpan> {
    let of = |pick: fn(f64, f64) -> f64| values.iter().map(|(value, _)| *value).reduce(pick);
    let weight: i64 = values.iter().map(|(_, weight)| weight).sum();
    let sum: f64 = values.iter().map(|(value, w)| value * *w as f64).sum();
    Some(TyreSpan {
        low: of(f64::min)?,
        high: of(f64::max)?,
        mean: (sum / weight as f64 * 100.0).round() / 100.0,
    })
}

fn number(details: &serde_json::Value, key: &str) -> Option<f64> {
    details
        .get(key)
        .and_then(serde_json::Value::as_f64)
        .filter(|v| v.is_finite())
}

impl Store {
    pub fn tyre_history(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<TyreHistory> {
        let mut stmt = self.conn.prepare(
            "SELECT sampled_at, details FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2
               AND CASE WHEN json_valid(details)
                   THEN json_extract(details, '$.tyreFl') IS NOT NULL
                     OR json_extract(details, '$.tyreFlTemp') IS NOT NULL END
             ORDER BY sampled_at ASC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut samples: Vec<(i64, [Option<f64>; 4], [Option<f64>; 4])> = Vec::new();
        for row in rows {
            let (at, text) = row?;
            let Ok(details) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let press = [
                number(&details, "tyreFl"),
                number(&details, "tyreFr"),
                number(&details, "tyreRl"),
                number(&details, "tyreRr"),
            ];
            let temp = [
                number(&details, "tyreFlTemp"),
                number(&details, "tyreFrTemp"),
                number(&details, "tyreRlTemp"),
                number(&details, "tyreRrTemp"),
            ];
            if press.iter().all(Option::is_none) && temp.iter().all(Option::is_none) {
                continue;
            }
            samples.push((at, press, temp));
        }
        type Values = Vec<(f64, i64)>;
        let mut days: BTreeMap<String, ([Values; 4], [Values; 4])> = BTreeMap::new();
        for (i, (at, press, temp)) in samples.iter().enumerate() {
            let gap = samples
                .get(i + 1)
                .map_or(MINUTE_MS, |(next, _, _)| next - at);
            let weight = gap.clamp(MINUTE_MS, MAX_WEIGHT_MS);
            let entry = days
                .entry(local_day_key(*at, SHANGHAI_OFFSET_MS))
                .or_default();
            for corner in 0..4 {
                if let Some(value) = press[corner] {
                    entry.0[corner].push((value, weight));
                }
                if let Some(value) = temp[corner] {
                    entry.1[corner].push((value, weight));
                }
            }
        }
        Ok(TyreHistory {
            samples: samples
                .iter()
                .filter(|(at, _, _)| *at >= now - RECENT_DAYS * DAY_MS)
                .map(|(at, press, temp)| TyreSample {
                    at: *at,
                    press: *press,
                    temp: *temp,
                })
                .collect(),
            days: days
                .into_iter()
                .map(|(day, (press, temp))| TyreDay {
                    day,
                    press: [
                        span(&press[0]),
                        span(&press[1]),
                        span(&press[2]),
                        span(&press[3]),
                    ],
                    temp: [
                        span(&temp[0]),
                        span(&temp[1]),
                        span(&temp[2]),
                        span(&temp[3]),
                    ],
                })
                .collect(),
        })
    }
}
