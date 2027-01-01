use nio_core::VehicleLogPosition;
use nio_fetch::{
    append_snapshot_history, matches_vehicle, normalize_rvs_payload, snapshot_from_payload,
    VehicleSnapshot, HISTORY_MAX_POINTS,
};
use nio_store::Store;
use serde_json::{json, Value};
use std::path::Path;

const HISTORY_STEP_MS: i64 = 5 * 60 * 1000;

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
        // NIO sends these as 1 or as 1.0.
        Some(Value::Number(value)) => match value.as_f64() {
            Some(1.0) => Some(true),
            Some(0.0) => Some(false),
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
        "minutesLeft": reading_number(battery.and_then(|b| b.get("estimate_charge_time"))),
        "mileage": reading_number(exterior.and_then(|e| e.get("mileage"))),
        "state": reading_number(exterior.and_then(|e| e.get("vehicle_state"))),
        "upgrading": nio_fetch::is_upgrading(payload),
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
        "warnings": crate::vehicle_alerts::car_warnings(payload),
    })
}

/// Readings of one sample without a column of their own, kept for as long as the position.
fn sample_details(payload: &Value) -> Value {
    let read = |block: &str, key: &str| {
        let value = payload.pointer(&format!("/data/status/{block}/{key}"));
        value.filter(|value| value.is_number() || value.is_boolean())
    };
    let mut fields = vec![
        ("defender", "offcar_mode_status", "defender_mode"),
        ("camping", "offcar_mode_status", "camping_mode"),
        ("pet", "offcar_mode_status", "pet_mode"),
        ("powerHold", "offcar_mode_status", "power_hold_mode"),
        ("climate", "hvac_status", "air_conditioner_on"),
        ("batteryHeating", "heating_status", "btry_warm_up_sts"),
        ("lvFront", "lv_batt_status", "lv_batt_soc_fr"),
        ("lvRear", "lv_batt_status", "lv_batt_soc_re"),
        ("tyreFl", "tyre_status", "front_left_wheel_press_bar"),
        ("tyreFr", "tyre_status", "front_right_wheel_press_bar"),
        ("tyreRl", "tyre_status", "rear_left_wheel_press_bar"),
        ("tyreRr", "tyre_status", "rear_right_wheel_press_bar"),
        ("tyreFlTemp", "tyre_status", "front_left_wheel_temp"),
        ("tyreFrTemp", "tyre_status", "front_right_wheel_temp"),
        ("tyreRlTemp", "tyre_status", "rear_left_wheel_temp"),
        ("tyreRrTemp", "tyre_status", "rear_right_wheel_temp"),
    ];
    if read("soc_status", "charge_state").and_then(Value::as_f64) == Some(1.0) {
        fields.extend([
            ("voltage", "soc_status", "charging_voltage"),
            ("current", "soc_status", "charging_current"),
            ("chargerType", "soc_status", "charger_type"),
            ("minutesLeft", "soc_status", "estimate_charge_time"),
        ]);
    }
    let on = |key| reading_number(read("soc_status", key)).is_some_and(|value| value > 0.0);
    if on("v2l_status") || on("v2l_dischrg_pwr") {
        fields.extend([
            ("v2l", "soc_status", "v2l_status"),
            ("v2lPower", "soc_status", "v2l_dischrg_pwr"),
            ("v2lVoltage", "soc_status", "v2l_dischrg_voltage"),
            ("v2lCurrent", "soc_status", "v2l_dischrg_current"),
            // What the car itself counts, to compare with the sum of the power.
            ("v2lKwh", "soc_status", "v2l_dischrg_cns"),
        ]);
    }
    fields
        .into_iter()
        .filter_map(|(name, block, key)| Some((name.to_string(), read(block, key)?.clone())))
        .collect::<serde_json::Map<_, _>>()
        .into()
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
    let mut snapshot = snapshot_from_payload(payload)?;
    // No swap either: the car stays in this state for a moment once the new software is in.
    if snapshot.vehicle_state == Some(4.0)
        && store
            .was_upgrading(profile, vehicle_id, snapshot.ts, snapshot.mileage)
            .map_err(|e| e.to_string())?
    {
        snapshot.vehicle_state = Some(2.0);
    }
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;

    write_json(&data_dir.join("vehicle.json"), payload)?;
    let history_path = data_dir.join("history.json");
    let mut history = read_history(&history_path);
    // The database keeps every sample. history.json is capped by count, so while the car drives it
    // takes one point per five minutes; otherwise dense samples would push out older days.
    let dense = history.last().is_some_and(|last| {
        last.vehicle_state == snapshot.vehicle_state
            && (1..HISTORY_STEP_MS).contains(&(snapshot.ts - last.ts))
    });
    if !dense {
        history = append_snapshot_history(&history, &snapshot, HISTORY_MAX_POINTS);
    }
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
    // A car that does not report its temperature is not at 0 °C.
    let hvac = status
        .and_then(|s| s.get("hvac_status"))
        .and_then(Value::as_object);
    let version = |key: &str| fota.and_then(|f| f.get(key)).and_then(Value::as_str);
    let software = nio_core::running_version(
        fota.and_then(|f| f.get("fota_status"))
            .and_then(Value::as_f64),
        version("current_version"),
        version("last_version"),
    )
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
            inside_temp: reading_number(hvac.and_then(|h| h.get("temperature"))),
            outside_temp: reading_number(hvac.and_then(|h| h.get("outside_temperature"))),
            software_version: software,
        })
        .map_err(|e| e.to_string())?;
    let details = sample_details(payload);
    store
        .record_sample_details(profile, vehicle_id, snapshot.ts, &details)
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

const SHARED_FILES: [&str; 3] = ["vehicle.json", "history.json", "last-fetch.json"];

/// Earlier builds wrote every vehicle's snapshot files into the shared data root, while the
/// tray, logs and backups read `profiles/<profile>/<vehicle>`. Hand each sample back to the
/// vehicle that recorded it (per the `positions` table), then move the shared originals to
/// `shared-vehicle-backup`. Nothing is moved when no sample can be attributed.
pub fn split_shared_vehicle_files(store: &Store, db_dir: &Path) -> Result<(), String> {
    let read = |path: &Path| -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    };
    let shared_history = read_history(&db_dir.join("history.json"));
    let shared_vehicle = read(&db_dir.join("vehicle.json"));
    let latest = |payload: Option<&Value>| {
        payload.and_then(|value| snapshot_from_payload(value).ok().map(|snap| snap.ts))
    };
    let current_ts = latest(shared_vehicle.as_ref());
    let Some(since) = shared_history
        .iter()
        .map(|point| point.ts)
        .chain(current_ts)
        .min()
    else {
        return Ok(());
    };
    let mut attributed = false;
    let vehicles = store
        .sample_times_by_vehicle(since)
        .map_err(|e| e.to_string())?;
    for ((profile, vehicle_id), times) in vehicles {
        let vehicle = (vehicle_id != nio_core::DEFAULT_VEHICLE).then_some(vehicle_id.as_str());
        let dir = crate::vehicle_extra::resolve_extra_data_dir(db_dir, &profile, vehicle);
        let own: Vec<_> = shared_history
            .iter()
            .filter(|point| times.contains(&point.ts))
            .collect();
        if !own.is_empty() {
            let path = dir.join("history.json");
            let merged = own.iter().fold(read_history(&path), |history, point| {
                append_snapshot_history(&history, point, HISTORY_MAX_POINTS)
            });
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            write_json(&path, &json!(merged))?;
            attributed = true;
        }
        let (Some(payload), Some(ts)) = (shared_vehicle.as_ref(), current_ts) else {
            continue;
        };
        if times.contains(&ts) {
            if latest(read(&dir.join("vehicle.json")).as_ref()).is_none_or(|own| own < ts) {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                write_json(&dir.join("vehicle.json"), payload)?;
                if let Some(meta) = read(&db_dir.join("last-fetch.json")) {
                    write_json(&dir.join("last-fetch.json"), &meta)?;
                }
            }
            attributed = true;
        }
    }
    if !attributed {
        return Ok(());
    }
    let backup = db_dir.join("shared-vehicle-backup");
    std::fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    for name in SHARED_FILES {
        let source = db_dir.join(name);
        if source.exists() {
            let mut target = backup.join(name);
            if target.exists() {
                target = backup.join(format!("{}-{name}", now_ms()));
            }
            std::fs::rename(source, target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
