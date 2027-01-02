//! The trips NIO recorded, with when and how far; they reach back to before this app was installed.
//! What NIO measured on one of them: the energy it took, what the battery held before and after, how
//! much came back while braking, and how the consumption followed the speed. With how much the trip
//! climbed, worked out from the land. Where the car went is in `trip_routes`.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use nio_core::energy::round2;
use nio_core::{local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::joined_trips::Leg;
use crate::nop_energy::NopEnergy;
use crate::statistics::month_sql;
use crate::swap_readings::Charge;
use crate::trip_routes::{route_ends, RouteEnds, UNMAPPED, UNPACED};
use crate::{Result, Store};

const DOCUMENT: &str = "trip_months";
/// Never opened, or before the energy in the battery was kept with it.
pub(crate) const UNREAD: &str =
    "(read_at IS NULL OR (reading IS NOT NULL AND json_type(reading, '$.start') IS NULL))";
/// The trips in `earlier_drives`, of the profile ?1 and the vehicle ?2; ?3 is a day.
pub(crate) const EARLIER: &str =
    "profile = ?1 AND vehicle_id = ?2 AND distance_km > 0 AND NOT EXISTS (
       SELECT 1 FROM drives
       WHERE drives.profile = trip.profile AND drives.vehicle_id = trip.vehicle_id
         AND drives.start_at BETWEEN trip.start_at - ?3 AND trip.end_at
         AND drives.end_at >= trip.start_at
     ) AND COALESCE(
       (SELECT end_mileage FROM drives
        WHERE drives.profile = trip.profile AND drives.vehicle_id = trip.vehicle_id
          AND drives.start_at < trip.start_at ORDER BY drives.start_at DESC LIMIT 1)
       < (SELECT start_mileage FROM drives
          WHERE drives.profile = trip.profile AND drives.vehicle_id = trip.vehicle_id
            AND drives.start_at > trip.start_at ORDER BY drives.start_at LIMIT 1), 1)";
const RECENT_MS: i64 = 90 * DAY_MS;
/// This long before and after an update.
const AROUND_MS: i64 = 30 * DAY_MS;
/// On a shorter trip the energy is too coarse to compare, it comes in steps of 0.1 kWh.
pub(crate) const MIN_KM: f64 = 5.0;
/// The months that have not settled are listed again after this long.
const LIST_AGAIN_MS: i64 = 6 * 60 * 60 * 1000;
/// NIO lists a trip within minutes of its end. After a drive of our own the month is listed again
/// this long after it, as long as the trip is not there.
const LIST_AFTER_MS: [i64; 2] = [15 * 60 * 1000, 60 * 60 * 1000];
/// NIO's trips start and end within minutes of the recorded ones.
const NEAR_MS: i64 = 10 * 60 * 1000;

/// Before a car stood still for so many months nobody had it yet, or NIO keeps nothing older.
const QUIET_MONTHS: usize = 6;
/// This many months that NIO does not show, and none that it does, mean that it shows nothing of the car.
const HIDDEN_MONTHS: usize = 3;
/// NIO handed over its first cars.
const FIRST_MONTH: &str = "2018-06";

/// After a failure the squares of land are asked for again after this long.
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
    /// What the battery held when the trip began and ended. Trips read by an earlier version lack
    /// both, which is not the same as `null`: those are read again.
    pub start: Option<Charge>,
    pub end: Option<Charge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub climb: Option<Climb>,
    /// In km when the trip began.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub odometer: Option<f64>,
    /// The highest speed on the way, in km/h.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_speed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assisted: Option<Assisted>,
}

/// How far and how long the car helped to drive, as NIO counts it. What NIO does not say is `None`,
/// which older trips have more of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Assisted {
    /// With NOP, or any other help with steering and speed.
    pub assisted_km: Option<f64>,
    pub assisted_seconds: Option<f64>,
    pub nop_km: Option<f64>,
    pub nop_highway_km: Option<f64>,
    pub nop_city_km: Option<f64>,
    pub nop_seconds: Option<f64>,
    /// Nobody had to take over, and nobody braked hard.
    pub zero_touch: Option<bool>,
    pub zero_hard_brake: Option<bool>,
}

/// In metres.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Climb {
    pub up: i64,
    pub down: i64,
    pub lowest: i64,
    pub highest: i64,
}

/// A trip whose weather is not known yet, with where and when it began and ended.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherTrip {
    pub id: String,
    pub start_at: i64,
    pub end_at: i64,
    pub start: (f64, f64),
    pub end: (f64, f64),
}

/// A trip to open.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedTrip {
    pub id: String,
    pub start_at: i64,
    /// One of the recent trips, or near a software update: these are compared on the pages, so they
    /// go before the many others.
    pub first: bool,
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

/// A trip that this app did not record itself: from before it was installed, or while it was off.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierDrive {
    pub id: String,
    pub start_at: i64,
    pub end_at: i64,
    pub distance_km: f64,
    pub duration_min: i64,
    /// Only for the trips that were opened.
    pub energy_kwh: Option<f64>,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_mileage: Option<f64>,
    pub end_mileage: Option<f64>,
    /// Only for the trips with a route.
    pub start_lat: Option<f64>,
    pub start_lng: Option<f64>,
    pub end_lat: Option<f64>,
    pub end_lng: Option<f64>,
    /// Only for the trips read since the speed is kept.
    pub max_speed_kmh: Option<f64>,
    /// What the weather archive says, as the car's own reading is gone.
    pub outside_temp_avg: Option<f64>,
    /// As NIO names the places.
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    /// These four are filled in by `labelled_earlier_drives`.
    pub start_place: Option<String>,
    pub end_place: Option<String>,
    pub category: Option<String>,
    pub category_source: Option<&'static str>,
    pub measured: Option<TripEnergy>,
    /// Always true; tells it from a recorded drive.
    pub from_nio: bool,
    /// Oldest first, only when the owner joined several in NIO's app and without those this app
    /// recorded itself. The numbers above are their sum.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub legs: Vec<EarlierLeg>,
    /// `originals` when NIO says how far each leg was, `stops` when that is estimated as well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legs_from: Option<String>,
}

/// One drive of a joined trip, with the names an `EarlierDrive` has.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierLeg {
    pub start_at: i64,
    pub end_at: i64,
    pub distance_km: f64,
    pub duration_min: i64,
    pub energy_kwh: Option<f64>,
    pub start_mileage: Option<f64>,
    pub end_mileage: Option<f64>,
    pub start_lat: f64,
    pub start_lng: f64,
    pub end_lat: f64,
    pub end_lng: f64,
    /// As NIO names the places. Where it does not, `labelled_earlier_drives` fills in the names that
    /// were looked up; the next two are from there as well.
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    pub start_place: Option<String>,
    pub end_place: Option<String>,
}

impl EarlierDrive {
    /// Leaves only the legs that began at `starts`: this app recorded the others itself.
    fn keep_legs(&mut self, all: &[Leg], from: Option<String>, starts: &[i64]) {
        let mut mileage = self.start_mileage;
        let mut legs = Vec::new();
        for leg in all {
            let from = mileage;
            mileage = from.map(|from| round2(from + leg.km));
            if starts.contains(&leg.start_at) {
                legs.push(EarlierLeg {
                    start_at: leg.start_at,
                    end_at: leg.end_at,
                    distance_km: leg.km,
                    duration_min: trip_minutes(leg.start_at, leg.end_at),
                    energy_kwh: leg.kwh,
                    start_mileage: from,
                    end_mileage: mileage,
                    start_lat: leg.start.0,
                    start_lng: leg.start.1,
                    end_lat: leg.end.0,
                    end_lng: leg.end.1,
                    start_address: leg.from.clone(),
                    end_address: leg.to.clone(),
                    start_place: None,
                    end_place: None,
                });
            }
        }
        let (Some(first), Some(last)) = (legs.first(), legs.last()) else {
            return;
        };
        // Of the first and the last day only.
        self.outside_temp_avg = None;
        self.duration_min = legs.iter().map(|leg| leg.duration_min).sum();
        if legs.len() < all.len() {
            self.distance_km = round2(legs.iter().map(|leg| leg.distance_km).sum());
            self.energy_kwh = legs.iter().map(|leg| leg.energy_kwh).sum();
            self.energy_kwh = self.energy_kwh.map(round2);
            self.start_mileage = first.start_mileage;
            // The legs in between are not in the distance.
            self.end_mileage = None;
            // What NIO measured is about all of them.
            self.measured = None;
            self.max_speed_kmh = None;
            if first.start_at > self.start_at {
                (self.start_soc, self.start_address) = (None, None);
                self.start_at = first.start_at;
                self.start_lat = Some(first.start_lat);
                self.start_lng = Some(first.start_lng);
            }
            if last.end_at < self.end_at {
                (self.end_soc, self.end_address) = (None, None);
                self.end_at = last.end_at;
                self.end_lat = Some(last.end_lat);
                self.end_lng = Some(last.end_lng);
            }
        }
        (self.legs, self.legs_from) = (legs, from);
    }
}

/// From a row of `earlier_drives`.
fn earlier_drive(row: &Row) -> rusqlite::Result<EarlierDrive> {
    let (start_at, end_at): (i64, i64) = (row.get(1)?, row.get(2)?);
    let distance_km: f64 = row.get(3)?;
    let reading = row.get::<_, Option<String>>(4)?;
    let route = route_ends(row.get_ref(5)?)?;
    let place = |pick: fn(&RouteEnds) -> (f64, f64)| route.as_ref().map(pick).unzip();
    let (start_lat, start_lng) = place(|route| route.start);
    let (end_lat, end_lng) = place(|route| route.end);
    let reading = reading.and_then(|text| serde_json::from_str::<TripReading>(&text).ok());
    let soc = |pick: fn(&TripReading) -> Option<Charge>| Some(pick(reading.as_ref()?)?.soc);
    let (start_soc, end_soc) = (soc(|trip| trip.start), soc(|trip| trip.end));
    let start_mileage = reading.as_ref().and_then(|reading| reading.odometer);
    let max_speed_kmh = reading.as_ref().and_then(|reading| reading.max_speed);
    let measured = reading
        .filter(|reading| reading.kwh > 0.0)
        .map(|reading| TripEnergy {
            start_at,
            end_at,
            distance_km,
            reading: TripReading {
                speeds: BTreeMap::new(),
                ..reading
            },
        });
    Ok(EarlierDrive {
        id: format!("nio-{}", row.get::<_, String>(0)?),
        start_at,
        end_at,
        distance_km,
        duration_min: trip_minutes(start_at, end_at),
        energy_kwh: measured.as_ref().map(|trip| trip.reading.kwh),
        start_soc,
        end_soc,
        start_mileage,
        end_mileage: start_mileage.map(|from| round2(from + distance_km)),
        start_lat,
        start_lng,
        end_lat,
        end_lng,
        max_speed_kmh,
        outside_temp_avg: row.get(6)?,
        start_address: route.as_ref().and_then(|route| route.from.clone()),
        end_address: route.and_then(|route| route.to),
        start_place: None,
        end_place: None,
        category: None,
        category_source: None,
        measured,
        from_nio: true,
        legs: Vec::new(),
        legs_from: None,
    })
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
    /// Over all trips.
    pub nop: Option<NopEnergy>,
}

fn month_of(at: i64) -> String {
    local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string()
}

/// The months still to read, newest first, going back until the car stood still for long enough, at
/// least to `until`. `driven` says whether the car moved in a month, `None` when it was not read.
pub(crate) fn months_back(
    last: &str,
    until: &str,
    driven: impl Fn(&str) -> Option<bool>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut quiet = 0;
    let mut current = Some(last.to_string());
    while let Some(month) = current.filter(|month| {
        month.as_str() >= FIRST_MONTH && (quiet < QUIET_MONTHS || month.as_str() >= until)
    }) {
        let known = driven(&month);
        quiet = if known == Some(true) { 0 } else { quiet + 1 };
        current = shift_month(&month, -1);
        if known.is_none() {
            out.push(month);
        }
    }
    out
}

/// The months that NIO turned down within the last day: the others are still asked for. `None` when it
/// turns down everything, going by when the others were `read`.
pub(crate) fn refused_lately(
    refused: &BTreeMap<String, i64>,
    mut read: impl Iterator<Item = i64>,
    now: i64,
) -> Option<BTreeSet<String>> {
    let lately = refused.iter().filter(|(_, at)| now - **at < DAY_MS);
    let lately: BTreeSet<String> = lately.map(|(month, _)| month.clone()).collect();
    // The month that still runs is read at least once a day.
    (lately.len() < HIDDEN_MONTHS || read.any(|at| now - at < 2 * DAY_MS)).then_some(lately)
}

/// The times whose trips are compared with each other: lately, and around every update.
fn compared_spans(updates: &[Installed], now: i64) -> Vec<(i64, i64)> {
    let mut spans = vec![(now - RECENT_MS, now)];
    spans.extend(
        updates
            .iter()
            .map(|update| (update.at - AROUND_MS, (update.at + AROUND_MS).min(now))),
    );
    spans
}

fn within(spans: &[(i64, i64)], at: i64) -> bool {
    spans.iter().any(|(from, to)| (*from..=*to).contains(&at))
}

pub(crate) fn trip_minutes(start_at: i64, end_at: i64) -> i64 {
    ((end_at - start_at + 30_000) / 60_000).max(1)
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

    /// Whether everything NIO has about the car has been read for the first time.
    pub(crate) fn all_imported(&self, profile: &str, vehicle_id: &str) -> Result<bool> {
        Ok(self.trip_months(profile, vehicle_id)?.imported_at.is_some())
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

    /// The snapshots go after 90 days, so what the oldest one said about its version is kept.
    fn keep_first_install(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let updates = self.installed_versions(profile, vehicle_id)?;
        if let Some(first) = updates.last() {
            let mut saved = self.trip_months(profile, vehicle_id)?;
            if saved.first_install != Some(first.at) {
                saved.first_install = Some(first.at);
                self.write_trip_months(profile, vehicle_id, &saved, now)?;
            }
        }
        Ok(())
    }

    /// Whether NIO shows no trips of this car at all, as opposed to a month here and there.
    pub fn trips_hidden(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<bool> {
        let saved = self.trip_months(profile, vehicle_id)?;
        Ok(refused_lately(&saved.refused, saved.listed.into_values(), now).is_none())
    }

    /// The month is left alone for a day.
    pub fn save_list_refused(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.trip_months(profile, vehicle_id)?;
        saved.refused.insert(month.to_string(), now);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// Months to list, newest first: those that were never listed, or before they ended. There can
    /// be older ones once these are listed.
    pub fn unlisted_trip_months(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<String>> {
        let TripMonths {
            listed, refused, ..
        } = self.trip_months(profile, vehicle_id)?;
        let Some(refused) = refused_lately(&refused, listed.values().copied(), now) else {
            return Ok(Vec::new());
        };
        let spans = compared_spans(&self.installed_versions(profile, vehicle_id)?, now);
        let until = spans.iter().map(|(from, _)| month_of(*from)).min();
        let driven = {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT DISTINCT {} FROM trip_energy WHERE profile = ?1 AND vehicle_id = ?2",
                month_sql("start_at")
            ))?;
            let rows = stmt.query_map(params![profile, vehicle_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<BTreeSet<String>>>()?
        };
        let known = |month: &str| {
            let asked = listed.contains_key(month) || refused.contains(month);
            asked.then(|| driven.contains(month))
        };
        let mut months = months_back(&month_of(now), &until.unwrap_or_default(), known);
        for (start_at, end_at) in self.unlisted_drives(profile, vehicle_id, now)? {
            let month = month_of(start_at);
            // Older lists are read again anyway.
            let listed_at = listed.get(&month).filter(|at| now - **at < LIST_AGAIN_MS);
            let due = |wait: &i64| {
                listed_at.is_some_and(|at| *at < end_at + wait) && end_at + wait <= now
            };
            if LIST_AFTER_MS.iter().any(due) && !months.contains(&month) {
                months.push(month);
            }
        }
        months.extend(listed.into_iter().filter_map(|(month, at)| {
            // Listed at least a day after its end: nothing new will come.
            let settled = month_of(at - DAY_MS) > month;
            (!settled && now - at >= LIST_AGAIN_MS).then_some(month)
        }));
        months.retain(|month| !refused.contains(month));
        months.sort();
        months.reverse();
        Ok(months)
    }

    /// When the drives of the last day began and ended that NIO has no trip of yet.
    fn unlisted_drives(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at, end_at FROM drives
             WHERE profile = ?1 AND vehicle_id = ?2 AND end_at > ?3 AND NOT EXISTS (
               SELECT 1 FROM trip_energy AS trip
               WHERE trip.profile = drives.profile AND trip.vehicle_id = drives.vehicle_id
                 AND trip.start_at < drives.end_at AND trip.end_at > drives.end_at - ?4)",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, now - DAY_MS, NEAR_MS], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The trips of a month. One that is gone from the list while another covers the same time was
    /// joined or split in NIO's app.
    pub fn save_trip_list(
        &self,
        profile: &str,
        vehicle_id: &str,
        month: &str,
        trips: &[ListedTrip],
        now: i64,
    ) -> Result<()> {
        let tx = crate::write_tx(&self.conn)?;
        let listed: Vec<_> = trips
            .iter()
            .map(
                |trip| serde_json::json!({"id": trip.id, "from": trip.start_at, "to": trip.end_at}),
            )
            .collect();
        tx.execute(
            "WITH listed AS (
               SELECT value ->> 'id' AS id, value ->> 'from' AS start_at, value ->> 'to' AS end_at
               FROM json_each(?3)
             )
             DELETE FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id NOT IN (SELECT id FROM listed)
               AND EXISTS (SELECT 1 FROM listed WHERE listed.start_at < trip_energy.end_at
                                                  AND listed.end_at > trip_energy.start_at)",
            params![profile, vehicle_id, serde_json::json!(listed).to_string()],
        )?;
        for trip in trips {
            tx.execute(
                "INSERT INTO trip_energy (profile, vehicle_id, trip_id, start_at, end_at, distance_km)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(profile, vehicle_id, trip_id) DO UPDATE SET
                   start_at = excluded.start_at, end_at = excluded.end_at,
                   distance_km = excluded.distance_km",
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
        saved.refused.remove(month);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// Trips to open, newest first: never read, or before everything that is kept today.
    pub fn unread_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<WantedTrip>> {
        self.keep_first_install(profile, vehicle_id, now)?;
        let spans = compared_spans(&self.installed_versions(profile, vehicle_id)?, now);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT trip_id, start_at, distance_km >= ?3 FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND ({UNREAD} OR {UNMAPPED} OR {UNPACED})
             ORDER BY start_at DESC"
        ))?;
        let rows = stmt.query_map(params![profile, vehicle_id, MIN_KM], |row| {
            let start_at = row.get(1)?;
            Ok(WantedTrip {
                id: row.get(0)?,
                start_at,
                first: row.get(2)? && within(&spans, start_at),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The trips that NIO opened once, oldest first, with when they ended.
    pub(crate) fn opened_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<(WantedTrip, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, start_at, end_at FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND reading IS NOT NULL ORDER BY start_at",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            let trip = WantedTrip {
                id: row.get(0)?,
                start_at: row.get(1)?,
                first: false,
            };
            Ok((trip, row.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// When the trip ended, and whether it is known where it went and how fast.
    pub fn trip_end(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
    ) -> Result<Option<(i64, bool)>> {
        let found = self.conn.query_row(
            "SELECT end_at, COALESCE(route ->> '$.pace', '') <> '' FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        );
        Ok(found.optional()?)
    }

    /// Without the squares of land there is no climb; they are asked for again after a while.
    pub(crate) fn terrain_failed_lately(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<bool> {
        let failed_at = self.trip_months(profile, vehicle_id)?.terrain_failed_at;
        Ok(failed_at.is_some_and(|at| now - at < TERRAIN_AGAIN_MS))
    }

    /// How many trips have been opened, and how many there are.
    pub(crate) fn trips_read(&self, profile: &str, vehicle_id: &str) -> Result<(i64, i64)> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*) - COALESCE(SUM({UNREAD}), 0), COUNT(*) FROM trip_energy
                 WHERE profile = ?1 AND vehicle_id = ?2"
            ),
            params![profile, vehicle_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn save_imported(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let mut saved = self.trip_months(profile, vehicle_id)?;
        if saved.imported_at.is_none() {
            saved.imported_at = Some(now);
            self.write_trip_months(profile, vehicle_id, &saved, now)?;
        }
        Ok(())
    }

    /// `None` once everything has been read for the first time. A car whose trips NIO does not show
    /// does not count.
    pub fn import_progress(
        &self,
        profile: &str,
        cars: &[String],
        now: i64,
    ) -> Result<Option<ImportProgress>> {
        let mut shown = Vec::new();
        let mut running = false;
        for car in cars {
            let profile = &self.keeper(profile, car)?;
            if !self.trips_refused(profile, car, now)? {
                running |= self.trip_months(profile, car)?.imported_at.is_none();
                shown.push((profile.clone(), car));
            }
        }
        if !running {
            return Ok(None);
        }
        let mut out = ImportProgress::default();
        for (profile, car) in &shown {
            out.orders += self.unread_swaps(profile, car, now)?.len();
            out.orders += self.unread_bills(profile, car, now)?.len();
            out.months += self.unread_months(profile, car, now)?.len();
            out.lists += self.unlisted_trip_months(profile, car, now)?.len();
            let (read, all) = self.trips_read(profile, car)?;
            (out.trips_read, out.trips) = (out.trips_read + read, out.trips + all);
        }
        if out.lists == 0 {
            let left = (out.orders * PER_ORDER + out.months) as i64 + out.trips - out.trips_read;
            out.seconds_left = Some((left as f64 * SECONDS_EACH).round() as i64);
        }
        Ok(Some(out))
    }

    pub fn save_terrain_failed(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let mut saved = self.trip_months(profile, vehicle_id)?;
        saved.terrain_failed_at = Some(now);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// The `earlier_drives` that went somewhere; none while the archive is left alone after a failure.
    pub fn trips_without_weather(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<WeatherTrip>> {
        let again = self.trip_months(profile, vehicle_id)?.weather_again_at;
        if again.is_some_and(|at| now < at) {
            return Ok(Vec::new());
        }
        let trips = self.earlier_drives(profile, vehicle_id)?.into_iter();
        Ok(trips
            // The weather at both ends says nothing about the days between them.
            .filter(|trip| trip.outside_temp_avg.is_none() && trip.legs.is_empty())
            .filter_map(|trip| {
                Some(WeatherTrip {
                    id: trip.id.strip_prefix("nio-")?.to_string(),
                    start_at: trip.start_at,
                    end_at: trip.end_at,
                    start: trip.start_lat.zip(trip.start_lng)?,
                    end: trip.end_lat.zip(trip.end_lng)?,
                })
            })
            .collect())
    }

    /// In °C.
    pub fn save_trip_weather(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        outside: f64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE trip_energy SET outside_temp = ROUND(?4, 1)
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id, outside],
        )?;
        Ok(())
    }

    /// Nothing is asked of the weather archive before `again`.
    pub fn save_weather_again(
        &self,
        profile: &str,
        vehicle_id: &str,
        again: i64,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.trip_months(profile, vehicle_id)?;
        saved.weather_again_at = Some(again);
        self.write_trip_months(profile, vehicle_id, &saved, now)
    }

    /// `None` when NIO has no such trip any more: what was read of it before stays, and it is not
    /// opened again.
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
            "UPDATE trip_energy SET read_at = ?5,
               route = CASE WHEN ?4 IS NULL
                 THEN COALESCE(json_insert(route, '$.pace', ''), 'null') ELSE route END,
               reading = CASE
               WHEN ?4 IS NULL THEN json_insert(reading, '$.start', NULL, '$.climb', NULL)
               WHEN json_type(reading, '$.climb') IS NULL THEN ?4
               ELSE json_set(?4, '$.climb', json(reading -> '$.climb')) END
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id, text, now],
        )?;
        Ok(())
    }

    /// The trips that are compared by speed and around updates; the rest only have a total.
    pub fn trip_energies(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<TripEnergies> {
        let updates = self.installed_versions(profile, vehicle_id)?;
        let spans = compared_spans(&updates, now);
        let mut trips = self.read_trips(profile, vehicle_id, i64::MIN, i64::MAX)?;
        trips.retain(|trip| trip.distance_km >= MIN_KM && within(&spans, trip.start_at));
        let nop = self.nop_energy(profile, vehicle_id)?;
        Ok(TripEnergies {
            trips,
            updates,
            nop,
        })
    }

    pub(crate) fn read_trips(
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

    /// Which trips are `earlier_drives`.
    pub(crate) fn earlier_ids(&self, profile: &str, vehicle_id: &str) -> Result<HashSet<String>> {
        Ok(self
            .earlier_legs(profile, vehicle_id)?
            .into_keys()
            .collect())
    }

    /// NIO's trips that this app did not record itself, newest first, see `earlier_legs`.
    pub fn earlier_drives(&self, profile: &str, vehicle_id: &str) -> Result<Vec<EarlierDrive>> {
        let missing = self.earlier_legs(profile, vehicle_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, start_at, end_at, distance_km, reading, route, outside_temp,
                    reading -> '$.legs', reading ->> '$.legsFrom'
             FROM trip_energy WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let mut rows = stmt.query(params![profile, vehicle_id])?;
        let mut drives = Vec::new();
        while let Some(row) = rows.next()? {
            let Some(starts) = missing.get(&row.get::<_, String>(0)?) else {
                continue;
            };
            let mut drive = earlier_drive(row)?;
            let legs = row.get::<_, Option<String>>(7)?;
            let legs = legs.and_then(|text| serde_json::from_str::<Vec<Leg>>(&text).ok());
            drive.keep_legs(&legs.unwrap_or_default(), row.get(8)?, starts);
            drives.push(drive);
        }
        // SQLite would sort the whole routes, through a file.
        drives.sort_by_key(|drive| std::cmp::Reverse(drive.start_at));
        Ok(drives)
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
            .filter(|trip| trip.distance_km >= MIN_KM && (trip.end_at - end_at).abs() <= NEAR_MS)
            .min_by_key(|trip| (trip.start_at - start_at).abs() + (trip.end_at - end_at).abs()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TripMonths {
    /// When each month was listed.
    listed: BTreeMap<String, i64>,
    /// When NIO did not show a month.
    refused: BTreeMap<String, i64>,
    /// When the version of the first sample was installed.
    first_install: Option<i64>,
    /// When the land could not be read.
    terrain_failed_at: Option<i64>,
    /// When the weather archive may be asked again.
    weather_again_at: Option<i64>,
    /// When everything NIO has about the car had been read for the first time.
    imported_at: Option<i64>,
}

/// What is left to read of the time before this app.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    /// Swaps and workshop visits.
    pub orders: usize,
    /// Months without the distance and energy of each day.
    pub months: usize,
    /// Months whose trips have not been listed. There can be more behind these.
    pub lists: usize,
    /// Trips that have been opened, of all that are listed.
    pub trips_read: i64,
    pub trips: i64,
    /// `None` while the number of trips is unknown.
    pub seconds_left: Option<i64>,
}

/// The pause before each question, and the time NIO takes to answer.
const SECONDS_EACH: f64 = 0.5;
/// Questions for a swap or a workshop visit.
const PER_ORDER: usize = 2;
