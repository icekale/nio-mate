//! Trips the owner joined in NIO's app. NIO then has one trip for days of driving, with the stops in
//! between only visible as breaks in its track. Taken apart there, every day gets its own distance,
//! see ADR 0045. Worked out from what is saved about the trip, so it also works for cars that were
//! sold and accounts that were signed out.

use std::collections::HashMap;

use nio_core::energy::round2;
use nio_core::haversine_meters;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::trip_energy::{TripReading, EARLIER};
use crate::trip_routes::TripRoute;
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

/// One drive of a joined trip. NIO only has the totals: the distance is shared out by the length of
/// the track, the energy by the power along it.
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

/// Empty when the trip was driven in one go. `time` is when it began and ended.
fn legs_of(route: &TripRoute, time: (i64, i64), km: f64, kwh: f64) -> Vec<Leg> {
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
        let power = pace.get(index).zip(pace.get(index + 1));
        if let Some((from, to)) = power.filter(|_| hours * 3_600_000.0 <= MAX_POINT_GAP_MS as f64) {
            open.kwh += (from.power + to.power) / 2.0 * hours;
        }
    }
    stretches.push(open);
    stretches.retain(|stretch| stretch.km >= MIN_LEG_KM);
    if stretches.len() < 2 || km <= 0.0 {
        return Vec::new();
    }
    let lengths: Vec<_> = stretches.iter().map(|stretch| stretch.km).collect();
    let powers: Vec<_> = stretches.iter().map(|part| part.kwh.max(0.0)).collect();
    // Where the power is missing on a part of the way, it would get none of the energy.
    let by_power = powers.iter().all(|kwh| *kwh > 0.0);
    let used = (kwh > 0.0).then(|| shares(kwh, if by_power { &powers } else { &lengths }));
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
            kwh: used.as_ref().map(|used| used[index]),
            start: (start.1, start.2),
            end: (end.1, end.2),
        }
    })
    .collect()
}

/// A trip that was not looked at yet: `legs` is there once it was, empty for nearly all.
const UNSPLIT: &str = "json_type(reading) = 'object' AND json_type(reading, '$.legs') IS NULL
    AND json_type(route) = 'object'";

impl Store {
    /// Takes joined trips apart that were saved before that was done, of every car; how many trips
    /// were looked at.
    pub fn split_joined_trips(&self) -> Result<usize> {
        let mut seen = 0;
        loop {
            let done = self.split_trips("1", &[])?;
            seen += done;
            if done < AT_ONCE {
                return Ok(seen);
            }
        }
    }

    /// The one trip that was just saved.
    pub(crate) fn split_trip(&self, profile: &str, vehicle_id: &str, trip_id: &str) -> Result<()> {
        let which = "profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3";
        self.split_trips(which, &[profile, vehicle_id, trip_id])?;
        Ok(())
    }

    fn split_trips(&self, which: &str, scope: &[&str]) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT rowid, start_at, end_at, distance_km, reading, route FROM trip_energy
             WHERE {which} AND {UNSPLIT} LIMIT {AT_ONCE}"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(scope), |row| {
            let reading: TripReading =
                serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default();
            let time = (row.get(1)?, row.get(2)?);
            let km = row.get(3)?;
            let route = serde_json::from_str::<TripRoute>(&row.get::<_, String>(5)?);
            let legs = route.map(|route| legs_of(&route, time, km, reading.kwh));
            Ok((row.get::<_, i64>(0)?, legs.unwrap_or_default()))
        })?;
        let found = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        if found.is_empty() {
            return Ok(0);
        }
        let tx = crate::write_tx(&self.conn)?;
        for (row, legs) in &found {
            // Only what was looked at: it may have been read again meanwhile.
            tx.execute(
                &format!(
                    "UPDATE trip_energy SET reading = json_set(reading, '$.legs', json(?2))
                     WHERE rowid = ?1 AND {UNSPLIT}"
                ),
                params![row, serde_json::to_string(legs).unwrap_or_default()],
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
                 AND COALESCE(json_array_length(reading, '$.legs'), 0) = 0
               UNION ALL
               SELECT profile, vehicle_id, trip_id, leg.value ->> 'startAt',
                      leg.value ->> 'endAt', leg.value ->> 'km'
               FROM trip_energy, json_each(reading, '$.legs') AS leg
               WHERE profile = ?1 AND vehicle_id = ?2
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
