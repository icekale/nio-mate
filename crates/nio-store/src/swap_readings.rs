//! What the battery held before and after each swap, and what the car used in between. NIO's orders
//! only carry the price; the trips that end at and start from the station carry the rest.

use std::collections::BTreeMap;

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

const DOCUMENT: &str = "swap_readings";
/// Anything that may still change is read again after this long.
const LOOK_AGAIN_MS: i64 = DAY_MS;
/// Right after a swap the car has not driven on yet.
const LOOK_AGAIN_SOON_MS: i64 = DAY_MS / 24;
/// After this, NIO will not find the trips any more either.
const GIVE_UP_MS: i64 = 14 * DAY_MS;

/// The battery at one moment, as the car reports it with a trip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Charge {
    pub soc: f64,
    pub kwh: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapReading {
    pub before: Charge,
    pub after: Charge,
    pub odometer_km: f64,
    /// The trip that ended at the station, driven with the battery that was given back.
    #[serde(default)]
    pub arrival: DayUse,
}

/// Distance and energy of one month, by day, as NIO counts them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthUse {
    pub days: BTreeMap<String, DayUse>,
    /// When it was read; a month is final once it was read after its end.
    pub at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DayUse {
    #[serde(default)]
    pub km: f64,
    #[serde(default)]
    pub kwh: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwapReadings {
    /// By the start of the swap; empty when NIO has no trips around it.
    pub swaps: BTreeMap<i64, SwapLookup>,
    /// By month, `YYYY-MM`.
    pub months: BTreeMap<String, MonthUse>,
    /// When NIO last refused to show the trips of this car.
    pub refused_at: Option<i64>,
}

impl SwapReadings {
    fn resting(&self, now: i64) -> bool {
        self.refused_at.is_some_and(|at| now - at < LOOK_AGAIN_MS)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapLookup {
    pub reading: Option<SwapReading>,
    pub at: i64,
}

impl SwapReading {
    /// The figures have to describe a swap; a trip far away or a gap in the data does not.
    fn plausible(&self) -> bool {
        let charge = |charge: &Charge| {
            (0.0..=100.0).contains(&charge.soc) && (0.0..=200.0).contains(&charge.kwh)
        };
        charge(&self.before)
            && charge(&self.after)
            && self.after.kwh > self.before.kwh
            && self.odometer_km > 0.0
    }
}

impl Store {
    pub fn swap_readings(&self, profile: &str, vehicle_id: &str) -> Result<SwapReadings> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    fn swap_starts(&self, profile: &str, vehicle_id: &str) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap' ORDER BY start_at DESC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Swaps NIO has not been asked about, or not lately. Newest first.
    pub fn unread_swaps(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Vec<i64>> {
        let saved = self.swap_readings(profile, vehicle_id)?;
        if saved.resting(now) {
            return Ok(Vec::new());
        }
        let saved = saved.swaps;
        let mut starts = self.swap_starts(profile, vehicle_id)?;
        starts.retain(|start| match saved.get(start) {
            None => true,
            Some(SwapLookup {
                reading: Some(_), ..
            }) => false,
            Some(lookup) => {
                let fresh = now - start < DAY_MS;
                let pause = if fresh {
                    LOOK_AGAIN_SOON_MS
                } else {
                    LOOK_AGAIN_MS
                };
                lookup.at - start < GIVE_UP_MS && now - lookup.at >= pause
            }
        });
        Ok(starts)
    }

    /// `None` when NIO has no trips around the swap.
    pub fn save_swap_reading(
        &self,
        profile: &str,
        vehicle_id: &str,
        start_at: i64,
        reading: Option<SwapReading>,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_readings(profile, vehicle_id)?;
        let reading = reading.filter(SwapReading::plausible);
        saved
            .swaps
            .insert(start_at, SwapLookup { reading, at: now });
        self.write_readings(profile, vehicle_id, &saved, now)
    }

    /// Months since the first swap whose daily use is unknown, or was read before they were over.
    pub fn unread_months(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Vec<String>> {
        let Some(first) = self.swap_starts(profile, vehicle_id)?.pop() else {
            return Ok(Vec::new());
        };
        let saved = self.swap_readings(profile, vehicle_id)?;
        if saved.resting(now) {
            return Ok(Vec::new());
        }
        let saved = saved.months;
        let month = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string();
        let (first, last) = (month(first), month(now));
        let mut out = Vec::new();
        let mut current = Some(last);
        while let Some(month) = current.filter(|month| *month >= first) {
            let next = shift_month(&month, 1);
            let end = next
                .and_then(|next| day_bounds_from_key(&format!("{next}-01"), SHANGHAI_OFFSET_MS));
            // A day later, so that the last trips of the month are in.
            let settled = |at: i64| end.is_some_and(|(end, _)| at >= end + DAY_MS);
            if saved
                .get(&month)
                .is_none_or(|entry| !settled(entry.at) && now - entry.at >= LOOK_AGAIN_MS)
            {
                out.push(month.clone());
            }
            current = shift_month(&month, -1);
        }
        Ok(out)
    }

    pub fn save_month_use(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        days: BTreeMap<String, DayUse>,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_readings(profile, vehicle_id)?;
        let entry = MonthUse { days, at: now };
        saved.months.insert(month.to_string(), entry);
        self.write_readings(profile, vehicle_id, &saved, now)
    }

    /// Whether NIO refused to show the trips of this car within the last day.
    pub fn trips_refused(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<bool> {
        Ok(self.swap_readings(profile, vehicle_id)?.resting(now))
    }

    /// The car is left alone for a day.
    pub fn save_swaps_refused(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let mut saved = self.swap_readings(profile, vehicle_id)?;
        saved.refused_at = Some(now);
        self.write_readings(profile, vehicle_id, &saved, now)
    }

    fn write_readings(
        &self,
        profile: &str,
        vehicle_id: &str,
        saved: &SwapReadings,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }
}
