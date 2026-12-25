use nio_core::VehicleLogPosition;
use nio_fetch::{
    append_snapshot_history, matches_vehicle, snapshot_from_payload, VehicleSnapshot,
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
    Ok(PersistResult { snapshot, history })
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
