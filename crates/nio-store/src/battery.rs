//! What the recorded positions say about the battery.

use nio_core::energy::round2;
use nio_core::{local_day_key, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::{Result, Store};

/// Below this the reported range is too coarse to scale up to a full battery.
const MIN_SOC: f64 = 30.0;
/// A longer silence says nothing about where the charge level stayed.
const MAX_GAP_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryDay {
    pub day: String,
    /// Range the car would report at 100 %, the median of the day.
    pub full_range_km: Option<f64>,
    pub mileage: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryHistory {
    pub days: Vec<BatteryDay>,
    /// Minutes spent at 0–10 %, 10–20 % and so on.
    pub dwell_minutes: [i64; 10],
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        len if len % 2 == 1 => Some(values[middle]),
        _ => Some((values[middle - 1] + values[middle]) / 2.0),
    }
}

impl Store {
    pub fn battery_history(&self, profile: &str, vehicle_id: &str) -> Result<BatteryHistory> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let mut days: BTreeMap<String, (Vec<f64>, Option<f64>)> = BTreeMap::new();
        for pos in &positions {
            let (full, mileage) = days
                .entry(local_day_key(pos.ts, SHANGHAI_OFFSET_MS))
                .or_default();
            if let (Some(soc), Some(range)) = (pos.soc, pos.range_km) {
                if soc >= MIN_SOC && range > 0.0 {
                    full.push(range / soc * 100.0);
                }
            }
            *mileage = pos.mileage.filter(|km| *km > 0.0).or(*mileage);
        }
        let mut dwell = [0i64; 10];
        for pair in positions.windows(2) {
            let gap = pair[1].ts - pair[0].ts;
            if let Some(soc) = pair[0].soc.filter(|_| (1..=MAX_GAP_MS).contains(&gap)) {
                dwell[((soc / 10.0) as usize).min(9)] += gap;
            }
        }
        Ok(BatteryHistory {
            days: days
                .into_iter()
                .map(|(day, (full, mileage))| BatteryDay {
                    day,
                    full_range_km: median(full).map(round2),
                    mileage,
                })
                .collect(),
            dwell_minutes: dwell.map(|ms| ms / 60_000),
        })
    }
}
