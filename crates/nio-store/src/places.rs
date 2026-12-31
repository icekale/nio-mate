//! Where the car has been standing, worked out from the recorded positions and, for the time before
//! them, from the trips NIO recorded.

use nio_core::energy::round2;
use nio_core::parking::{build_stays, idle_soc};
use nio_core::{haversine_meters, is_valid_gps, match_geofence};
use nio_core::{GeofenceRecord, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::place_names::{address_at, PlaceName};
use crate::{Result, Store};

/// Stays closer than this belong to one place; parking spots of one car park vary that much.
const SAME_PLACE_METERS: f64 = 200.0;
const HOUR_MS: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// Name of the geofence; other places have none.
    pub name: Option<String>,
    pub address: Option<String>,
    pub lat: f64,
    pub lng: f64,
    pub visits: i64,
    pub minutes: i64,
    /// Charge lost while standing, in percentage points, and in how many minutes.
    pub idle_soc: f64,
    pub idle_minutes: i64,
    pub first_at: i64,
    pub last_at: i64,
    /// Arrivals per hour of the day in China.
    pub arrivals: [i64; 24],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    /// Positions in `places`.
    pub from: usize,
    pub to: usize,
    pub count: i64,
    pub average_km: f64,
    pub average_minutes: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceHistory {
    /// Most visited first.
    pub places: Vec<Place>,
    /// Most driven first.
    pub routes: Vec<Route>,
    /// Trips NIO recorded that were not opened yet to learn where they went.
    pub unmapped: i64,
}

struct Group {
    fence: Option<String>,
    place: Place,
}

fn find(
    groups: &[Group],
    fences: &[GeofenceRecord],
    lat: Option<f64>,
    lng: Option<f64>,
) -> Option<usize> {
    if !is_valid_gps(lat, lng) {
        return None;
    }
    let (lat, lng) = (lat?, lng?);
    if let Some(fence) = match_geofence(fences, Some(lat), Some(lng)) {
        return groups
            .iter()
            .position(|group| group.fence.as_ref() == Some(&fence.id));
    }
    let distance = |group: &Group| haversine_meters(group.place.lat, group.place.lng, lat, lng);
    groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.fence.is_none())
        .map(|(index, group)| (index, distance(group)))
        .filter(|(_, meters)| *meters <= SAME_PLACE_METERS)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// The groups so far, and what gives a new one its name.
struct Places {
    groups: Vec<Group>,
    fences: Vec<GeofenceRecord>,
    names: Vec<PlaceName>,
}

impl Places {
    /// The car came to stand here at `from` and left at `to`.
    fn visit(
        &mut self,
        lat: f64,
        lng: f64,
        mut address: Option<String>,
        from: i64,
        to: i64,
    ) -> &mut Place {
        let (some_lat, some_lng) = (Some(lat), Some(lng));
        let index = find(&self.groups, &self.fences, some_lat, some_lng).unwrap_or_else(|| {
            let fence = match_geofence(&self.fences, some_lat, some_lng);
            self.groups.push(Group {
                fence: fence.map(|fence| fence.id.clone()),
                place: Place {
                    name: fence.map(|fence| fence.name.clone()),
                    address: address_at(&self.names, some_lat, some_lng).or(address.take()),
                    lat: fence.map_or(lat, |fence| fence.lat),
                    lng: fence.map_or(lng, |fence| fence.lng),
                    visits: 0,
                    minutes: 0,
                    idle_soc: 0.0,
                    idle_minutes: 0,
                    first_at: from,
                    last_at: from,
                    arrivals: [0; 24],
                },
            });
            self.groups.len() - 1
        });
        let place = &mut self.groups[index].place;
        // The first time may have been a stop of a joined trip, which has no name.
        place.address = place.address.take().or(address);
        place.visits += 1;
        place.minutes += (to - from) / 60_000;
        place.last_at = to;
        let hour = (from + SHANGHAI_OFFSET_MS).div_euclid(HOUR_MS) % 24;
        place.arrivals[hour as usize] += 1;
        place
    }
}

impl Store {
    pub fn place_history(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<PlaceHistory> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let mut places = Places {
            groups: Vec::new(),
            fences: self.list_geofences(profile, vehicle_id)?,
            names: self.place_names(profile, vehicle_id)?,
        };
        let recorded = positions.first().map_or(i64::MAX, |pos| pos.ts);
        for stay in self.earlier_stays(profile, vehicle_id, recorded)? {
            let place = places.visit(stay.lat, stay.lng, stay.address, stay.from, stay.to);
            if let Some(lost) = stay.lost_soc {
                place.idle_soc += lost;
                place.idle_minutes += (stay.to - stay.from) / 60_000;
            }
        }
        for stay in build_stays(&positions) {
            let end = stay.end_at.unwrap_or(now).max(stay.start_at);
            let place = places.visit(stay.lat, stay.lng, None, stay.start_at, end);
            let from = positions.partition_point(|pos| pos.ts < stay.start_at);
            let to = positions.partition_point(|pos| pos.ts <= end);
            place.idle_soc += idle_soc(&positions[from..to]);
            place.idle_minutes += (end - stay.start_at) / 60_000;
        }

        let Places { groups, fences, .. } = places;
        let mut routes: BTreeMap<(usize, usize), (i64, f64, i64)> = BTreeMap::new();
        let mut driven =
            |start: (Option<f64>, Option<f64>), end: (Option<f64>, Option<f64>), km, minutes| {
                let from = find(&groups, &fences, start.0, start.1);
                let to = find(&groups, &fences, end.0, end.1);
                if let (Some(from), Some(to)) = (from, to) {
                    let route = routes.entry((from, to)).or_default();
                    route.0 += 1;
                    route.1 += km;
                    route.2 += minutes;
                }
            };
        for drive in self.list_drives(profile, vehicle_id, Some(100_000))? {
            let start = (drive.start_lat, drive.start_lng);
            driven(
                start,
                (drive.end_lat, drive.end_lng),
                drive.distance_km,
                drive.duration_min,
            );
        }
        for trip in self.earlier_drives(profile, vehicle_id)? {
            for leg in &trip.legs {
                let start = (Some(leg.start_lat), Some(leg.start_lng));
                let end = (Some(leg.end_lat), Some(leg.end_lng));
                driven(start, end, leg.distance_km, leg.duration_min);
            }
            if !trip.legs.is_empty() {
                continue;
            }
            let start = (trip.start_lat, trip.start_lng);
            driven(
                start,
                (trip.end_lat, trip.end_lng),
                trip.distance_km,
                trip.duration_min,
            );
        }

        let mut order: Vec<usize> = (0..groups.len()).collect();
        order.sort_by_key(|&index| {
            let place = &groups[index].place;
            std::cmp::Reverse((place.visits, place.minutes))
        });
        let rank = |index: usize| order.iter().position(|&other| other == index).unwrap_or(0);
        let mut routes: Vec<Route> = routes
            .into_iter()
            .map(|((from, to), (count, km, minutes))| Route {
                from: rank(from),
                to: rank(to),
                count,
                average_km: round2(km / count as f64),
                average_minutes: minutes / count,
            })
            .collect();
        routes.sort_by_key(|route| (std::cmp::Reverse(route.count), route.from, route.to));
        let places = order
            .iter()
            .map(|&index| {
                let mut place = groups[index].place.clone();
                place.idle_soc = round2(place.idle_soc.max(0.0));
                place
            })
            .collect();
        Ok(PlaceHistory {
            places,
            routes,
            unmapped: self.unmapped_trips(profile, vehicle_id)?,
        })
    }
}
