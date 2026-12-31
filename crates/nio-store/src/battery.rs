//! What the recorded positions and NIO's trips say about the battery.

use nio_core::energy::round2;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeMap;

use crate::earlier_charges::StandingMonth;
use crate::{Result, Store};

/// Below this the reported range is too coarse to scale up to a full battery.
const MIN_SOC: f64 = 30.0;
/// A longer silence says nothing about where the charge level stayed.
const MAX_GAP_MS: i64 = 6 * 60 * 60 * 1000;
/// How the car is charged today, not years ago.
const DWELL_MS: i64 = 90 * DAY_MS;

const DOCUMENT: &str = "measured_capacity";
/// Below this the energy left says little about a full battery.
const MIN_MEASURED_SOC: f64 = 50.0;
/// Trips from before the first record count for this long; there is nothing older to work out.
const LEAD_MS: i64 = 60 * DAY_MS;
/// Smaller changes are not worth working everything out again.
const SAME_KWH: f64 = 0.5;
/// A month needs this many readings to stand for the battery; every trip gives up to two.
const MIN_READINGS: usize = 10;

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
pub struct CapacityMonth {
    pub month: String,
    /// What the battery would hold at 100 %, the median of the month.
    pub kwh: f64,
    /// Driven with this battery by the end of the month, as far back as NIO's trips reach.
    pub km: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryHistory {
    pub days: Vec<BatteryDay>,
    /// Minutes spent at 0–10 %, 10–20 % and so on, in the last 90 days.
    pub dwell_minutes: [i64; 10],
    /// When the battery in the car now was put in; `None` for one that was never swapped.
    pub swapped_at: Option<i64>,
    /// Of that battery only: another one does not say how this one ages.
    pub capacity: Vec<CapacityMonth>,
    pub standing: Vec<StandingMonth>,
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
    /// The kWh of a full battery since each of these times, oldest first; empty without readings.
    /// It changes with a swap, and is looked at every month because a battery ages.
    pub fn measured_capacity(&self, profile: &str, vehicle_id: &str) -> Result<Vec<(i64, f64)>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Looks at NIO's trips again, and works out the recorded drives and charges anew when they say
    /// something else about the battery than before.
    pub fn refresh_measured_capacity(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<()> {
        let scope = params![profile, vehicle_id];
        let first: Option<i64> = self.conn.query_row(
            "SELECT MIN(sampled_at) FROM positions WHERE profile = ?1 AND vehicle_id = ?2",
            scope,
            |row| row.get(0),
        )?;
        let Some(first) = first else { return Ok(()) };
        // The battery at the end of a trip is the one it began with, unless trips were joined over a
        // swap. The order of a swap is older than the end of the trip to the station.
        let mut stmt = self.conn.prepare(
            "SELECT start_at,
                    (SELECT MAX(start_at) FROM energy_sessions
                     WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap'
                       AND start_at <= trip.start_at),
                    reading ->> '$.start.soc', reading ->> '$.start.kwh',
                    CASE WHEN joined THEN NULL ELSE reading ->> '$.end.soc' END,
                    reading ->> '$.end.kwh'
             FROM (SELECT *, COALESCE(json_array_length(reading, '$.legs'), 0) > 0 AS joined
                   FROM trip_energy) AS trip
             WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3 ORDER BY start_at",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, first - LEAD_MS], |row| {
            let charge = |at: usize| -> rusqlite::Result<(Option<f64>, Option<f64>)> {
                Ok((row.get(at)?, row.get(at + 1)?))
            };
            Ok((row.get(0)?, row.get(1)?, [charge(2)?, charge(4)?]))
        })?;
        let mut batteries: BTreeMap<(Option<i64>, String), (i64, Vec<f64>)> = BTreeMap::new();
        for row in rows {
            let (at, swap, charges): (i64, Option<i64>, _) = row?;
            for charge in charges {
                if let (Some(soc @ MIN_MEASURED_SOC..), Some(kwh)) = charge {
                    let month = local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string();
                    let since = swap.unwrap_or(at);
                    let entry = batteries.entry((swap, month));
                    let entry = entry.or_insert_with(|| (since, Vec::new()));
                    entry.1.push(kwh / soc * 100.0);
                }
            }
        }
        let mut found: Vec<(i64, f64)> = Vec::new();
        for ((swap, month), (since, full)) in batteries {
            let Some(kwh) = median(full).map(|kwh| (kwh * 10.0).round() / 10.0) else {
                continue;
            };
            // Later months of the same battery begin with the month.
            let known = found.last().is_some_and(|(from, _)| Some(*from) >= swap);
            let month = nio_core::day_bounds_from_key(&format!("{month}-01"), SHANGHAI_OFFSET_MS);
            let from = month.filter(|_| known).map_or(since, |month| month.0);
            found.push((from, kwh));
        }
        let saved = self.measured_capacity(profile, vehicle_id)?;
        let same = saved.len() == found.len()
            && saved
                .iter()
                .zip(&found)
                .all(|(old, new)| old.0 == new.0 && (old.1 - new.1).abs() < SAME_KWH);
        if !same {
            let value = serde_json::to_value(&found).unwrap_or_default();
            self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)?;
            self.apply_capacity(profile, vehicle_id, now)?;
        }
        Ok(())
    }

    /// The months of the battery that was put in at `swapped_at`, oldest first.
    fn capacity_by_month(
        &self,
        profile: &str,
        vehicle_id: &str,
        swapped_at: Option<i64>,
    ) -> Result<Vec<CapacityMonth>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at, distance_km,
                    reading ->> '$.start.soc', reading ->> '$.start.kwh',
                    reading ->> '$.end.soc', reading ->> '$.end.kwh'
             FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3 ORDER BY start_at",
        )?;
        let mut rows = stmt.query(params![profile, vehicle_id, swapped_at.unwrap_or(0)])?;
        let mut months: BTreeMap<String, (f64, Vec<f64>)> = BTreeMap::new();
        let mut driven = 0.0;
        while let Some(row) = rows.next()? {
            driven += row.get::<_, f64>(1)?;
            let day = local_day_key(row.get(0)?, SHANGHAI_OFFSET_MS);
            let (km, full) = months.entry(day[..7].to_string()).or_default();
            *km = driven;
            for at in [2, 4] {
                if let (Some(soc @ MIN_MEASURED_SOC..), Some(kwh)) =
                    (row.get(at)?, row.get::<_, Option<f64>>(at + 1)?)
                {
                    full.push(kwh / soc * 100.0);
                }
            }
        }
        Ok(months
            .into_iter()
            .filter(|(_, (_, full))| full.len() >= MIN_READINGS)
            .filter_map(|(month, (km, full))| {
                let kwh = round2(median(full)?);
                let km = round2(km);
                Some(CapacityMonth { month, kwh, km })
            })
            .collect())
    }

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
        let levels = self.earlier_levels(profile, vehicle_id)?;
        let last = positions.last().map(|pos| pos.ts);
        let last = last.max(levels.last().map(|level| level.1 .0));
        let since = last.unwrap_or(0) - DWELL_MS;
        let mut dwell = [0i64; 10];
        for pair in positions.windows(2).filter(|pair| pair[0].ts >= since) {
            let gap = pair[1].ts - pair[0].ts;
            if let Some(soc) = pair[0].soc.filter(|_| (1..=MAX_GAP_MS).contains(&gap)) {
                dwell[((soc / 10.0) as usize).min(9)] += gap;
            }
        }
        // Before the first sample, what NIO's trips say.
        let recorded = positions.first().map_or(i64::MAX, |pos| pos.ts);
        for ((from, high), (to, low)) in levels {
            if from >= since && to <= recorded {
                dwell[(((high + low) / 20.0) as usize).min(9)] += to - from;
            }
        }
        let swapped_at: Option<i64> = self.conn.query_row(
            "SELECT MAX(start_at) FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap'",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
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
            swapped_at,
            capacity: self.capacity_by_month(profile, vehicle_id, swapped_at)?,
            standing: self.standing_loss(profile, vehicle_id)?,
        })
    }
}
