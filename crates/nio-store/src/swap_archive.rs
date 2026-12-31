//! Every battery swap of one car and the stations it went to. NIO's orders only name the station;
//! where it stands is looked up once, or marked by the owner, and kept with the car's records.

use std::collections::{BTreeMap, HashMap};

use nio_core::energy::round2;
use nio_core::{is_valid_gps, DAY_MS};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::energy::short_station_name;
use crate::swap_payments::swap_cover;
use crate::swap_readings::{DayUse, SwapReading};
use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "swap_stations";
/// A station the map did not know is asked for again after this long.
const LOOK_AGAIN_MS: i64 = 30 * DAY_MS;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Swap {
    pub start_at: i64,
    /// The name used in `SwapArchive::stations`.
    pub station: Option<String>,
    /// `None` while unknown, which is not the same as 0.
    pub cost: Option<f64>,
    /// The part of the price that was not paid in money; empty when all of it was.
    pub saved: Option<f64>,
    /// What covered it, in NIO's words. The order list does not name the benefit it marks.
    pub covered_by: Option<String>,
    /// Whether that was a benefit of the owner, not a coupon or the like.
    pub benefit: bool,
    /// The batteries that were exchanged; empty until NIO's trips have been read.
    pub reading: Option<SwapReading>,
}

/// Of a [`Swap`], what it cost.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwapCost {
    pub cost: Option<f64>,
    pub saved: Option<f64>,
    pub benefit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapStation {
    pub name: String,
    pub count: i64,
    pub cost: f64,
    pub first_at: i64,
    pub last_at: i64,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    /// `manual`, `nio` or `recorded`; empty without coordinates.
    pub source: Option<&'static str>,
    /// Whether the map has been asked for it.
    pub searched: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapArchive {
    /// Oldest first.
    pub swaps: Vec<Swap>,
    /// Most visited first.
    pub stations: Vec<SwapStation>,
    /// What the car used on each day since the first swap, as far as it has been read.
    pub days: BTreeMap<String, DayUse>,
    pub odometer_km: Option<f64>,
    /// What a kWh costs at the places with a price of their own, such as the charger at home.
    pub charge_price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedStation {
    key: String,
    /// Empty when the map does not know the station.
    lat: Option<f64>,
    lng: Option<f64>,
    #[serde(default)]
    manual: bool,
    at: i64,
}

/// The same for every spelling of one station: `蔚来换电站 G1示例高速东山服务区北京方向` and
/// `【限高】北京方向G1示例高速东山服务区 蔚来换电站` only differ in order and remarks.
pub fn station_key(name: &str) -> String {
    let mut text = name.replace("（已停运）", "");
    for (open, close) in [('【', '】'), ('[', ']')] {
        while let Some((before, rest)) = text.split_once(open) {
            let Some((_, after)) = rest.split_once(close) else {
                break;
            };
            text = format!("{before}{after}");
        }
    }
    let text = text.replace("换电站", "").replace("蔚来", "");
    let text: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
    const AREA: &str = "服务区";
    match text.rfind(AREA).map(|at| text.split_at(at + AREA.len())) {
        Some((area, way)) if way.ends_with("方向") => format!("{way}{area}"),
        _ => text,
    }
}

impl Store {
    pub fn swap_archive(&self, profile: &str, vehicle_id: &str) -> Result<SwapArchive> {
        let payments = self.swap_payments(profile)?;
        let mut stmt = self.conn.prepare(
            "SELECT s.start_at, s.station_name, s.cost, s.lat, s.lng, o.json
             FROM energy_sessions s
             LEFT JOIN orders o ON o.profile = s.profile AND o.order_no = s.order_no
             WHERE s.profile = ?1 AND s.vehicle_id = ?2 AND s.kind = 'swap' ORDER BY s.start_at",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<f64>>(2)?,
                (row.get::<_, Option<f64>>(3)?, row.get::<_, Option<f64>>(4)?),
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut swaps = Vec::new();
        let mut stations: Vec<(String, SwapStation)> = Vec::new();
        for row in rows {
            let (start_at, name, cost, (lat, lng), order) = row?;
            // The owner may have entered a part that was paid after all.
            let covered =
                order.and_then(|order| swap_cover(&serde_json::from_str(&order).ok()?, &payments));
            let (saved, covered_by, benefit) = match covered {
                Some((price, name, benefit)) => {
                    let saved = round2((price - cost.unwrap_or(0.0)).max(0.0));
                    (Some(saved), name, benefit)
                }
                None => (None, None, false),
            };
            let name = name
                .map(|name| short_station_name(&name))
                .unwrap_or_default();
            let key = station_key(&name);
            if key.is_empty() {
                swaps.push((start_at, None, cost, saved, covered_by, benefit));
                continue;
            }
            let index = stations.iter().position(|(known, _)| *known == key);
            let index = index.unwrap_or_else(|| {
                let station = SwapStation {
                    name: name.clone(),
                    count: 0,
                    cost: 0.0,
                    first_at: start_at,
                    last_at: start_at,
                    lat: None,
                    lng: None,
                    source: None,
                    searched: false,
                };
                stations.push((key, station));
                stations.len() - 1
            });
            let station = &mut stations[index].1;
            station.name = name;
            station.count += 1;
            station.cost += cost.unwrap_or(0.0);
            station.last_at = start_at;
            if is_valid_gps(lat, lng) {
                (station.lat, station.lng) = (lat, lng);
                station.source = Some("recorded");
            }
            swaps.push((start_at, Some(index), cost, saved, covered_by, benefit));
        }
        let saved: HashMap<String, SavedStation> = self
            .saved_stations(profile, vehicle_id)?
            .into_iter()
            .map(|entry| (entry.key.clone(), entry))
            .collect();
        for (key, station) in &mut stations {
            station.cost = round2(station.cost);
            let Some(entry) = saved.get(key) else {
                continue;
            };
            station.searched = !entry.manual;
            // The recorded spot can be from up to an hour before or after the swap.
            if is_valid_gps(entry.lat, entry.lng) {
                (station.lat, station.lng) = (entry.lat, entry.lng);
                station.source = Some(if entry.manual { "manual" } else { "nio" });
            }
        }
        let trips = self.trips_and_refills(profile, vehicle_id, false)?;
        let days = self.days_used_on(profile, vehicle_id, &trips)?;
        let starts = swaps.iter().map(|swap| swap.0);
        let readings = self.swap_batteries(profile, vehicle_id, starts, Some(trips.swaps))?;
        let swaps = swaps
            .into_iter()
            .map(
                |(start_at, station, cost, saved, covered_by, benefit)| Swap {
                    start_at,
                    station: station.map(|index| stations[index].1.name.clone()),
                    cost,
                    saved,
                    covered_by,
                    benefit,
                    reading: readings.get(&start_at).copied(),
                },
            )
            .collect();
        let odometer_km = self
            .conn
            .query_row(
                "SELECT mileage FROM positions
                 WHERE profile = ?1 AND vehicle_id = ?2 AND mileage > 0
                 ORDER BY sampled_at DESC LIMIT 1",
                params![profile, vehicle_id],
                |row| row.get(0),
            )
            .optional()?;
        // What charging did cost; for a car that only swaps, the one price that was entered.
        let charge_price = self.conn.query_row(
            "SELECT COALESCE(
                (SELECT SUM(cost) / SUM(energy_kwh) FROM energy_sessions
                 WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'charge'
                   AND cost_source = 'geofence' AND energy_kwh > 0),
                (SELECT MAX(cost_per_kwh) FROM geofences
                 WHERE profile = ?1 AND vehicle_id = ?2 AND cost_per_kwh > 0
                 HAVING COUNT(DISTINCT cost_per_kwh) = 1))",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        let mut stations: Vec<_> = stations.into_iter().map(|(_, station)| station).collect();
        stations.sort_by_key(|station| (-station.count, -station.last_at));
        Ok(SwapArchive {
            swaps,
            stations,
            days,
            odometer_km,
            charge_price,
        })
    }

    /// Oldest first, like the swaps of the archive.
    pub fn swap_costs(&self, profile: &str, vehicle_id: &str) -> Result<Vec<SwapCost>> {
        let swaps = self.swap_archive(profile, vehicle_id)?.swaps;
        let cost = |swap: Swap| SwapCost {
            cost: swap.cost,
            saved: swap.saved,
            benefit: swap.benefit,
        };
        Ok(swaps.into_iter().map(cost).collect())
    }

    fn saved_stations(&self, profile: &str, vehicle_id: &str) -> Result<Vec<SavedStation>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Stations the map has not been asked for yet, or not lately.
    pub fn unlocated_stations(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<String>> {
        let saved = self.saved_stations(profile, vehicle_id)?;
        let archive = self.swap_archive(profile, vehicle_id)?;
        let names = archive.stations.into_iter().map(|station| station.name);
        Ok(names
            .filter(|name| {
                let key = station_key(name);
                saved
                    .iter()
                    .find(|entry| entry.key == key)
                    .is_none_or(|entry| entry.lat.is_none() && now - entry.at >= LOOK_AGAIN_MS)
            })
            .collect())
    }

    /// What the map answered; `None` when it does not know the station. A place marked by the
    /// owner stays.
    pub fn save_station_lookup(
        &self,
        profile: &str,
        vehicle_id: &str,
        name: &str,
        point: Option<(f64, f64)>,
        now: i64,
    ) -> Result<()> {
        let key = station_key(name);
        let mut saved = self.saved_stations(profile, vehicle_id)?;
        if saved.iter().any(|entry| entry.key == key && entry.manual) {
            return Ok(());
        }
        saved.retain(|entry| entry.key != key);
        saved.push(SavedStation {
            key,
            lat: point.map(|(lat, _)| lat),
            lng: point.map(|(_, lng)| lng),
            manual: false,
            at: now,
        });
        self.write_stations(profile, vehicle_id, &saved, now)
    }

    /// Marks a station by hand; `None` drops the mark, so it is looked up again.
    pub fn mark_station(
        &self,
        profile: &str,
        vehicle_id: &str,
        name: &str,
        point: Option<(f64, f64)>,
        now: i64,
    ) -> Result<()> {
        let archive = self.swap_archive(profile, vehicle_id)?;
        let known = archive.stations.iter().any(|station| station.name == name);
        let valid = point.is_none_or(|(lat, lng)| {
            is_valid_gps(Some(lat), Some(lng)) && lat.abs() <= 90.0 && lng.abs() <= 180.0
        });
        if !known || !valid {
            return Err(StoreError::Invalid("换电站位置无效".to_string()));
        }
        let key = station_key(name);
        let mut saved = self.saved_stations(profile, vehicle_id)?;
        saved.retain(|entry| entry.key != key);
        if let Some((lat, lng)) = point {
            saved.push(SavedStation {
                key,
                lat: Some(lat),
                lng: Some(lng),
                manual: true,
                at: now,
            });
        }
        self.write_stations(profile, vehicle_id, &saved, now)
    }

    fn write_stations(
        &self,
        profile: &str,
        vehicle_id: &str,
        saved: &[SavedStation],
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }
}
