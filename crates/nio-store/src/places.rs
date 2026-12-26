//! Where the car has been standing, worked out from the recorded positions.

use nio_core::energy::round2;
use nio_core::parking::build_stays;
use nio_core::{haversine_meters, is_valid_gps, match_geofence, state_of_position};
use nio_core::{GeofenceRecord, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::place_names::address_at;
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
    /// Charge lost while standing, in percentage points.
    pub idle_soc: f64,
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

impl Store {
    pub fn place_history(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<PlaceHistory> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let fences = self.list_geofences(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        let mut groups: Vec<Group> = Vec::new();
        for stay in build_stays(&positions) {
            let end = stay.end_at.unwrap_or(now).max(stay.start_at);
            let (lat, lng) = (Some(stay.lat), Some(stay.lng));
            let index = find(&groups, &fences, lat, lng).unwrap_or_else(|| {
                let fence = match_geofence(&fences, lat, lng);
                groups.push(Group {
                    fence: fence.map(|fence| fence.id.clone()),
                    place: Place {
                        name: fence.map(|fence| fence.name.clone()),
                        address: address_at(&names, lat, lng),
                        lat: fence.map_or(stay.lat, |fence| fence.lat),
                        lng: fence.map_or(stay.lng, |fence| fence.lng),
                        visits: 0,
                        minutes: 0,
                        idle_soc: 0.0,
                        first_at: stay.start_at,
                        last_at: stay.start_at,
                        arrivals: [0; 24],
                    },
                });
                groups.len() - 1
            });
            let place = &mut groups[index].place;
            place.visits += 1;
            place.minutes += (end - stay.start_at) / 60_000;
            place.last_at = end;
            let hour = (stay.start_at + SHANGHAI_OFFSET_MS).div_euclid(HOUR_MS) % 24;
            place.arrivals[hour as usize] += 1;
            let from = positions.partition_point(|pos| pos.ts < stay.start_at);
            let to = positions.partition_point(|pos| pos.ts <= end);
            for pair in positions[from..to].windows(2) {
                let standing = pair.iter().all(|pos| state_of_position(pos) == "parked");
                if let (true, Some(before), Some(after)) = (standing, pair[0].soc, pair[1].soc) {
                    place.idle_soc += (before - after).max(0.0);
                }
            }
        }

        let mut routes: BTreeMap<(usize, usize), (i64, f64, i64)> = BTreeMap::new();
        for drive in self.list_drives(profile, vehicle_id, Some(100_000))? {
            let from = find(&groups, &fences, drive.start_lat, drive.start_lng);
            let to = find(&groups, &fences, drive.end_lat, drive.end_lng);
            if let (Some(from), Some(to)) = (from, to) {
                let route = routes.entry((from, to)).or_default();
                route.0 += 1;
                route.1 += drive.distance_km;
                route.2 += drive.duration_min;
            }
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
                place.idle_soc = round2(place.idle_soc);
                place
            })
            .collect();
        Ok(PlaceHistory { places, routes })
    }
}
