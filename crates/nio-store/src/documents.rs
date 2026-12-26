//! Small things the owner enters for one car: the parking spot and the journeys.

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::{Result, Store, StoreError};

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
