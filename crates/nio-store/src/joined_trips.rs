//! Trips the owner joined in NIO's app. NIO then has one trip for days of driving, and in its answer
//! the trips it was made of, which the app shows as 「原旅程」. Taken apart into these, every day gets
//! its own distance, see ADR 0045. Without them the breaks in the track have to do. Worked out from
//! what is saved about the trip, so it also works for cars that were sold and accounts that were
//! signed out.

use std::collections::HashMap;

use nio_core::energy::round2;
use nio_core::haversine_meters;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::trip_answers::{address_of, time_ms, TripAnswers};
use crate::trip_energy::{TripReading, EARLIER};
use crate::trip_routes::{Pace, TripRoute};
use crate::{Result, Store};

/// A shorter stop, such as at a swap station, does not end the leg.
const STOP_MS: i64 = 30 * 60_000;
/// Slower than this across a break the car stood for most of it. Faster, it was driven without a
/// signal.
const STANDING_KMH: f64 = 10.0;
/// Shorter ones are the car being moved, or the position wandering about.
const MIN_LEG_KM: f64 = 0.1;
/// Across a longer break nothing is known about the power. NIO thins out the track of a long trip to
/// about a point a minute.
const MAX_POINT_GAP_MS: i64 = 5 * 60_000;
/// So many trips are written at once: the database is not kept from others for long.
const AT_ONCE: usize = 500;

/// The trips NIO names may miss this much of the whole, or this part of it.
const MISSING_KM: f64 = 1.0;
const MISSING_PART: f64 = 0.01;
/// How long a trip took comes in whole minutes.
const ROUNDED_MS: i64 = 30_000;

/// One drive of a joined trip. The energy is shared out by the power along the track, and so is the
/// distance by its length when NIO does not name the trips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leg {
    pub start_at: i64,
    pub end_at: i64,
    pub km: f64,
    /// `None` when NIO does not say what the trip took.
    pub kwh: Option<f64>,
    pub start: (f64, f64),
    pub end: (f64, f64),
    /// As NIO names the places; only when it names the trips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// One of the trips that were joined, as NIO has it.
struct Original {
    start_at: i64,
    end_at: i64,
    km: f64,
    from: Option<String>,
    to: Option<String>,
}

/// From `atom_trips` of an answer about a trip of `km` that ended at `end_at`, oldest first. Empty
/// when it was not joined, or when they are not all there: then the distance would not add up.
fn originals_of(trips: &[Value], end_at: i64, km: f64) -> Vec<Original> {
    let trips = trips.iter().map(|trip| {
        let start_at = time_ms(&trip["start_time"])?;
        let minutes = trip["journey_duration_by_minutes"].as_i64();
        let end_at = time_ms(&trip["end_time"]).filter(|at| *at > start_at);
        Some(Original {
            start_at,
            end_at: end_at.or(minutes.map(|minutes| start_at + minutes * 60_000))?,
            km: trip["trip_odometer"].as_f64()?,
            from: address_of(&trip["start_location"]),
            to: address_of(&trip["end_location"]),
        })
    });
    let mut trips = trips.collect::<Option<Vec<_>>>().unwrap_or_default();
    trips.retain(|trip| trip.km > 0.0);
    trips.sort_by_key(|trip| trip.start_at);
    for index in 1..trips.len() {
        trips[index - 1].end_at = trips[index - 1].end_at.min(trips[index].start_at);
    }
    // NIO rounds how long a trip took to minutes.
    if let Some(last) = trips.last_mut() {
        if (last.end_at - end_at).abs() < 60_000 {
            last.end_at = end_at;
        }
    }
    let sum: f64 = trips.iter().map(|trip| trip.km).sum();
    if trips.len() < 2 || (sum - km).abs() > MISSING_KM + km * MISSING_PART {
        return Vec::new();
    }
    trips
}

/// By the id of the trip, when those of its legs began that this app did not record itself. A trip
/// that was not joined is its own only leg.
pub(crate) type EarlierLegs = HashMap<String, Vec<i64>>;

/// From one point of the track to another, without a stop in between.
struct Stretch {
    first: usize,
    last: usize,
    km: f64,
    kwh: f64,
}

/// `total` divided like `weights`; what the parts lose by rounding goes to the next one, so that
/// they add up.
fn shares(total: f64, weights: &[f64]) -> Vec<f64> {
    let sum: f64 = weights.iter().sum();
    let (mut gone, mut given) = (0.0, 0.0);
    let parts = weights.iter().map(|weight| {
        gone += weight;
        let until = round2(total * gone / sum);
        let part = round2(until - given);
        given = until;
        part
    });
    parts.collect()
}

/// `total` divided among drives of so many km and kWh along the track. Where the power is missing, a
/// drive counts like the others for its length.
fn energy_shares(total: f64, drives: &[(f64, f64)]) -> Vec<Option<f64>> {
    if total <= 0.0 {
        return vec![None; drives.len()];
    }
    let known = drives.iter().filter(|(_, kwh)| *kwh > 0.0);
    let (km, kwh) = known.fold((0.0, 0.0), |sum, drive| (sum.0 + drive.0, sum.1 + drive.1));
    let per_km = if km > 0.0 { kwh / km } else { 1.0 };
    let weight = |(km, kwh): &(f64, f64)| if *kwh > 0.0 { *kwh } else { km * per_km };
    let weights: Vec<_> = drives.iter().map(weight).collect();
    shares(total, &weights).into_iter().map(Some).collect()
}

/// What was used from the point at `index` to the next one, 0 when that is not known.
fn used_after(points: &[(i64, f64, f64)], pace: &[Pace], index: usize) -> f64 {
    let gap = points[index + 1].0 - points[index].0;
    let power = pace.get(index).zip(pace.get(index + 1));
    power
        .filter(|_| gap <= MAX_POINT_GAP_MS)
        .map_or(0.0, |(from, to)| {
            (from.power + to.power) / 2.0 * gap as f64 / 3_600_000.0
        })
}

/// The track only says where each of them began and ended, and what it used.
fn legs_from(mut originals: Vec<Original>, route: &TripRoute, kwh: f64) -> Vec<Leg> {
    let (points, pace) = (route.points(), route.pace());
    let Some(last_point) = points.len().checked_sub(1) else {
        return Vec::new();
    };
    // Where the car stopped is the last point, and the end may have been rounded down to before it.
    for index in 0..originals.len() {
        let next = originals
            .get(index + 1)
            .map_or(i64::MAX, |next| next.start_at);
        let trip = &mut originals[index];
        let until = (trip.end_at + ROUNDED_MS).min(next - 1);
        let last = points[..points.partition_point(|point| point.0 <= until)].last();
        trip.end_at = trip.end_at.max(last.map_or(0, |point| point.0));
    }
    let spans = originals.iter().map(|trip| {
        let from = points.partition_point(|point| point.0 < trip.start_at);
        let to = points.partition_point(|point| point.0 <= trip.end_at);
        if from < to {
            return (from, to - 1);
        }
        // No point on a short one: the nearest is where it was before or after.
        let off = |index: &usize| (points[*index].0 - trip.start_at).abs();
        let around = from.saturating_sub(1)..=from.min(last_point);
        let nearest = around.min_by_key(off).unwrap_or(last_point);
        (nearest, nearest)
    });
    let spans: Vec<_> = spans.collect();
    let drives = originals.iter().zip(&spans).map(|(trip, (first, last))| {
        let used = (*first..*last).map(|index| used_after(&points, &pace, index));
        (trip.km, used.sum())
    });
    let used = energy_shares(kwh, &drives.collect::<Vec<_>>());
    let legs = originals.into_iter().zip(spans).zip(used);
    legs.map(|((trip, (first, last)), kwh)| Leg {
        start_at: trip.start_at,
        end_at: trip.end_at,
        km: trip.km,
        kwh,
        start: (points[first].1, points[first].2),
        end: (points[last].1, points[last].2),
        from: trip.from,
        to: trip.to,
    })
    .collect()
}

/// By the breaks in the track. Empty when the trip was driven in one go. `time` is when it began and
/// ended.
fn legs_by_stops(route: &TripRoute, time: (i64, i64), km: f64, kwh: f64) -> Vec<Leg> {
    let (points, pace) = (route.points(), route.pace());
    let begin = |index| Stretch {
        first: index,
        last: index,
        km: 0.0,
        kwh: 0.0,
    };
    let mut stretches = Vec::new();
    let mut open = begin(0);
    for (index, pair) in points.windows(2).enumerate() {
        let [(from, lat, lng), (to, next_lat, next_lng)] = [pair[0], pair[1]];
        let gone = haversine_meters(lat, lng, next_lat, next_lng) / 1000.0;
        let hours = (to - from) as f64 / 3_600_000.0;
        if to - from >= STOP_MS && gone / hours < STANDING_KMH {
            stretches.push(std::mem::replace(&mut open, begin(index + 1)));
            continue;
        }
        (open.last, open.km) = (index + 1, open.km + gone);
        open.kwh += used_after(&points, &pace, index);
    }
    stretches.push(open);
    stretches.retain(|stretch| stretch.km >= MIN_LEG_KM);
    if stretches.len() < 2 || km <= 0.0 {
        return Vec::new();
    }
    let lengths: Vec<_> = stretches.iter().map(|stretch| stretch.km).collect();
    let drives: Vec<_> = stretches.iter().map(|part| (part.km, part.kwh)).collect();
    let used = energy_shares(kwh, &drives);
    let kms = shares(km, &lengths);
    let last_point = points.len() - 1;
    // The track begins and ends within moments of the trip.
    let or_trip = |at: i64, trip: i64, outer: bool| match outer && (at - trip).abs() < STOP_MS {
        true => trip,
        false => at,
    };
    let legs = stretches.iter().zip(kms).enumerate();
    legs.map(|(index, (stretch, km))| {
        let (start, end) = (points[stretch.first], points[stretch.last]);
        Leg {
            start_at: or_trip(start.0, time.0, stretch.first == 0),
            end_at: or_trip(end.0, time.1, stretch.last == last_point),
            km,
            kwh: used[index],
            start: (start.1, start.2),
            end: (end.1, end.2),
            from: None,
            to: None,
        }
    })
    .collect()
}

/// A trip that was not looked at yet, or before NIO's own trips were used: `legsFrom` is there once it
/// was, and `legs` with it, empty for nearly all.
const UNSPLIT: &str = "json_type(reading) = 'object' AND json_type(reading, '$.legsFrom') IS NULL
    AND json_type(route) = 'object'";
/// What nearly every trip says once it was looked at. Finding it spares SQLite the whole reading.
const WHOLE: &str = r#"instr(reading, '"legs":[]') > 0"#;
/// What `legsFrom` says: the trips NIO names, or the stops on the way.
const FROM_ORIGINALS: &str = "originals";
const FROM_STOPS: &str = "stops";

/// A row of `trip_energy`: the profile, the vehicle and the trip.
type Key = (String, String, String);

impl Store {
    /// Takes joined trips apart that were saved before that was done like today, of every car; how
    /// many trips were looked at. NIO is not asked: its answers are kept.
    pub fn split_joined_trips(&self) -> Result<usize> {
        let kept = TripAnswers::if_any(self)?;
        let originals = |(profile, vehicle_id, trip_id): &Key| match &kept {
            Some(kept) => kept.originals(profile, vehicle_id, trip_id),
            None => Ok(Vec::new()),
        };
        let mut seen = 0;
        loop {
            let done = self.split_trips("1", &[], originals)?;
            seen += done;
            if done < AT_ONCE {
                return Ok(seen);
            }
        }
    }

    /// The one trip that was just saved, from what NIO answered about it.
    pub fn split_trip(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        answer: Option<&Value>,
    ) -> Result<()> {
        let originals = answer.and_then(|answer| answer["atom_trips"].as_array());
        let which = "profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3";
        self.split_trips(which, &[profile, vehicle_id, trip_id], |_| {
            Ok(originals.cloned().unwrap_or_default())
        })?;
        Ok(())
    }

    /// `originals` gives the `atom_trips` of a trip.
    fn split_trips(
        &self,
        which: &str,
        scope: &[&str],
        originals: impl Fn(&Key) -> Result<Vec<Value>>,
    ) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT rowid, start_at, end_at, distance_km, reading, route, profile, vehicle_id, trip_id
             FROM trip_energy WHERE {which} AND {UNSPLIT} LIMIT {AT_ONCE}"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(scope))?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let reading: TripReading =
                serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default();
            let time: (i64, i64) = (row.get(1)?, row.get(2)?);
            let km = row.get(3)?;
            let (mut legs, mut from) = (Vec::new(), FROM_STOPS);
            if let Ok(route) = serde_json::from_str::<TripRoute>(&row.get::<_, String>(5)?) {
                let key = (row.get(6)?, row.get(7)?, row.get(8)?);
                legs = legs_from(
                    originals_of(&originals(&key)?, time.1, km),
                    &route,
                    reading.kwh,
                );
                if legs.is_empty() {
                    legs = legs_by_stops(&route, time, km, reading.kwh);
                } else {
                    from = FROM_ORIGINALS;
                }
            }
            found.push((row.get::<_, i64>(0)?, legs, from));
        }
        if found.is_empty() {
            return Ok(0);
        }
        let tx = crate::write_tx(&self.conn)?;
        for (row, legs, from) in &found {
            // Only what was looked at: it may have been read again meanwhile.
            tx.execute(
                &format!(
                    "UPDATE trip_energy
                     SET reading = json_set(reading, '$.legs', json(?2), '$.legsFrom', ?3)
                     WHERE rowid = ?1 AND {UNSPLIT}"
                ),
                params![row, serde_json::to_string(legs).unwrap_or_default(), from],
            )?;
        }
        tx.commit()?;
        Ok(found.len())
    }

    /// NIO's trips, or the legs of one, without a drive of our own at the same time. When the
    /// odometer did not move between the drives before and after, one of them has the distance
    /// already.
    pub(crate) fn earlier_legs(&self, profile: &str, vehicle_id: &str) -> Result<EarlierLegs> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT trip_id, start_at FROM (
               SELECT profile, vehicle_id, trip_id, start_at, end_at, distance_km FROM trip_energy
               WHERE profile = ?1 AND vehicle_id = ?2
                 AND ({WHOLE} OR COALESCE(json_array_length(reading, '$.legs'), 0) = 0)
               UNION ALL
               SELECT profile, vehicle_id, trip_id, leg.value ->> 'startAt',
                      leg.value ->> 'endAt', leg.value ->> 'km'
               FROM (SELECT * FROM trip_energy
                     WHERE profile = ?1 AND vehicle_id = ?2 AND NOT {WHOLE}),
                    json_each(reading, '$.legs') AS leg
             ) AS trip WHERE {EARLIER}"
        ))?;
        let rows = stmt.query_map(params![profile, vehicle_id, nio_core::DAY_MS], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        let mut out = EarlierLegs::new();
        for row in rows {
            let (id, start_at): (String, i64) = row?;
            out.entry(id).or_default().push(start_at);
        }
        Ok(out)
    }
}
