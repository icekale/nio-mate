//! Charges that this app did not see: from before it was installed, or while it was off. The battery
//! held more when a trip began than when the one before it ended, and no swap explains it. When and
//! how often the car was plugged in between the two is unknown, as are the place and the price.

use nio_core::energy::round2;
use nio_core::{
    local_day_key, Confidence, CostSource, EnergyKind, EnergySessionRecord, EnergySource,
    SessionSource, SHANGHAI_OFFSET_MS,
};
use rusqlite::params;

use crate::swap_readings::Charge;
use crate::trip_energy::{TripReading, UNREAD};
use crate::{Result, Store};

/// While the car rests, its own estimate of the battery moves by a percent or two.
const MIN_GAIN: f64 = 3.0;
/// No charger is faster; a gain like that is a swap that NIO has no order of.
const MAX_KW: f64 = 500.0;
/// The order of a swap is made while driving in: the trip ends about two minutes later.
const ARRIVAL_MS: i64 = 2 * 60 * 1000;
const NEAR_MS: i64 = 45 * 60 * 1000;

struct Trip {
    id: String,
    start_at: i64,
    end_at: i64,
    /// Both unknown until the trip has been opened.
    start: Option<Charge>,
    end: Option<Charge>,
}

impl Store {
    /// The day of the first sample, or of an older trip when all since then have been opened.
    pub(crate) fn charges_since(&self, profile: &str, vehicle_id: &str) -> Result<Option<String>> {
        let first: Option<i64> = self.conn.query_row(
            &format!(
                "WITH recorded AS (SELECT MIN(sampled_at) AS at FROM positions
                                   WHERE profile = ?1 AND vehicle_id = ?2),
                      trips AS (SELECT start_at, {UNREAD} AS unread FROM trip_energy, recorded
                                WHERE profile = ?1 AND vehicle_id = ?2
                                  AND (at IS NULL OR start_at < at))
                 SELECT COALESCE(
                   (SELECT MIN(start_at) FROM trips WHERE start_at >
                      (SELECT COALESCE(MAX(start_at), 0) FROM trips WHERE unread)),
                   (SELECT at FROM recorded))"
            ),
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        Ok(first.map(|at| local_day_key(at, SHANGHAI_OFFSET_MS)))
    }

    /// Oldest first.
    pub fn earlier_charges(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<EnergySessionRecord>> {
        let scope = params![profile, vehicle_id];
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, start_at, end_at, json_object('start', reading -> '$.start',
                    'end', reading -> '$.end') FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 ORDER BY start_at",
        )?;
        let trips = stmt
            .query_map(scope, |row| {
                let reading: String = row.get(3)?;
                let reading: TripReading = serde_json::from_str(&reading).unwrap_or_default();
                Ok(Trip {
                    id: row.get(0)?,
                    start_at: row.get(1)?,
                    end_at: row.get(2)?,
                    start: reading.start,
                    end: reading.end,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = self.conn.prepare(
            "SELECT kind = 'swap', start_at, COALESCE(end_at, start_at) FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let known = stmt
            .query_map(scope, |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<Vec<(bool, i64, i64)>>>()?;

        // Whether something is known to have happened after each trip.
        let mut explained = vec![false; trips.len()];
        for (swap, from, to) in known {
            // The trips that began before it was over; the last one of them can still have been running.
            let after = trips.partition_point(|trip| trip.start_at <= to);
            for index in (0..after).rev() {
                let left = trips.get(index + 1).map_or(i64::MAX, |next| next.start_at);
                if left < from {
                    break;
                }
                explained[index] |= to >= trips[index].end_at;
            }
            if swap {
                let off = |trip: &Trip| (trip.end_at - from - ARRIVAL_MS).abs();
                let around = after.saturating_sub(2)..(after + 1).min(trips.len());
                let nearest = around.min_by_key(|index| off(&trips[*index]));
                if let Some(index) = nearest.filter(|index| off(&trips[*index]) <= NEAR_MS) {
                    explained[index] = true;
                }
            }
        }

        let charges = trips
            .windows(2)
            .zip(explained)
            .filter_map(|(pair, explained)| {
                let [before, after] = pair else { return None };
                let (from, to) = (before.end?, after.start?);
                let kwh = round2(to.kwh - from.kwh);
                let hours = (after.start_at - before.end_at) as f64 / 3_600_000.0;
                let plausible = to.soc - from.soc >= MIN_GAIN && kwh > 0.0 && kwh <= MAX_KW * hours;
                (plausible && !explained).then(|| EnergySessionRecord {
                    id: format!("nio-{}", before.id),
                    profile: profile.to_string(),
                    vehicle_id: vehicle_id.to_string(),
                    kind: EnergyKind::Charge,
                    source: SessionSource::Trips,
                    start_at: before.end_at,
                    end_at: Some(after.start_at),
                    duration_min: None,
                    start_soc: Some(from.soc),
                    end_soc: Some(to.soc),
                    start_range_km: None,
                    end_range_km: None,
                    start_mileage: None,
                    end_mileage: None,
                    energy_kwh: Some(kwh),
                    energy_source: EnergySource::SocDelta,
                    max_power_w: None,
                    station_name: None,
                    address: None,
                    lat: None,
                    lng: None,
                    geofence_id: None,
                    geofence_name: None,
                    order_no: None,
                    order_cost: None,
                    geofence_cost: None,
                    manual_cost: None,
                    cost: None,
                    cost_source: CostSource::None,
                    currency: "CNY".to_string(),
                    notes: None,
                    confidence: Confidence::Medium,
                    created_at: before.end_at,
                    updated_at: before.end_at,
                })
            });
        Ok(charges.collect())
    }
}
