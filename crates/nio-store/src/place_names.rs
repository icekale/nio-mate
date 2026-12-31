//! Names of the places the car has parked at: looked up once, then kept with its records.

use nio_core::parking::build_stays;
use nio_core::{haversine_meters, is_valid_gps, match_geofence, DAY_MS};
use serde::{Deserialize, Serialize};

use crate::places::Place;
use crate::{Result, Store};

const DOCUMENT: &str = "place_names";
/// A name counts for everything this close to where it was looked up.
const SAME_PLACE_METERS: f64 = 150.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceName {
    pub lat: f64,
    pub lng: f64,
    /// Empty when the map service knows no name for this spot.
    pub name: String,
}

fn nearest(names: &[PlaceName], lat: Option<f64>, lng: Option<f64>) -> Option<&PlaceName> {
    if !is_valid_gps(lat, lng) {
        return None;
    }
    let (lat, lng) = (lat?, lng?);
    names
        .iter()
        .map(|place| (haversine_meters(place.lat, place.lng, lat, lng), place))
        .filter(|(meters, _)| *meters <= SAME_PLACE_METERS)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, place)| place)
}

pub(crate) fn address_at(
    names: &[PlaceName],
    lat: Option<f64>,
    lng: Option<f64>,
) -> Option<String> {
    nearest(names, lat, lng)
        .map(|place| place.name.clone())
        .filter(|name| !name.is_empty())
}

impl Store {
    pub(crate) fn place_names(&self, profile: &str, vehicle_id: &str) -> Result<Vec<PlaceName>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// The latest parking spot of the past week without a geofence or a name. Points along a
    /// drive never count, so looking names up does not give the route away.
    pub fn next_unnamed_place(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Option<(f64, f64)>> {
        let positions = self.read_positions_since(profile, vehicle_id, now - 7 * DAY_MS)?;
        let fences = self.list_geofences(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        Ok(build_stays(&positions)
            .iter()
            .rev()
            .map(|stay| (stay.lat, stay.lng))
            .find(|&(lat, lng)| {
                match_geofence(&fences, Some(lat), Some(lng)).is_none()
                    && nearest(&names, Some(lat), Some(lng)).is_none()
            }))
    }

    pub fn save_place_name(
        &self,
        profile: &str,
        vehicle_id: &str,
        place: PlaceName,
        now: i64,
    ) -> Result<()> {
        let mut names = self.place_names(profile, vehicle_id)?;
        match nearest(&names, Some(place.lat), Some(place.lng)).cloned() {
            // Nobody knew a name for this spot before.
            Some(known) if known.name.is_empty() && !place.name.is_empty() => {
                names.retain(|name| *name != known);
            }
            Some(_) => return Ok(()),
            None => {}
        }
        names.push(place);
        let value = serde_json::to_value(&names).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    /// Keeps a name the owner asked for, if this car has stood there: `false` when it has not.
    pub fn save_visited_name(
        &self,
        profile: &str,
        vehicle_id: &str,
        place: PlaceName,
        now: i64,
    ) -> Result<bool> {
        let places = self.place_history(profile, vehicle_id, now)?.places;
        let here = |known: &Place| {
            haversine_meters(known.lat, known.lng, place.lat, place.lng) <= SAME_PLACE_METERS
        };
        let visited = places.iter().any(here);
        if visited {
            self.save_place_name(profile, vehicle_id, place, now)?;
        }
        Ok(visited)
    }
}
