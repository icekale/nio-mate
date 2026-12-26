//! Parking costs, worked out from the recorded positions each time they are asked for.

use nio_core::energy::round2;
use nio_core::parking::build_stays;
use nio_core::{local_day_key, match_geofence, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkingRecord {
    pub geofence_id: String,
    pub geofence_name: String,
    pub start_at: i64,
    pub end_at: Option<i64>,
    pub minutes: i64,
    pub cost: f64,
    /// Covered by a monthly rent instead of a fee.
    pub rented: bool,
    pub approximate: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkingSummary {
    /// Newest first.
    pub records: Vec<ParkingRecord>,
    /// Fees and rents per `YYYY-MM`.
    pub months: BTreeMap<String, f64>,
}

impl Store {
    pub fn parking_summary(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<ParkingSummary> {
        let fences = self.list_geofences(profile, vehicle_id)?;
        let mut summary = ParkingSummary::default();
        if fences.iter().all(|fence| fence.parking.is_none()) {
            return Ok(summary);
        }
        let mut rents: BTreeMap<(String, &str), f64> = BTreeMap::new();
        for stay in build_stays(&self.read_positions(profile, vehicle_id)?) {
            let Some(fence) = match_geofence(&fences, Some(stay.lat), Some(stay.lng)) else {
                continue;
            };
            let Some(rule) = fence.parking.as_ref() else {
                continue;
            };
            let end = stay.end_at.unwrap_or(now).max(stay.start_at);
            let minutes = (end - stay.start_at + 59_999) / 60_000;
            let cost = round2(rule.fee(minutes));
            let month = |ts| local_day_key(ts, SHANGHAI_OFFSET_MS)[..7].to_string();
            if rule.monthly_fee > 0.0 {
                // A long stay owes the rent of every month it touches.
                let days = (stay.start_at..=end).step_by(nio_core::DAY_MS as usize);
                let months: BTreeSet<String> = days.chain([end]).map(month).collect();
                for month in months {
                    rents.insert((month, &fence.id), rule.monthly_fee);
                }
            } else {
                *summary.months.entry(month(stay.start_at)).or_default() += cost;
            }
            summary.records.push(ParkingRecord {
                geofence_id: fence.id.clone(),
                geofence_name: fence.name.clone(),
                start_at: stay.start_at,
                end_at: stay.end_at,
                minutes,
                cost,
                rented: rule.monthly_fee > 0.0,
                approximate: stay.approximate,
            });
        }
        for ((month, _), rent) in rents {
            *summary.months.entry(month).or_default() += rent;
        }
        for cost in summary.months.values_mut() {
            *cost = round2(*cost);
        }
        summary.records.reverse();
        Ok(summary)
    }
}
