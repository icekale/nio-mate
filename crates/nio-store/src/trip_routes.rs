//! Where NIO's trips went: from before this app was installed, or while it was off. Kept as WGS-84
//! like the recorded positions, with the names NIO gives to both ends.

use std::collections::HashMap;

use nio_core::{match_geofence, GeofenceRecord};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::trip_energy::EarlierDrive;
use crate::{DrivePositionSample, Result, Store};

/// Not opened since routes are kept. A trip that NIO no longer has, or that has none, is `null` in
/// JSON, so that it is not asked for again.
pub(crate) const UNMAPPED: &str = "(route IS NULL AND (read_at IS NULL OR reading IS NOT NULL))";
/// About a metre.
const SCALE: f64 = 1e5;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TripRoute {
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub from: Option<String>,
    pub to: Option<String>,
    /// Seconds, latitude and longitude of each point as the difference to the one before, written
    /// like Google's encoded polylines: years of trips take a few megabytes. Empty where only the
    /// ends were asked for.
    #[serde(default)]
    line: String,
}

fn push(line: &mut String, value: i64) {
    let mut value = if value < 0 { !(value << 1) } else { value << 1 };
    while value >= 32 {
        line.push(char::from((value & 31) as u8 + 32 + 63));
        value >>= 5;
    }
    line.push(char::from(value as u8 + 63));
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
        let mut line = String::new();
        let mut last = [0; 3];
        for (at, lat, lng) in points {
            let scaled = |value: &f64| (value * SCALE).round() as i64;
            let next = [at / 1000, scaled(lat), scaled(lng)];
            for (next, last) in next.iter().zip(last) {
                push(&mut line, next - last);
            }
            last = next;
        }
        Some(Self {
            start,
            end,
            from,
            to,
            line,
        })
    }

    pub fn points(&self) -> Vec<(i64, f64, f64)> {
        let (mut values, mut value, mut shift) = (Vec::new(), 0i64, 0);
        for byte in self.line.bytes() {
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
        let mut last = [0; 3];
        let (steps, _) = values.as_chunks::<3>();
        steps
            .iter()
            .map(|step| {
                for (last, step) in last.iter_mut().zip(step) {
                    *last += step;
                }
                let degrees = |value: i64| value as f64 / SCALE;
                (last[0] * 1000, degrees(last[1]), degrees(last[2]))
            })
            .collect()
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
    /// `None` when NIO does not say where the trip went; what was known of it before stays.
    pub fn save_trip_route(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        route: Option<&TripRoute>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE trip_energy SET route = CASE WHEN ?4 = 'null' THEN COALESCE(route, ?4) ELSE ?4 END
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
    pub(crate) fn unmapped_trips(&self, profile: &str, vehicle_id: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM trip_energy
                 WHERE profile = ?1 AND vehicle_id = ?2 AND {UNMAPPED}"
            ),
            params![profile, vehicle_id],
            |row| row.get(0),
        )?)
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
            let points = route.flatten().map_or(Vec::new(), |route| route.points());
            points
                .into_iter()
                .map(|(sampled_at, lat, lng)| DrivePositionSample {
                    sampled_at,
                    lat,
                    lng,
                    soc: None,
                    range_km: None,
                    mileage: None,
                    vehicle_state: None,
                    charge_state: None,
                })
                .collect()
        }))
    }

    /// The `earlier_drives` with the geofences at both ends, and the category the rules give them.
    pub fn labelled_earlier_drives(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<EarlierDrive>> {
        let fences = self.list_geofences(profile, vehicle_id)?;
        let rules = self.drive_rules(profile, vehicle_id)?;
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
        }
        Ok(drives)
    }
}
