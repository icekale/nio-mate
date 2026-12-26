//! Settings repositories mirroring `readCarSettings` / `saveCarSettings` and
//! `readGlobalSettings` / `saveGlobalSettings` in `scripts/vehicle-log.ts`.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store};

fn double_option<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub(crate) fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number
            .as_f64()
            .is_some_and(|value| value != 0.0 && !value.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarSettings {
    pub usable_kwh: Option<f64>,
    pub lfp_battery: bool,
    pub preferred_range: String,
    pub updated_at: Option<i64>,
}

impl Default for CarSettings {
    fn default() -> Self {
        Self {
            usable_kwh: None,
            lfp_battery: false,
            preferred_range: "rated".to_string(),
            updated_at: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarSettingsPatch {
    #[serde(default, deserialize_with = "double_option")]
    pub usable_kwh: Option<Option<f64>>,
    #[serde(default)]
    pub lfp_battery: Option<bool>,
    #[serde(default)]
    pub preferred_range: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSettings {
    pub unit_of_length: String,
    pub unit_of_temperature: String,
    pub preferred_range: String,
    pub theme_mode: String,
    pub language: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            unit_of_length: "km".to_string(),
            unit_of_temperature: "C".to_string(),
            preferred_range: "rated".to_string(),
            theme_mode: "system".to_string(),
            language: "zh".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSettingsPatch {
    pub unit_of_length: Option<String>,
    pub unit_of_temperature: Option<String>,
    pub preferred_range: Option<String>,
    pub theme_mode: Option<String>,
    pub language: Option<String>,
}

impl Store {
    pub fn read_car_settings(&self, profile: &str, vehicle_id: &str) -> Result<CarSettings> {
        let row: Option<(String, Option<i64>)> = self
            .conn
            .query_row(
                "SELECT settings, updated_at FROM car_settings WHERE profile = ?1 AND vehicle_id = ?2",
                params![profile, vehicle_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((raw, updated_at)) = row else {
            return Ok(CarSettings::default());
        };
        let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
            return Ok(CarSettings::default());
        };
        let Some(object) = parsed.as_object() else {
            return Ok(CarSettings::default());
        };
        Ok(CarSettings {
            usable_kwh: object.get("usableKwh").and_then(Value::as_f64),
            lfp_battery: object.get("lfpBattery").is_some_and(js_truthy),
            preferred_range: if object.get("preferredRange").and_then(Value::as_str)
                == Some("ideal")
            {
                "ideal".to_string()
            } else {
                "rated".to_string()
            },
            updated_at,
        })
    }

    pub fn save_car_settings(
        &self,
        profile: &str,
        vehicle_id: &str,
        patch: &CarSettingsPatch,
        now: i64,
    ) -> Result<CarSettings> {
        let existing = self.read_car_settings(profile, vehicle_id)?;
        let next = CarSettings {
            usable_kwh: match patch.usable_kwh {
                Some(value) => value,
                None => existing.usable_kwh,
            },
            lfp_battery: patch.lfp_battery.unwrap_or(existing.lfp_battery),
            preferred_range: patch
                .preferred_range
                .clone()
                .unwrap_or(existing.preferred_range),
            updated_at: Some(now),
        };
        let raw = serde_json::to_string(&next)
            .map_err(|err| crate::StoreError::Invalid(err.to_string()))?;
        self.conn.execute(
            "INSERT INTO car_settings (profile, vehicle_id, settings, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(profile, vehicle_id) DO UPDATE SET
                settings = excluded.settings, updated_at = excluded.updated_at",
            params![profile, vehicle_id, raw, next.updated_at],
        )?;
        if next.usable_kwh != existing.usable_kwh {
            self.rebuild_derived(profile, vehicle_id)?;
        }
        Ok(next)
    }

    pub fn read_global_settings(&self) -> Result<GlobalSettings> {
        let mut out = GlobalSettings::default();
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM global_settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, raw) = row?;
            let Ok(value) = serde_json::from_str::<Value>(&raw) else {
                return Ok(GlobalSettings::default());
            };
            let Some(text) = value.as_str() else {
                continue;
            };
            match key.as_str() {
                "unitOfLength" => out.unit_of_length = text.to_string(),
                "unitOfTemperature" => out.unit_of_temperature = text.to_string(),
                "preferredRange" => out.preferred_range = text.to_string(),
                "themeMode" => out.theme_mode = text.to_string(),
                "language" => out.language = text.to_string(),
                _ => {}
            }
        }
        Ok(out)
    }

    pub fn save_global_settings(
        &self,
        patch: &GlobalSettingsPatch,
        now: i64,
    ) -> Result<GlobalSettings> {
        let mut next = self.read_global_settings()?;
        if let Some(value) = &patch.unit_of_length {
            next.unit_of_length = value.clone();
        }
        if let Some(value) = &patch.unit_of_temperature {
            next.unit_of_temperature = value.clone();
        }
        if let Some(value) = &patch.preferred_range {
            next.preferred_range = value.clone();
        }
        if let Some(value) = &patch.theme_mode {
            next.theme_mode = value.clone();
        }
        if let Some(value) = &patch.language {
            next.language = value.clone();
        }
        let entries = [
            ("unitOfLength", &next.unit_of_length),
            ("unitOfTemperature", &next.unit_of_temperature),
            ("preferredRange", &next.preferred_range),
            ("themeMode", &next.theme_mode),
            ("language", &next.language),
        ];
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO global_settings (key, value, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            )?;
            for (key, value) in entries {
                let raw = serde_json::to_string(value)
                    .map_err(|err| crate::StoreError::Invalid(err.to_string()))?;
                stmt.execute(params![key, raw, now])?;
            }
        }
        tx.commit()?;
        Ok(next)
    }
}
