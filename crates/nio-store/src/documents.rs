//! Small things the owner enters for one car: the parking spot and the journeys.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store, StoreError};

/// Several days of driving under one name; the trips themselves are looked up by date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Journey {
    pub id: String,
    pub name: String,
    /// First and last day, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub note: String,
}

impl Store {
    pub fn read_document(
        &self,
        profile: &str,
        vehicle_id: &str,
        name: &str,
    ) -> Result<Option<Value>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM vehicle_documents
                 WHERE profile = ?1 AND vehicle_id = ?2 AND name = ?3",
                params![profile, vehicle_id, name],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// What every account has in a document that is kept for the whole account, `first` ahead.
    pub(crate) fn account_documents<T: serde::de::DeserializeOwned>(
        &self,
        first: &str,
        name: &str,
    ) -> Result<Vec<T>> {
        let mut stmt = self.conn.prepare(
            "SELECT json FROM vehicle_documents WHERE vehicle_id = ?1 AND name = ?2
             ORDER BY profile <> ?3, profile",
        )?;
        let found = stmt.query_map([nio_core::DEFAULT_VEHICLE, name, first], |row| {
            row.get::<_, String>(0)
        })?;
        let mut all = Vec::new();
        for text in found {
            all.extend(serde_json::from_str(&text?).ok());
        }
        Ok(all)
    }

    /// `None` deletes the document.
    pub fn write_document(
        &self,
        profile: &str,
        vehicle_id: &str,
        name: &str,
        value: Option<&Value>,
        now: i64,
    ) -> Result<()> {
        let Some(value) = value else {
            self.conn.execute(
                "DELETE FROM vehicle_documents
                 WHERE profile = ?1 AND vehicle_id = ?2 AND name = ?3",
                params![profile, vehicle_id, name],
            )?;
            return Ok(());
        };
        self.conn.execute(
            "INSERT INTO vehicle_documents (profile, vehicle_id, name, json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(profile, vehicle_id, name) DO UPDATE SET
                json = excluded.json, updated_at = excluded.updated_at",
            params![profile, vehicle_id, name, value.to_string(), now],
        )?;
        Ok(())
    }

    /// The whole list is replaced; `None` when an entry is invalid.
    pub fn save_journeys(
        &self,
        profile: &str,
        vehicle_id: &str,
        journeys: Vec<Journey>,
        now: i64,
    ) -> Result<Vec<Journey>> {
        let day = |text: &str| {
            text.len() == 10
                && nio_core::day_bounds_from_key(text, nio_core::SHANGHAI_OFFSET_MS).is_some()
        };
        let valid = journeys.iter().all(|journey| {
            let name = journey.name.trim().chars().count();
            (1..=40).contains(&name)
                && (1..=64).contains(&journey.id.len())
                && journey.note.chars().count() <= 500
                && day(&journey.from)
                && day(&journey.to)
                && journey.from <= journey.to
        });
        if !valid || journeys.len() > 500 {
            return Err(StoreError::Invalid("旅途信息无效".to_string()));
        }
        let value = serde_json::to_value(&journeys).unwrap_or_default();
        self.write_document(profile, vehicle_id, "journeys", Some(&value), now)?;
        Ok(journeys)
    }

    pub fn journeys(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Journey>> {
        let saved = self.read_document(profile, vehicle_id, "journeys")?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Saves where the car stands together with a level, a number or a photo.
    pub fn save_parking_spot(
        &self,
        profile: &str,
        vehicle_id: &str,
        spot: &str,
        photo: Option<&str>,
        now: i64,
    ) -> Result<Value> {
        let spot = spot.trim();
        let valid_photo = photo.is_none_or(|url| {
            url.len() <= 1_500_000
                && url
                    .strip_prefix("data:image/jpeg;base64,")
                    .is_some_and(|data| {
                        data.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
                    })
        });
        if spot.chars().count() > 80 || (spot.is_empty() && photo.is_none()) || !valid_photo {
            return Err(StoreError::Invalid("车位信息无效".to_string()));
        }
        let last = self.read_positions(profile, vehicle_id)?.pop();
        let value = serde_json::json!({
            "spot": spot,
            "photo": photo,
            "savedAt": now,
            "lat": last.as_ref().and_then(|pos| pos.lat),
            "lng": last.as_ref().and_then(|pos| pos.lng),
            "mileage": last.as_ref().and_then(|pos| pos.mileage),
        });
        self.write_document(profile, vehicle_id, "parking_spot", Some(&value), now)?;
        Ok(value)
    }

    /// The saved spot; `moved` once the car has been driven since.
    pub fn parking_spot(&self, profile: &str, vehicle_id: &str) -> Result<Option<Value>> {
        let Some(mut spot) = self.read_document(profile, vehicle_id, "parking_spot")? else {
            return Ok(None);
        };
        let saved_at = spot["savedAt"].as_i64().unwrap_or(0);
        let mileage = spot["mileage"].as_f64();
        let moved = self
            .read_positions(profile, vehicle_id)?
            .iter()
            .rev()
            .take_while(|pos| pos.ts > saved_at)
            .any(|pos| {
                pos.vehicle_state == Some(1.0)
                    || pos
                        .mileage
                        .zip(mileage)
                        .is_some_and(|(now, then)| now > then)
            });
        spot["moved"] = moved.into();
        Ok(Some(spot))
    }
}
