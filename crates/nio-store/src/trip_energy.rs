//! What NIO measured on a trip: the energy it took, how much came back while braking, and how the
//! consumption followed the speed. Read for the trips around software updates and the recent ones.
//! With how much the trip climbed, worked out from the land. Where the car went is not kept.

use std::collections::BTreeMap;

use nio_core::{local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

const DOCUMENT: &str = "trip_months";
const RECENT_MS: i64 = 90 * DAY_MS;
/// This long before and after an update.
const AROUND_MS: i64 = 30 * DAY_MS;
/// On a shorter trip the energy is too coarse, it comes in steps of 0.1 kWh.
const MIN_KM: f64 = 5.0;
/// The months that have not settled are listed again after this long.
const LIST_AGAIN_MS: i64 = 6 * 60 * 60 * 1000;
/// NIO's trips start and end within minutes of the recorded ones.
const NEAR_MS: i64 = 10 * 60 * 1000;

/// Without the squares of land there is no climb; they are asked for again after this long.
const TERRAIN_AGAIN_MS: i64 = 60 * 60 * 1000;

/// One stretch of the trip, added up by speed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeedUse {
    pub km: f64,
    pub kwh: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TripReading {
    /// Everything the trip took.
    pub kwh: f64,
    /// The part of it that moved the car, in percent. The rest is climate, cabin and electronics.
    pub driving: Option<f64>,
    /// The part of the driving energy that came back while slowing down, in percent.
    pub recovered: Option<f64>,
    pub accelerations: Option<i64>,
    pub brakings: Option<i64>,
    pub turns: Option<i64>,
    /// By the lower end of the speed band, in steps of 20 km/h.
    pub speeds: BTreeMap<u16, SpeedUse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub climb: Option<Climb>,
}

/// In metres.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Climb {
    pub up: i64,
    pub down: i64,
    pub lowest: i64,
    pub highest: i64,
}

/// A trip to open, and what for.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedTrip {
    pub id: String,
    pub energy: bool,
    pub climb: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedTrip {
    pub id: String,
    pub start_at: i64,
    pub end_at: i64,
    pub distance_km: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripEnergy {
    pub start_at: i64,
    pub end_at: i64,
    pub distance_km: f64,
    #[serde(flatten)]
    pub reading: TripReading,
}

/// When a version was installed. For the first one on record it comes from the car itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub name: Option<String>,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TripEnergies {
    /// Newest first.
    pub trips: Vec<TripEnergy>,
    /// Newest first.
    pub updates: Vec<Installed>,
}

fn month_of(at: i64) -> String {
    local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string()
}

impl Store {
    /// The updates of this car. A car says when its version was installed, so the one it already
    /// had at the first sample has a date too.
    pub fn installed_versions(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Installed>> {
        let history = self.software_history(profile, vehicle_id)?;
        let mut updates = history.updates;
        updates.sort_by_key(|entry| entry.update.start_at);
        let mut out = Vec::new();
        for (index, entry) in updates.into_iter().enumerate() {
            let own: Option<i64> = self
                .conn
                .query_row(
                    "SELECT json_extract(json, '$.data.status.fota_status.sample_time')
                     FROM vehicle_snapshots
                     WHERE profile = ?1 AND vehicle_id = ?2 AND json_valid(json)
                       AND json_extract(json, '$.data.status.fota_status.current_version') = ?3
                       AND json_extract(json, '$.data.status.fota_status.fota_status') = 0
                     ORDER BY sampled_at LIMIT 1",
                    params![profile, vehicle_id, entry.update.version],
                    |row| row.get::<_, Option<f64>>(0),
                )
                .optional()?
                .flatten()
                .map(|at| at as i64)
                .filter(|at| *at > 1_000_000_000_000);
            // The snapshots go after 90 days: what they said is kept.
            let at = match own {
                Some(at) => at,
                None if index == 0 => match self.kept_install(profile, vehicle_id)? {
                    Some(at) => at,
                    None => continue,
                },
                None => entry.update.start_at,
            };
            out.push(Installed {
                version: entry.update.version,
                name: entry.release.name,
                at,
            });
        }
        out.reverse();
        Ok(out)
    }

    fn trip_months(&self, profile: &str, vehicle_id: &str) -> Result<TripMonths> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    fn write_trip_months(
        &self,
        profile: &str,
        vehicle_id: &str,
        saved: &TripMonths,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    fn kept_install(&self, profile: &str, vehicle_id: &str) -> Result<Option<i64>> {
        Ok(self.trip_months(profile, vehicle_id)?.first_install)
    }

    /// The times worth reading: lately, and around every update.
    fn wanted_spans(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Vec<(i64, i64)>> {
        let updates = self.installed_versions(profile, vehicle_id)?;
        let mut spans = vec![(now - RECENT_MS, now)];
        spans.extend(
            updates
                .iter()
                .map(|update| (update.at - AROUND_MS, (update.at + AROUND_MS).min(now))),
        );
        if let Some(first) = updates.last() {
            let mut saved = self.trip_months(profile, vehicle_id)?;
            if saved.first_install != Some(first.at) {
                saved.first_install = Some(first.at);
                self.write_trip_months(profile, vehicle_id, &saved, now)?;
            }
        }
        Ok(spans)
    }

    /// Months to list, newest first: those in reach that were never listed, or before they ended.
    pub fn unlisted_trip_months(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<String>> {
        let spans = self.wanted_spans(profile, vehicle_id, now)?;
        let saved = self.trip_months(profile, vehicle_id)?;
        let mut months: Vec<String> = Vec::new();
        for (from, to) in spans {
            let first = month_of(from);
            let mut month = Some(month_of(to));
            while let Some(current) = month.filter(|month| *month >= first) {
                month = shift_month(&current, -1);
                months.push(current);
            }
        }
        months.sort();
        months.dedup();
        months.reverse();
        months.retain(|month| {
            saved.listed.get(month).is_none_or(|at| {
                // Listed at least a day after its end: nothing new will come.
                let settled = month_of(at - DAY_MS) > *month;
                !settled && now - at >= LIST_AGAIN_MS
            })
        });
        Ok(months)
    }

    pub fn save_trip_list(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        trips: &[ListedTrip],
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for trip in trips {
            tx.execute(
                "INSERT INTO trip_energy (profile, vehicle_id, trip_id, start_at, end_at, distance_km)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(profile, vehicle_id, trip_id) DO NOTHING",
                params![
                    profile,
                    vehicle_id,
                    trip.id,
                    trip.start_at,
                    trip.end_at,
                    trip.distance_km
                ],
            )?;
        }
        tx.commit()?;
        let mut saved = self.trip_months(profile, vehicle_id)?;
        saved.listed.insert(month.to_string(), now);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// Trips to open, newest first. The climb is only shown with a recorded drive, so the other
    /// trips go without.
    pub fn unread_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
        climb: bool,
        now: i64,
    ) -> Result<Vec<WantedTrip>> {
        let spans = self.wanted_spans(profile, vehicle_id, now)?;
        let failed_at = self.trip_months(profile, vehicle_id)?.terrain_failed_at;
        let climb = climb && failed_at.is_none_or(|at| now - at >= TERRAIN_AGAIN_MS);
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, start_at, read_at IS NULL AS energy,
                    ?4 AND json_type(reading, '$.climb') IS NULL
                    AND (read_at IS NULL OR reading IS NOT NULL)
                    AND EXISTS (
                      SELECT 1 FROM drives
                      WHERE drives.profile = trip_energy.profile
                        AND drives.vehicle_id = trip_energy.vehicle_id
                        AND drives.start_at BETWEEN trip_energy.start_at - ?5
                                                AND trip_energy.start_at + ?5
                        AND ABS(drives.end_at - trip_energy.end_at) <= ?5
                    ) AS climb
             FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND distance_km >= ?3 AND (energy OR climb)
             ORDER BY start_at DESC",
        )?;
        let wanted = params![profile, vehicle_id, MIN_KM, climb, NEAR_MS];
        let rows = stmt.query_map(wanted, |row| {
            let trip = WantedTrip {
                id: row.get(0)?,
                energy: row.get(2)?,
                climb: row.get(3)?,
            };
            Ok((trip, row.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (trip, at) = row?;
            if spans.iter().any(|(from, to)| (*from..=*to).contains(&at)) {
                out.push(trip);
            }
        }
        Ok(out)
    }

    /// `None` when the trip does not say well enough where it went; it is not opened again.
    pub fn save_trip_climb(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        climb: Option<Climb>,
    ) -> Result<()> {
        let text = serde_json::to_string(&climb).unwrap_or_default();
        self.conn.execute(
            "UPDATE trip_energy SET reading = json_set(reading, '$.climb', json(?4))
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3 AND reading IS NOT NULL",
            params![profile, vehicle_id, trip_id, text],
        )?;
        Ok(())
    }

    pub fn save_terrain_failed(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let mut saved = self.trip_months(profile, vehicle_id)?;
        saved.terrain_failed_at = Some(now);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// `None` when NIO has no such trip any more.
    pub fn save_trip_reading(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        reading: Option<&TripReading>,
        now: i64,
    ) -> Result<()> {
        let text = reading.and_then(|reading| serde_json::to_string(reading).ok());
        self.conn.execute(
            "UPDATE trip_energy SET reading = ?4, read_at = ?5
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id, text, now],
        )?;
        Ok(())
    }

    pub fn trip_energies(&self, profile: &str, vehicle_id: &str) -> Result<TripEnergies> {
        Ok(TripEnergies {
            trips: self.read_trips(profile, vehicle_id, i64::MIN, i64::MAX)?,
            updates: self.installed_versions(profile, vehicle_id)?,
        })
    }

    fn read_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<TripEnergy>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at, end_at, distance_km, reading FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND reading IS NOT NULL
               AND start_at BETWEEN ?3 AND ?4
             ORDER BY start_at DESC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, from, to], |row| {
            Ok(TripEnergy {
                start_at: row.get(0)?,
                end_at: row.get(1)?,
                distance_km: row.get(2)?,
                reading: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// NIO's record of a drive, when both began and ended at about the same time.
    pub fn trip_of_drive(
        &self,
        profile: &str,
        vehicle_id: &str,
        start_at: i64,
        end_at: i64,
    ) -> Result<Option<TripEnergy>> {
        let near = self.read_trips(profile, vehicle_id, start_at - NEAR_MS, start_at + NEAR_MS)?;
        Ok(near
            .into_iter()
            .filter(|trip| (trip.end_at - end_at).abs() <= NEAR_MS)
            .min_by_key(|trip| (trip.start_at - start_at).abs() + (trip.end_at - end_at).abs()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TripMonths {
    /// When each month was listed.
    listed: BTreeMap<String, i64>,
    /// When the version of the first sample was installed.
    first_install: Option<i64>,
    /// When the land could not be read.
    terrain_failed_at: Option<i64>,
}
