//! Where NIO's trips went: from before this app was installed, or while it was off. Kept as WGS-84
//! like the recorded positions, with the names NIO gives to both ends.

use std::collections::HashMap;

use nio_core::{match_geofence, DriveRecord, GeofenceRecord, DAY_MS};
use rusqlite::{params, types::ValueRef, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::place_names::address_at;
use crate::trip_energy::{Climb, EarlierDrive, ListedTrip, MIN_KM};
use crate::{DrivePositionSample, Result, Store};

/// Not opened since routes are kept. A trip that NIO no longer has, or that has none, is `null` in
/// JSON, so that it is not asked for again.
pub(crate) const UNMAPPED: &str = "(route IS NULL AND (read_at IS NULL OR reading IS NOT NULL))";
/// Opened before the speed was kept with the route.
pub(crate) const UNPACED: &str =
    "(json_type(route) = 'object' AND json_type(route, '$.pace') IS NULL)";
/// About a metre.
const SCALE: f64 = 1e5;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TripRoute {
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub from: Option<String>,
    pub to: Option<String>,
    /// Seconds, latitude and longitude of each point, see `pack`. Empty where only the ends were
    /// asked for.
    #[serde(default)]
    line: String,
    /// What `Pace` has at each point, power in tenths of a kW; empty when NIO does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pace: Option<String>,
    /// Metres above the sea at each point; empty when it cannot be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heights: Option<String>,
}

/// The ends of a `TripRoute`, read without the rest: that is nearly all of what is saved.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RouteEnds {
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub from: Option<String>,
    pub to: Option<String>,
}

/// From the column `route`; `None` as well when the trip has none.
pub(crate) fn route_ends(saved: ValueRef) -> rusqlite::Result<Option<RouteEnds>> {
    let text = saved.as_str_or_null()?;
    Ok(text.and_then(|text| serde_json::from_str::<Option<RouteEnds>>(text).ok()?))
}

/// By the id of the trip, the names of where it began and ended.
pub(crate) type TripEnds = HashMap<String, (Option<String>, Option<String>)>;

/// How the car went at a point of the route.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pace {
    /// In km/h.
    pub speed: f64,
    /// In kW, below 0 while energy comes back.
    pub power: f64,
    /// NIO's `np_status`: 0 off, 1 cruise control, 2 Pilot, 3 NOP+ on motorways, 4 in cities.
    pub assist: Option<i64>,
}

/// A trip whose climb is not worked out yet.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatTrip {
    pub id: String,
    pub distance_km: f64,
    pub route: TripRoute,
}

fn push(line: &mut String, value: i64) {
    let mut value = if value < 0 { !(value << 1) } else { value << 1 };
    while value >= 32 {
        line.push(char::from((value & 31) as u8 + 32 + 63));
        value >>= 5;
    }
    line.push(char::from(value as u8 + 63));
}

/// Each row as the difference to the one before, written like Google's encoded polylines: years of
/// trips take a few megabytes.
fn pack<const N: usize>(rows: impl Iterator<Item = [i64; N]>) -> String {
    let mut line = String::new();
    let mut last = [0; N];
    for row in rows {
        for (value, last) in row.iter().zip(last) {
            push(&mut line, value - last);
        }
        last = row;
    }
    line
}

fn unpack<const N: usize>(line: &str) -> Vec<[i64; N]> {
    let (mut values, mut value, mut shift) = (Vec::new(), 0i64, 0);
    for byte in line.bytes() {
        let part = i64::from(byte) - 63;
        value |= (part & 31) << shift;
        shift += 5;
        if part < 32 {
            values.push(if value & 1 == 1 {
                !(value >> 1)
            } else {
                value >> 1
            });
            (value, shift) = (0, 0);
        }
    }
    let mut last = [0; N];
    let (steps, _) = values.as_chunks::<N>();
    let rows = steps.iter().map(|step| {
        for (last, step) in last.iter_mut().zip(step) {
            *last += step;
        }
        last
    });
    rows.collect()
}

impl TripRoute {
    /// `points` are the time in milliseconds, the latitude and the longitude, oldest first.
    pub fn new(
        points: &[(i64, f64, f64)],
        from: Option<String>,
        to: Option<String>,
    ) -> Option<Self> {
        let place = |(_, lat, lng): &(i64, f64, f64)| {
            let rounded = |value: f64| (value * SCALE).round() / SCALE;
            (rounded(*lat), rounded(*lng))
        };
        let (start, end) = (place(points.first()?), place(points.last()?));
        let scaled = |value: &f64| (value * SCALE).round() as i64;
        let rows = points
            .iter()
            .map(|(at, lat, lng)| [at / 1000, scaled(lat), scaled(lng)]);
        Some(Self {
            start,
            end,
            from,
            to,
            line: pack(rows),
            pace: None,
            heights: None,
        })
    }

    /// One for each of the points.
    pub fn with_pace(mut self, pace: &[Pace]) -> Self {
        let rows = pace.iter().map(|pace| {
            let tenths = (pace.power * 10.0).round() as i64;
            [pace.speed.round() as i64, tenths, pace.assist.unwrap_or(-1)]
        });
        self.pace = Some(pack(rows));
        self
    }

    pub fn points(&self) -> Vec<(i64, f64, f64)> {
        let degrees = |value: i64| value as f64 / SCALE;
        let rows = unpack(&self.line).into_iter();
        rows.map(|[at, lat, lng]| (at * 1000, degrees(lat), degrees(lng)))
            .collect()
    }

    /// As many as there are points, or none.
    pub fn pace(&self) -> Vec<Pace> {
        let rows = unpack(self.pace.as_deref().unwrap_or_default()).into_iter();
        rows.map(|[speed, power, assist]| Pace {
            speed: speed as f64,
            power: power as f64 / 10.0,
            assist: (assist >= 0).then_some(assist),
        })
        .collect()
    }

    fn samples(&self) -> Vec<DrivePositionSample> {
        let pace = self.pace();
        let heights: Vec<[i64; 1]> = unpack(self.heights.as_deref().unwrap_or_default());
        let points = self.points().into_iter().enumerate();
        points
            .map(|(index, (sampled_at, lat, lng))| DrivePositionSample {
                sampled_at,
                lat,
                lng,
                speed: pace.get(index).map(|pace| pace.speed),
                power: pace.get(index).map(|pace| pace.power),
                height: heights.get(index).map(|[metres]| *metres as f64),
                assist: pace.get(index).and_then(|pace| pace.assist),
                ..Default::default()
            })
            .collect()
    }
}

/// NIO's trips that make up a drive of our own, oldest first; none when they miss a part of it.
pub(crate) fn trips_of(
    trips: &[ListedTrip],
    drive: (i64, i64),
    distance_km: f64,
) -> Vec<&ListedTrip> {
    let within = trips.iter().filter(|trip| {
        let shared = trip.end_at.min(drive.1) - trip.start_at.max(drive.0);
        shared * 2 > trip.end_at - trip.start_at
    });
    let within: Vec<_> = within.collect();
    let km: f64 = within.iter().map(|trip| trip.distance_km).sum();
    let whole = (distance_km * 0.8..=distance_km * 1.25 + 1.0).contains(&km);
    if whole {
        within
    } else {
        Vec::new()
    }
}

/// Leaves out the points that lie within `metres` of the line between the ones that are kept.
pub(crate) fn simplified(points: &[(f64, f64)], metres: f64) -> Vec<(f64, f64)> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let wide = first.0.to_radians().cos();
    let flat = |(lat, lng): (f64, f64)| (lng * wide * 111_320.0, lat * 111_320.0);
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut open = vec![(0, points.len() - 1)];
    while let Some((from, to)) = open.pop() {
        let (a, b) = (flat(points[from]), flat(points[to]));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx * dx + dy * dy;
        let off = |index: usize| {
            let p = flat(points[index]);
            let along = match length {
                0.0 => 0.0,
                _ => (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0),
            };
            (p.0 - a.0 - along * dx).hypot(p.1 - a.1 - along * dy)
        };
        let farthest = (from + 1..to)
            .map(|index| (index, off(index)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, _)) = farthest.filter(|(_, off)| *off > metres) {
            keep[index] = true;
            open.extend([(from, index), (index, to)]);
        }
    }
    let kept = points.iter().zip(keep).filter(|(_, keep)| *keep);
    kept.map(|(point, _)| *point).collect()
}

impl Store {
    /// `None` when NIO does not say where the trip went; what was known of it before stays. So do
    /// the heights as long as the way is the same.
    pub fn save_trip_route(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        route: Option<&TripRoute>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE trip_energy SET route = CASE WHEN ?4 = 'null'
               THEN COALESCE(json_insert(route, '$.pace', ''), ?4)
               WHEN route ->> '$.line' = ?4 ->> '$.line' AND json_type(route, '$.heights') = 'text'
               THEN json_set(?4, '$.heights', route ->> '$.heights') ELSE ?4 END
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![
                profile,
                vehicle_id,
                trip_id,
                serde_json::to_string(&route).unwrap_or_default()
            ],
        )?;
        Ok(())
    }

    /// How many trips still have to be opened to learn where they went.
    pub fn unmapped_trips(&self, profile: &str, vehicle_id: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM trip_energy
                 WHERE profile = ?1 AND vehicle_id = ?2 AND {UNMAPPED}"
            ),
            params![profile, vehicle_id],
            |row| row.get(0),
        )?)
    }

    /// Where one trip began and ended.
    pub(crate) fn trip_ends(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
    ) -> Result<Option<RouteEnds>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT route FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
        )?;
        let ends = stmt.query_row(params![profile, vehicle_id, trip_id], |row| {
            route_ends(row.get_ref(0)?)
        });
        Ok(ends.optional()?.flatten())
    }

    /// By the number of the trip.
    pub(crate) fn trip_routes(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<HashMap<String, TripRoute>> {
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, route FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND route IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, route) = row?;
            if let Ok(Some(route)) = serde_json::from_str(&route) {
                out.insert(id, route);
            }
        }
        Ok(out)
    }

    /// The way of one of the `earlier_drives`; empty when it is not known.
    pub fn earlier_positions(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
    ) -> Result<Option<Vec<DrivePositionSample>>> {
        let Some(trip_id) = id.strip_prefix("nio-") else {
            return Ok(None);
        };
        let route: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT route FROM trip_energy
                 WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
                params![profile, vehicle_id, trip_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(route.map(|route| {
            let route =
                route.and_then(|text| serde_json::from_str::<Option<TripRoute>>(&text).ok());
            route.flatten().map_or(Vec::new(), |route| route.samples())
        }))
    }

    /// The trips that began within these times, oldest first.
    pub(crate) fn listed_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<ListedTrip>> {
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, start_at, end_at, distance_km FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND start_at BETWEEN ?3 AND ?4
             ORDER BY start_at",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, from, to], |row| {
            Ok(ListedTrip {
                id: row.get(0)?,
                start_at: row.get(1)?,
                end_at: row.get(2)?,
                distance_km: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The trips that began since `from`, oldest first, and what NIO calls both ends of each.
    pub(crate) fn named_trips(
        &self,
        profile: &str,
        vehicle_id: &str,
        from: i64,
    ) -> Result<(Vec<ListedTrip>, TripEnds)> {
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, route ->> '$.from', route ->> '$.to' FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3
               AND json_type(route) = 'object'",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, from], |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
        })?;
        let ends = rows.collect::<rusqlite::Result<_>>()?;
        Ok((
            self.listed_trips(profile, vehicle_id, from, i64::MAX)?,
            ends,
        ))
    }

    /// The way of a drive this app recorded, as NIO has it: every ten seconds instead of once a
    /// minute, with the speed. Empty when it is not known.
    pub fn track_of_drive(
        &self,
        profile: &str,
        vehicle_id: &str,
        drive: &DriveRecord,
    ) -> Result<Vec<DrivePositionSample>> {
        let (from, to) = (drive.start_at, drive.end_at);
        let trips = self.listed_trips(profile, vehicle_id, from - DAY_MS, to)?;
        let mut track = Vec::new();
        for trip in trips_of(&trips, (from, to), drive.distance_km) {
            let id = format!("nio-{}", trip.id);
            let part = self.earlier_positions(profile, vehicle_id, &id)?;
            let part = part.filter(|part| !part.is_empty());
            let Some(part) = part else {
                return Ok(Vec::new());
            };
            track.extend(part);
        }
        Ok(track)
    }

    /// The newest first; none while the land is left alone after a failure.
    pub fn trips_without_climb(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<FlatTrip>> {
        if self.terrain_failed_lately(profile, vehicle_id, now)? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, distance_km, route FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND distance_km >= ?3 AND reading IS NOT NULL
               AND json_type(route, '$.pace') IS NOT NULL
               AND json_type(route, '$.heights') IS NULL
             ORDER BY start_at DESC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, MIN_KM], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?;
        let mut trips = Vec::new();
        for row in rows {
            let (id, distance_km, route) = row?;
            if let Ok(route) = serde_json::from_str(&route) {
                trips.push(FlatTrip {
                    id,
                    distance_km,
                    route,
                });
            }
        }
        Ok(trips)
    }

    /// `heights` are the metres at each point of the route. `None` when the route does not say well
    /// enough where the trip went; it is not asked about again.
    pub fn save_trip_climb(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        climb: Option<(Climb, &[f64])>,
    ) -> Result<()> {
        let metres = climb.map_or(&[][..], |(_, heights)| heights).iter();
        let heights = pack(metres.map(|height| [height.round() as i64]));
        let climb = serde_json::to_string(&climb.map(|(climb, _)| climb)).unwrap_or_default();
        self.conn.execute(
            "UPDATE trip_energy SET reading = json_set(reading, '$.climb', json(?4)),
                                    route = json_set(route, '$.heights', ?5)
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id, climb, heights],
        )?;
        Ok(())
    }

    /// The `earlier_drives` with the geofences at both ends, and the category the rules give them.
    pub fn labelled_earlier_drives(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<EarlierDrive>> {
        let fences = self.list_geofences(profile, vehicle_id)?;
        let rules = self.drive_rules(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        let mut drives = self.earlier_drives(profile, vehicle_id)?;
        for drive in drives.iter_mut().filter(|drive| drive.end_lat.is_some()) {
            let start = match_geofence(&fences, drive.start_lat, drive.start_lng);
            let end = match_geofence(&fences, drive.end_lat, drive.end_lng);
            let id = |fence: Option<&GeofenceRecord>| fence.map(|fence| fence.id.clone());
            let (from, to) = (id(start), id(end));
            let rule = rules
                .iter()
                .find(|rule| rule.matches(from.as_deref(), to.as_deref()));
            drive.start_place = start.map(|fence| fence.name.clone());
            drive.end_place = end.map(|fence| fence.name.clone());
            drive.category = rule.map(|rule| rule.category.clone());
            drive.category_source = rule.map(|_| "rule");
            let fence =
                |lat, lng| Some(match_geofence(&fences, Some(lat), Some(lng))?.name.clone());
            let name = |lat, lng| address_at(&names, Some(lat), Some(lng));
            for leg in &mut drive.legs {
                leg.start_place = fence(leg.start_lat, leg.start_lng);
                leg.end_place = fence(leg.end_lat, leg.end_lng);
                let (start, end) = (leg.start_address.take(), leg.end_address.take());
                leg.start_address = start.or_else(|| name(leg.start_lat, leg.start_lng));
                leg.end_address = end.or_else(|| name(leg.end_lat, leg.end_lng));
            }
            // At both ends NIO's name says more, unless this app recorded the leg there itself.
            if let Some(first) = drive.legs.first_mut() {
                let known = drive.start_address.take().or(first.start_address.take());
                (drive.start_address, first.start_address) = (known.clone(), known);
            }
            if let Some(last) = drive.legs.last_mut() {
                let known = drive.end_address.take().or(last.end_address.take());
                (drive.end_address, last.end_address) = (known.clone(), known);
            }
        }
        Ok(drives)
    }
}
