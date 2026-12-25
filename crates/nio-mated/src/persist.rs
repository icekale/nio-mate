use nio_core::VehicleLogPosition;
use nio_fetch::{
    append_snapshot_history, matches_vehicle, normalize_rvs_payload, snapshot_from_payload, VehicleSnapshot,
    HISTORY_MAX_POINTS,
};
use nio_store::Store;
use serde_json::{json, Value};
use std::path::Path;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_history(path: &Path) -> Vec<VehicleSnapshot> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<VehicleSnapshot>>(&text).ok())
        .unwrap_or_default()
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    nio_auth::write_private_atomic(path, &text).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersistResult {
    pub snapshot: VehicleSnapshot,
    pub history: Vec<VehicleSnapshot>,
    pub reading: Value,
}

fn reading_number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn reading_flag(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(value)) => Some(*value),
        Some(Value::Number(value)) => match value.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Whitelisted dashboard reading shape, matching the legacy `readVehicle` helper.
pub fn reading_from_payload(payload: &Value) -> Value {
    let status = payload
        .get("data")
        .and_then(|d| d.get("status"))
        .and_then(Value::as_object);
    let battery = status
        .and_then(|s| s.get("soc_status"))
        .and_then(Value::as_object);
    let exterior = status
        .and_then(|s| s.get("exterior_status"))
        .and_then(Value::as_object);
    let hvac = status
        .and_then(|s| s.get("hvac_status"))
        .and_then(Value::as_object);
    let doors = status
        .and_then(|s| s.get("door_status"))
        .and_then(Value::as_object);
    let windows = status
        .and_then(|s| s.get("window_status"))
        .and_then(Value::as_object);
    let tyres = status
        .and_then(|s| s.get("tyre_status"))
        .and_then(Value::as_object);
    let corners = ["front_left", "front_right", "rear_left", "rear_right"];
    let sampled = reading_number(battery.and_then(|b| b.get("sample_time")));
    let sampled_at = sampled.filter(|v| *v > 0.0).map(|v| {
        if v < 1e11 {
            (v * 1000.0) as i64
        } else {
            v as i64
        }
    });
    json!({
        "sampledAt": sampled_at,
        "soc": reading_number(battery.and_then(|b| b.get("soc"))),
        "range": reading_number(battery.and_then(|b| b.get("remaining_range"))),
        "actualRange": reading_number(battery.and_then(|b| b.get("remaining_actual_range"))),
        "charge": reading_number(battery.and_then(|b| b.get("charge_state"))),
        "power": reading_number(battery.and_then(|b| b.get("charging_power"))),
        "mileage": reading_number(exterior.and_then(|e| e.get("mileage"))),
        "state": reading_number(exterior.and_then(|e| e.get("vehicle_state"))),
        "inside": reading_number(hvac.and_then(|h| h.get("temperature"))),
        "outside": reading_number(hvac.and_then(|h| h.get("outside_temperature"))),
        "climate": reading_flag(hvac.and_then(|h| h.get("air_conditioner_on"))),
        "locked": reading_flag(doors.and_then(|d| d.get("vehicle_lock_status"))),
        "trunkClosed": reading_flag(doors.and_then(|d| d.get("tailgate_ajar_status"))),
        "hoodClosed": reading_flag(doors.and_then(|d| d.get("engine_hood_ajar_status"))),
        "doorsClosed": corners.iter().map(|side| {
            reading_flag(doors.and_then(|d| d.get(&format!("door_ajar_{side}_status"))))
        }).collect::<Vec<_>>(),
        "windows": corners.iter().map(|side| {
            reading_number(windows.and_then(|w| w.get(&format!("win_{side}_posn"))))
        }).collect::<Vec<_>>(),
        "pressures": corners.iter().map(|side| {
            reading_number(tyres.and_then(|t| t.get(&format!("{side}_wheel_press_bar"))))
        }).collect::<Vec<_>>(),
    })
}

/// Mirrors `persistVehicle` in `scripts/fetch-vehicle.ts`: validate SOC, write
/// `vehicle.json` / `history.json` / `last-fetch.json`, record the position/snapshot and
/// sync energy sessions for the last 7 days.
pub fn persist_vehicle(
    store: &Store,
    data_dir: &Path,
    profile: &str,
    vehicle_id: &str,
    payload: &Value,
    slot: &str,
    now: i64,
) -> Result<PersistResult, String> {
    let payload = normalize_rvs_payload(payload);
    let payload = &payload;
    if !matches_vehicle(payload, vehicle_id, slot == "widget") {
        return Err("车况与当前选车不匹配，请重新读取车辆列表".to_string());
    }
    let snapshot = snapshot_from_payload(payload)?;
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;

    write_json(&data_dir.join("vehicle.json"), payload)?;
    let history_path = data_dir.join("history.json");
    let history =
        append_snapshot_history(&read_history(&history_path), &snapshot, HISTORY_MAX_POINTS);
    write_json(
        &history_path,
        &serde_json::to_value(&history).map_err(|e| e.to_string())?,
    )?;

    let status = payload
        .get("data")
        .and_then(|d| d.get("status"))
        .and_then(Value::as_object);
    let soc_status = status
        .and_then(|s| s.get("soc_status"))
        .and_then(Value::as_object);
    let fota = status
        .and_then(|s| s.get("fota_status"))
        .and_then(Value::as_object);
    let software = fota
        .and_then(|f| f.get("current_version"))
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    store
        .record_vehicle_log(&VehicleLogPosition {
            profile: Some(profile.to_string()),
            vehicle_id: vehicle_id.to_string(),
            ts: snapshot.ts,
            lat: Some(snapshot.lat),
            lng: Some(snapshot.lng),
            soc: Some(snapshot.soc),
            range_km: Some(snapshot.range),
            actual_range_km: Some(snapshot.actual_range),
            mileage: Some(snapshot.mileage),
            vehicle_state: snapshot.vehicle_state,
            charge_state: soc_status
                .and_then(|s| s.get("charge_state"))
                .and_then(Value::as_f64),
            charging_power_w: soc_status
                .and_then(|s| s.get("charging_power"))
                .and_then(Value::as_f64),
            inside_temp: Some(snapshot.inside_temp),
            outside_temp: Some(snapshot.outside_temp),
            software_version: software,
        })
        .map_err(|e| e.to_string())?;
    store
        .record_vehicle_snapshot(
            Some(profile),
            Some(vehicle_id),
            snapshot.ts,
            Some(snapshot.soc),
            Some(snapshot.range),
            Some(snapshot.mileage),
            Some(payload),
        )
        .map_err(|e| e.to_string())?;
    let from = now - 7 * 86_400_000;
    store
        .sync_energy_from_positions(profile, vehicle_id, Some(from), now)
        .map_err(|e| e.to_string())?;
    write_json(
        &data_dir.join("last-fetch.json"),
        &json!({"ok": true, "source": slot, "at": now, "error": null, "errorKind": null}),
    )?;
    Ok(PersistResult {
        snapshot,
        history,
        reading: reading_from_payload(payload),
    })
}

pub fn write_fetch_error(
    data_dir: &Path,
    message: &str,
    error_kind: &str,
    now: i64,
) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    write_json(
        &data_dir.join("last-fetch.json"),
        &json!({"ok": false, "source": null, "at": now, "error": message, "errorKind": error_kind}),
    )
}

pub fn current_timestamp() -> i64 {
    now_ms()
}
