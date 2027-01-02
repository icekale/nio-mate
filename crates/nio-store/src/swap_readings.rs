//! What the battery held before and after each swap, and what the car used in between. The order
//! gives a change in kWh, but only the trips at the station describe the two batteries.

use std::collections::BTreeMap;

use nio_core::{local_day_key, round2, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::trip_energy::{months_back, refused_lately};
use crate::{Result, Store};

pub(crate) const DOCUMENT: &str = "swap_readings";
/// Anything that may still change is read again after this long.
const LOOK_AGAIN_MS: i64 = DAY_MS;
/// Right after a swap the car has not driven on yet.
const LOOK_AGAIN_SOON_MS: i64 = DAY_MS / 24;
/// NIO makes the report of a month once it is over; until then there are no days in it.
const REPORT_LATE_MS: i64 = 15 * DAY_MS;
/// After this, NIO will not find the trips any more either.
const GIVE_UP_MS: i64 = 14 * DAY_MS;
/// Usually the car is still driving in when the order is made.
pub(crate) const ARRIVAL_MS: i64 = 2 * 60_000;
pub(crate) const NEAR_MS: i64 = 45 * 60_000;

/// How close a stay between consecutive trips is to the expected arrival at the station, in ms.
pub fn swap_arrival_offset(start_at: i64, arrival_at: i64, departure_at: i64) -> Option<u64> {
    let off = arrival_at.abs_diff(start_at.saturating_add(ARRIVAL_MS));
    let stay = departure_at.checked_sub(arrival_at)?;
    (off <= NEAR_MS as u64 && departure_at > start_at && (0..=DAY_MS).contains(&stay))
        .then_some(off)
}

/// The battery at one moment, as the car reports it with a trip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Charge {
    pub soc: f64,
    pub kwh: f64,
}

impl Charge {
    /// NIO reports 0 for a missing reading.
    pub fn measured(&self) -> bool {
        self.soc > 0.0 && self.soc <= 100.0 && self.kwh > 0.0 && self.kwh <= 200.0
    }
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
    /// Months read by earlier versions lack it and are read once more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<MonthCounts>,
}

/// What NIO counted in the whole month. `None` where it does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MonthCounts {
    pub swaps: Option<i64>,
    /// How often the car was plugged in.
    pub charges: Option<i64>,
    pub charge_kwh: Option<f64>,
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
    /// When NIO did not show the report of a month.
    pub refused_months: BTreeMap<String, i64>,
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
    pub(crate) fn gained_kwh(&self) -> f64 {
        round2(self.after.kwh - self.before.kwh)
    }

    /// While queuing the estimate can move a little. A larger pack can have a lower SOC.
    pub fn plausible(&self) -> bool {
        self.before.measured()
            && self.after.measured()
            && self.gained_kwh() >= 3.0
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

    /// Older lookups could stop at a short move in the queue. Fill gaps from the trips already
    /// on disk, reusing the pass made for daily use or earlier charges when available.
    pub(crate) fn swap_batteries(
        &self,
        profile: &str,
        vehicle_id: &str,
        mut starts: impl Iterator<Item = i64>,
        local: Option<BTreeMap<i64, SwapReading>>,
    ) -> Result<BTreeMap<i64, SwapReading>> {
        let saved = self.swap_readings(profile, vehicle_id)?.swaps;
        let mut readings: BTreeMap<_, _> = saved
            .into_iter()
            .filter_map(|(at, swap)| Some((at, swap.reading.filter(SwapReading::plausible)?)))
            .collect();
        if starts.any(|at| !readings.contains_key(&at)) {
            let local = match local {
                Some(local) => local,
                None => self.trips_and_refills(profile, vehicle_id, false)?.swaps,
            };
            for (at, reading) in local {
                readings.entry(at).or_insert(reading);
            }
        }
        Ok(readings)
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
                reading: Some(reading),
                ..
            }) => !reading.plausible(),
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

    /// Months whose daily use is unknown, or was read before they were over. There can be older ones
    /// once these are read.
    pub fn unread_months(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Vec<String>> {
        let saved = self.swap_readings(profile, vehicle_id)?;
        if saved.resting(now) {
            return Ok(Vec::new());
        }
        let read = saved.months.values().map(|entry| entry.at);
        let Some(refused) = refused_lately(&saved.refused_months, read, now) else {
            return Ok(Vec::new());
        };
        let month_of = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string();
        let first_swap = self.swap_starts(profile, vehicle_id)?.pop();
        let known = |month: &str| match saved.months.get(month) {
            Some(entry) => Some(!entry.days.is_empty()),
            None => refused.contains(month).then_some(false),
        };
        let mut out = months_back(&month_of(now), &month_of(first_swap.unwrap_or(now)), known);
        out.extend(saved.months.iter().filter_map(|(month, entry)| {
            // Read at least a day after its end, the last trips of the month are in.
            let late = if entry.days.is_empty() {
                REPORT_LATE_MS
            } else {
                DAY_MS
            };
            let settled = month_of(entry.at - late) > *month;
            let whole = entry.days.is_empty() || entry.counted.is_some();
            (!(settled && whole) && now - entry.at >= LOOK_AGAIN_MS).then(|| month.clone())
        }));
        out.retain(|month| !refused.contains(month));
        out.sort();
        out.reverse();
        Ok(out)
    }

    pub fn save_month_use(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        days: BTreeMap<String, DayUse>,
        counted: MonthCounts,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_readings(profile, vehicle_id)?;
        // In the month in which the car moves to another account, each may see its own days only, and
        // then counts only those.
        let entry = saved.months.entry(month.to_string()).or_default();
        let whole = entry.days.keys().all(|day| days.contains_key(day));
        entry.days.extend(days);
        entry.counted = Some(if whole {
            counted
        } else {
            MonthCounts::default()
        });
        entry.at = now;
        saved.refused_months.remove(month);
        self.write_readings(profile, vehicle_id, &saved, now)
    }

    /// The report of this month is left alone for a day.
    pub fn save_report_refused(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_readings(profile, vehicle_id)?;
        saved.refused_months.insert(month.to_string(), now);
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
