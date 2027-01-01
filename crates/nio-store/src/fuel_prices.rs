//! What 95 petrol cost in each province, to compare with a petrol car. The table is public and the
//! same for everyone; which province a car belongs to is worked out here, from the names of the
//! places it drove to.

use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::place_names::address_at;
use crate::swap_readings::DOCUMENT as SWAP_READINGS;
use crate::{Result, Store};

/// Kept with the global settings: the cars share it.
const KEY: &str = "fuel_prices";
const RETRY_MS: i64 = 60 * 60 * 1000;
/// Enough to tell where a car lives, wherever it went on holiday.
const DRIVES: i64 = 200;

/// The petrol car of the same class that a model is compared with.
#[derive(Debug, PartialEq)]
pub struct PetrolCar {
    /// Of the electric car.
    pub model: &'static str,
    pub name: &'static str,
    /// For 100 km.
    pub liters: f64,
}

/// The same as `PETROL_CARS` in `src/lib/cost.ts`, where the numbers are explained; a test there
/// compares the two.
static PETROL_CARS: [PetrolCar; 10] = [
    petrol("ES9", "宝马 X7 xDrive40i", 10.2),
    petrol("ES8", "宝马 X7 xDrive40i", 10.2),
    petrol("ES7", "宝马 X5 xDrive40i", 9.4),
    petrol("ES6", "宝马 X3 xDrive30i", 8.1),
    petrol("EC7", "宝马 X6 xDrive40i", 10.2),
    petrol("EC6", "奔驰 GLC 300 Coupe", 9.0),
    petrol("ET9", "宝马 760i xDrive", 11.8),
    petrol("ET7", "宝马 740i xDrive", 8.7),
    petrol("ET5T", "奥迪 A4 allroad", 9.0),
    petrol("ET5", "宝马 330i xDrive", 8.1),
];

const fn petrol(model: &'static str, name: &'static str, liters: f64) -> PetrolCar {
    PetrolCar {
        model,
        name,
        liters,
    }
}

/// `ES9` or `ET5T` in what a car is called, as `modelCode` in `src/lib/car-model.ts` finds it.
fn model_code(label: &str) -> Option<String> {
    let label: String = label.to_uppercase().split_whitespace().collect();
    let label: Vec<char> = label.replacen("TOURING", "T", 1).chars().collect();
    let code = label.windows(3).position(|part| match part {
        ['E', 'S' | 'C' | 'T', digit] => digit.is_ascii_digit(),
        ['L', '6' | '8' | '9', '0'] => true,
        _ => false,
    });
    let code = code.map(|at| {
        let touring = label[at] == 'E' && label.get(at + 3) == Some(&'T');
        label[at..at + 3 + usize::from(touring)].iter().collect()
    });
    let text: String = label.into_iter().collect();
    let firefly = text.contains("FIREFLY") || text.contains("萤火虫");
    code.or(firefly.then(|| "Firefly".to_string()))
}

/// What this car is compared with by default; `None` for a model without one.
pub fn petrol_car(model: Option<&str>, name: &str) -> Option<&'static PetrolCar> {
    let code = model.and_then(model_code).or_else(|| model_code(name))?;
    PETROL_CARS.iter().find(|car| car.model == code)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProvincePrice {
    pub province: String,
    /// The first day of this price, `YYYY-MM-DD`.
    pub from: String,
    /// Yuan per litre.
    pub price: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    next_check_at: i64,
    /// By province, then by the first day of the price.
    prices: BTreeMap<String, BTreeMap<String, f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceFrom {
    pub from: String,
    pub price: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FuelPrice {
    /// The one the owner chose, or else where the car mostly drives to; empty when unknown.
    pub province: Option<String>,
    /// Those with prices, to choose from.
    pub provinces: Vec<String>,
    /// Of that province, oldest first.
    pub prices: Vec<PriceFrom>,
}

impl Store {
    fn saved_fuel_prices(&self) -> Result<Saved> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM global_settings WHERE key = ?1",
                [KEY],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    fn write_fuel_prices(&self, saved: &Saved, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO global_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![KEY, serde_json::to_string(saved).unwrap_or_default(), now],
        )?;
        Ok(())
    }

    /// The day back to which the prices have to be read, or nothing when it is too early to ask.
    pub fn fuel_prices_wanted(&self, now: i64) -> Result<Option<String>> {
        let saved = self.saved_fuel_prices()?;
        if now < saved.next_check_at {
            return Ok(None);
        }
        let first: Option<i64> = self.conn.query_row(
            "SELECT MIN(start_at) FROM (SELECT start_at FROM drives
                                        UNION ALL SELECT start_at FROM trip_energy)",
            [],
            |row| row.get(0),
        )?;
        let first = local_day_key(first.unwrap_or(now), SHANGHAI_OFFSET_MS);
        // Of the oldest days only the distance is known, see `vehicle_statistics`.
        let unlisted: Option<String> = self.conn.query_row(
            "SELECT MIN(day.key) FROM vehicle_documents AS doc,
                    json_each(CASE WHEN json_valid(doc.json) THEN doc.json ELSE '{}' END, '$.months') AS month,
                    json_each(month.value, '$.days') AS day
             WHERE doc.name = ?1 AND json_extract(day.value, '$.km') > 0",
            [SWAP_READINGS],
            |row| row.get(0),
        )?;
        let first = unlisted.map_or(first.clone(), |day| day.min(first));
        // Everything up to the newest price is known, unless an older drive has turned up since.
        let days = || saved.prices.values().flat_map(BTreeMap::keys);
        let complete = days().min().is_some_and(|oldest| *oldest <= first);
        Ok(match days().max() {
            Some(newest) if complete => Some(newest.clone()),
            _ => Some(first),
        })
    }

    /// Without prices nothing is lost: the saved ones stay, and it is tried again in an hour.
    pub fn save_fuel_prices(&self, prices: &[ProvincePrice], now: i64) -> Result<()> {
        let mut saved = self.saved_fuel_prices()?;
        for entry in prices {
            saved
                .prices
                .entry(entry.province.clone())
                .or_default()
                .insert(entry.from.clone(), entry.price);
        }
        saved.next_check_at = now + if prices.is_empty() { RETRY_MS } else { DAY_MS };
        self.write_fuel_prices(&saved, now)
    }

    pub(crate) fn fuel_price(
        &self,
        profile: &str,
        vehicle_id: &str,
        chosen: Option<&str>,
    ) -> Result<FuelPrice> {
        let mut saved = self.saved_fuel_prices()?;
        let provinces: Vec<String> = saved.prices.keys().cloned().collect();
        let province = match chosen {
            Some(chosen) => Some(chosen.to_string()),
            None => self.home_province(profile, vehicle_id, &provinces)?,
        };
        let prices = province
            .as_ref()
            .and_then(|province| saved.prices.remove(province))
            .unwrap_or_default();
        Ok(FuelPrice {
            province,
            provinces,
            prices: prices
                .into_iter()
                .map(|(from, price)| PriceFrom { from, price })
                .collect(),
        })
    }

    /// Where most of the recent drives ended. The addresses start with the province.
    fn home_province(
        &self,
        profile: &str,
        vehicle_id: &str,
        provinces: &[String],
    ) -> Result<Option<String>> {
        let names = self.place_names(profile, vehicle_id)?;
        if names.is_empty() {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare(
            "SELECT end_lat, end_lng FROM drives WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY start_at DESC LIMIT ?3",
        )?;
        let ends = stmt
            .query_map(params![profile, vehicle_id, DRIVES], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<(Option<f64>, Option<f64>)>>>()?;
        let driven_to = ends
            .into_iter()
            .filter_map(|(lat, lng)| address_at(&names, lat, lng));
        let mut count: BTreeMap<&String, usize> = BTreeMap::new();
        // Places in a geofence have no address of their own; then the other ones have to do.
        for address in driven_to.chain(names.iter().map(|place| place.name.clone())) {
            if let Some(province) = provinces.iter().find(|name| address.starts_with(*name)) {
                *count.entry(province).or_default() += 1;
            }
        }
        Ok(count
            .into_iter()
            .max_by_key(|(_, times)| *times)
            .map(|(province, _)| province.clone()))
    }
}
