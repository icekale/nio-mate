//! Everything that belongs on one map: the way of every drive, and where the car was charged.

use nio_core::{is_valid_gps, DAY_MS};
use rusqlite::params;
use serde::Serialize;

use crate::place_names::address_at;
use crate::trip_routes::{simplified, trips_of};
use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub start_at: i64,
    pub distance_km: f64,
    /// Latitude and longitude, oldest first.
    pub points: Vec<(f64, f64)>,
}

/// One charge or battery swap; without coordinates it cannot be shown on the map.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyStop {
    pub kind: String,
    pub start_at: i64,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub place: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMap {
    pub tracks: Vec<Track>,
    pub stops: Vec<EnergyStop>,
}

/// About a metre, which is all a map needs.
fn rounded(lat: f64, lng: f64) -> (f64, f64) {
    ((lat * 1e5).round() / 1e5, (lng * 1e5).round() / 1e5)
}

/// Years of trips are on the map at once; what a line leaves out is narrower than the line itself.
const LINE_METRES: f64 = 10.0;

impl Store {
    pub fn track_map(&self, profile: &str, vehicle_id: &str) -> Result<TrackMap> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let mut tracks = Vec::new();
        let mut routes = self.trip_routes(profile, vehicle_id)?;
        let line = |points: &[(i64, f64, f64)]| {
            let points: Vec<_> = points.iter().map(|(_, lat, lng)| (*lat, *lng)).collect();
            simplified(&points, LINE_METRES)
        };
        let trips = self.listed_trips(profile, vehicle_id, 0, i64::MAX)?;
        for drive in self.list_drives(profile, vehicle_id, Some(100_000))? {
            // NIO's points lie closer together.
            let first = trips.partition_point(|trip| trip.start_at < drive.start_at - DAY_MS);
            let last = trips.partition_point(|trip| trip.start_at <= drive.end_at);
            let time = (drive.start_at, drive.end_at);
            let parts = trips_of(&trips[first..last], time, drive.distance_km);
            let parts = parts.iter().map(|trip| routes.get(&trip.id));
            let parts: Option<Vec<_>> = parts.collect();
            let parts = parts.unwrap_or_default().into_iter();
            let way: Vec<_> = parts.flat_map(|route| route.points()).collect();
            if way.len() >= 2 {
                tracks.push(Track {
                    start_at: drive.start_at,
                    distance_km: drive.distance_km,
                    points: line(&way),
                });
                continue;
            }
            let from = positions.partition_point(|pos| pos.ts < drive.start_at);
            let to = positions.partition_point(|pos| pos.ts <= drive.end_at);
            // The ends come from the stops around the drive, which may lie outside its time.
            let mut points: Vec<(f64, f64)> = [(drive.start_lat, drive.start_lng)]
                .into_iter()
                .chain(positions[from..to].iter().map(|pos| (pos.lat, pos.lng)))
                .chain([(drive.end_lat, drive.end_lng)])
                .filter(|(lat, lng)| is_valid_gps(*lat, *lng))
                .filter_map(|(lat, lng)| Some(rounded(lat?, lng?)))
                .collect();
            points.dedup();
            if points.len() >= 2 {
                tracks.push(Track {
                    start_at: drive.start_at,
                    distance_km: drive.distance_km,
                    points,
                });
            }
        }

        for trip in self.earlier_drives(profile, vehicle_id)? {
            let route = trip
                .id
                .strip_prefix("nio-")
                .and_then(|id| routes.remove(id));
            let points = route.map_or(Vec::new(), |route| route.points());
            let legs = trip.legs.iter();
            let mut parts: Vec<_> = legs
                .map(|leg| (leg.start_at, leg.end_at, leg.distance_km))
                .collect();
            if parts.is_empty() {
                parts.push((trip.start_at, trip.end_at, trip.distance_km));
            }
            for (start_at, end_at, distance_km) in parts {
                let points = if !trip.legs.is_empty() {
                    let from = points.partition_point(|point| point.0 < start_at);
                    let to = points.partition_point(|point| point.0 <= end_at);
                    &points[from..to.max(from)]
                } else {
                    &points[..]
                };
                if points.len() >= 2 {
                    tracks.push(Track {
                        start_at,
                        distance_km,
                        points: line(points),
                    });
                }
            }
        }

        let names = self.place_names(profile, vehicle_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT kind, start_at, lat, lng,
                    COALESCE(NULLIF(station_name, ''), NULLIF(geofence_name, ''))
             FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2 ORDER BY start_at DESC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok(EnergyStop {
                kind: row.get(0)?,
                start_at: row.get(1)?,
                lat: row.get(2)?,
                lng: row.get(3)?,
                place: row.get(4)?,
            })
        })?;
        let mut stops = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let charges = self.earlier_charges(profile, vehicle_id)?.into_iter();
        stops.extend(charges.map(|charge| {
            EnergyStop {
                kind: charge.kind.as_str().to_string(),
                start_at: charge.start_at,
                lat: charge.lat,
                lng: charge.lng,
                place: charge
                    .station_name
                    .or(charge.geofence_name)
                    .or(charge.address),
            }
        }));
        stops.sort_by_key(|stop| std::cmp::Reverse(stop.start_at));
        for stop in &mut stops {
            if !is_valid_gps(stop.lat, stop.lng) {
                (stop.lat, stop.lng) = (None, None);
            }
            if stop.place.is_none() {
                stop.place = address_at(&names, stop.lat, stop.lng);
            }
        }
        Ok(TrackMap { tracks, stops })
    }
}
