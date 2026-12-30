use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const HISTORY_MAX_POINTS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleSnapshot {
    pub ts: i64,
    pub soc: f64,
    pub range: f64,
    pub actual_range: f64,
    pub mileage: f64,
    pub lat: f64,
    pub lng: f64,
    pub inside_temp: f64,
    pub outside_temp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_state: Option<f64>,
}

fn is_valid_gps(lat: f64, lng: f64) -> bool {
    lat.is_finite()
        && lng.is_finite()
        && lat.abs() <= 90.0
        && lng.abs() <= 180.0
        && !(lat == 0.0 && lng == 0.0)
}

const A: f64 = 6_378_245.0;
const EE: f64 = 0.006_693_421_622_965_943;

fn transform_lat(lng: f64, lat: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let mut ret =
        -100.0 + 2.0 * lng + 3.0 * lat + 0.2 * lat * lat + 0.1 * lng * lat + 0.2 * lng.abs().sqrt();
    ret += ((20.0 * (6.0 * lng * pi).sin() + 20.0 * (2.0 * lng * pi).sin()) * 2.0) / 3.0;
    ret += ((20.0 * (lat * pi).sin() + 40.0 * ((lat / 3.0) * pi).sin()) * 2.0) / 3.0;
    ret += ((160.0 * ((lat / 12.0) * pi).sin() + 320.0 * ((lat * pi) / 30.0).sin()) * 2.0) / 3.0;
    ret
}

fn transform_lng(lng: f64, lat: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let mut ret =
        300.0 + lng + 2.0 * lat + 0.1 * lng * lng + 0.1 * lng * lat + 0.1 * lng.abs().sqrt();
    ret += ((20.0 * (6.0 * lng * pi).sin() + 20.0 * (2.0 * lng * pi).sin()) * 2.0) / 3.0;
    ret += ((20.0 * (lng * pi).sin() + 40.0 * ((lng / 3.0) * pi).sin()) * 2.0) / 3.0;
    ret += ((150.0 * ((lng / 12.0) * pi).sin() + 300.0 * ((lng / 30.0) * pi).sin()) * 2.0) / 3.0;
    ret
}

pub fn gcj02_to_wgs84(lng: f64, lat: f64) -> (f64, f64) {
    let pi = std::f64::consts::PI;
    let d_lat = transform_lat(lng - 105.0, lat - 35.0);
    let d_lng = transform_lng(lng - 105.0, lat - 35.0);
    let rad_lat = (lat / 180.0) * pi;
    let mut magic = rad_lat.sin();
    magic = 1.0 - EE * magic * magic;
    let sqrt_magic = magic.sqrt();
    let adj_lat = (d_lat * 180.0) / (((A * (1.0 - EE)) / (magic * sqrt_magic)) * pi);
    let adj_lng = (d_lng * 180.0) / ((A / sqrt_magic) * rad_lat.cos() * pi);
    (
        ((lng - adj_lng) * 1e6).round() / 1e6,
        ((lat - adj_lat) * 1e6).round() / 1e6,
    )
}

/// Converts NIO's GCJ-02 coordinates to WGS-84; outside China they pass through.
pub fn map_coords_from_gcj02(lat: f64, lng: f64) -> (f64, f64) {
    if !lat.is_finite() || !lng.is_finite() {
        return (lat, lng);
    }
    if !(72.0..=138.0).contains(&lng) || !(0.8..=56.0).contains(&lat) {
        return (lat, lng);
    }
    let (wgs_lng, wgs_lat) = gcj02_to_wgs84(lng, lat);
    (wgs_lat, wgs_lng)
}

/// The way back, for services that expect GCJ-02.
pub fn map_coords_to_gcj02(lat: f64, lng: f64) -> (f64, f64) {
    let (mut gcj_lat, mut gcj_lng) = (lat, lng);
    for _ in 0..2 {
        let (back_lat, back_lng) = map_coords_from_gcj02(gcj_lat, gcj_lng);
        gcj_lat += lat - back_lat;
        gcj_lng += lng - back_lng;
    }
    (gcj_lat, gcj_lng)
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite())
}

const RVS_FIELD_MAP: [(&str, &str); 24] = [
    ("soc", "soc_status"),
    ("position", "position_status"),
    ("exterior", "exterior_status"),
    ("hvac", "hvac_status"),
    ("door", "door_status"),
    ("window", "window_status"),
    ("connection", "connection_status"),
    ("heating", "heating_status"),
    ("maintain", "maintain_status"),
    ("fota", "fota_status"),
    ("offcar_mode_status", "offcar_mode_status"),
    ("mode", "mode_status"),
    ("tyre", "tyre_status"),
    ("lv_batt", "lv_batt_status"),
    ("device_status", "device_status"),
    ("charge_status_order", "charge_status_order"),
    ("light", "light_status"),
    ("key", "key_status"),
    ("special", "special_status"),
    ("trip_share", "trip_share_status"),
    ("remote_operate", "remote_operate_status"),
    ("offcar_power_swap", "offcar_power_swap_status"),
    ("box", "box_status"),
    ("frdg", "frdg_status"),
];

const RVS_DIRECT_KEYS: [&str; 17] = [
    "light_status",
    "key_status",
    "special_status",
    "trip_share_status",
    "nearby_car_ctrl",
    "power_swap_order",
    "remote_operate_status",
    "offcar_power_swap_status",
    "box_status",
    "frdg_status",
    "mix_auth_status",
    "tyre_status",
    "window_status",
    "maintain_status",
    "lv_batt_status",
    "device_status",
    "charge_status_order",
];

/// Normalizes icar.nio.com RVS status responses into the `data.status.*` shape used by
/// the dashboard and persisted files (mirrors `normalizeRvsVehiclePayload`).
pub fn normalize_rvs_payload(payload: &Value) -> Value {
    let Some(data) = payload.get("data").and_then(Value::as_object) else {
        return payload.clone();
    };
    let mut status = data
        .get("status")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (from, to) in RVS_FIELD_MAP {
        if let Some(value) = data.get(from).filter(|v| v.is_object()) {
            if !status.get(to).is_some_and(Value::is_object) {
                status.insert(to.to_string(), value.clone());
            }
        }
        if let Some(value) = data.get(to).filter(|v| v.is_object()) {
            if !status.get(to).is_some_and(Value::is_object) {
                status.insert(to.to_string(), value.clone());
            }
        }
    }
    for key in RVS_DIRECT_KEYS {
        if let Some(value) = data.get(key).filter(|v| v.is_object()) {
            if !status.get(key).is_some_and(Value::is_object) {
                status.insert(key.to_string(), value.clone());
            }
        }
    }
    if let Some(vehicle_id) = data
        .get("vehicle_id")
        .or_else(|| status.get("vehicle_id"))
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        if !status.contains_key("vehicle_id") {
            status.insert(
                "vehicle_id".to_string(),
                Value::String(vehicle_id.to_string()),
            );
        }
    }
    if status.is_empty() {
        return payload.clone();
    }
    let mut next_data = data.clone();
    next_data.insert("status".to_string(), Value::Object(status));
    let mut next = payload.clone();
    if let Some(obj) = next.as_object_mut() {
        obj.insert("data".to_string(), Value::Object(next_data));
    }
    next
}

fn status_of(payload: &Value) -> Option<&serde_json::Map<String, Value>> {
    let data = payload.get("data")?.as_object()?;
    if let Some(status) = data.get("status").and_then(Value::as_object) {
        return Some(status);
    }
    Some(data)
}

pub fn matches_vehicle(payload: &Value, expected: &str, require_id: bool) -> bool {
    let Some(data) = payload.get("data").and_then(Value::as_object) else {
        return !require_id;
    };
    let mut ids = Vec::new();
    if let Some(id) = data
        .get("vehicle_id")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        ids.push(id);
    }
    if let Some(id) = data
        .get("status")
        .and_then(Value::as_object)
        .and_then(|s| s.get("vehicle_id"))
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        ids.push(id);
    }
    (!require_id || !ids.is_empty()) && ids.iter().all(|id| *id == expected)
}

/// Cars report vehicle state 4 both while their battery is swapped and while they install new
/// software. `fota_status` tells them apart: 3 is about to install, 4 is installing.
pub fn is_upgrading(payload: &Value) -> bool {
    let read = |block: &str, key: &str| {
        let status = status_of(payload)?;
        num(status.get(block)?.get(key))
    };
    read("exterior_status", "vehicle_state") == Some(4.0)
        && matches!(read("fota_status", "fota_status"), Some(3.0 | 4.0))
}

pub fn snapshot_from_payload(payload: &Value) -> Result<VehicleSnapshot, String> {
    let status =
        status_of(payload).ok_or_else(|| "车辆数据缺少 soc_status，无法显示电量".to_string())?;
    let soc_status = status
        .get("soc_status")
        .and_then(Value::as_object)
        .ok_or_else(|| "车辆数据缺少 soc_status，无法显示电量".to_string())?;
    let soc = num(soc_status.get("soc"))
        .ok_or_else(|| "车辆数据缺少 soc_status，无法显示电量".to_string())?;
    if !(0.0..=100.0).contains(&soc) {
        return Err("本次未取得有效电量，保留上次采样".to_string());
    }
    let position = status.get("position_status").and_then(Value::as_object);
    let raw_lat = position.and_then(|p| num(p.get("latitude"))).unwrap_or(0.0);
    let raw_lng = position
        .and_then(|p| num(p.get("longitude")))
        .unwrap_or(0.0);
    let (lat, lng) = map_coords_from_gcj02(raw_lat, raw_lng);
    let pos_ts = position
        .and_then(|p| num(p.get("sample_time")))
        .unwrap_or(0.0);
    let soc_ts = num(soc_status.get("sample_time")).unwrap_or(0.0);
    let has_pos = is_valid_gps(lat, lng);
    let sampled = if has_pos && pos_ts != 0.0 {
        pos_ts
    } else {
        soc_ts
    };
    let ts = if sampled != 0.0 {
        (if sampled < 1e11 {
            sampled * 1000.0
        } else {
            sampled
        }) as i64
    } else {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    };
    let exterior = status.get("exterior_status").and_then(Value::as_object);
    let hvac = status.get("hvac_status").and_then(Value::as_object);
    Ok(VehicleSnapshot {
        ts,
        soc,
        range: num(soc_status.get("remaining_range")).unwrap_or(0.0),
        actual_range: num(soc_status.get("remaining_actual_range")).unwrap_or(0.0),
        mileage: exterior.and_then(|e| num(e.get("mileage"))).unwrap_or(0.0),
        lat,
        lng,
        inside_temp: hvac.and_then(|h| num(h.get("temperature"))).unwrap_or(0.0),
        outside_temp: hvac
            .and_then(|h| num(h.get("outside_temperature")))
            .unwrap_or(0.0),
        // Installing software is no swap: the car stands.
        vehicle_state: if is_upgrading(payload) {
            Some(2.0)
        } else {
            exterior.and_then(|e| num(e.get("vehicle_state")))
        },
    })
}

pub fn snapshot_history_key(snapshot: &VehicleSnapshot) -> String {
    format!(
        "{}:{}:{}",
        snapshot.ts,
        (snapshot.lat * 1e4).round() as i64,
        (snapshot.lng * 1e4).round() as i64
    )
}

pub fn append_snapshot_history(
    stored: &[VehicleSnapshot],
    current: &VehicleSnapshot,
    max_points: usize,
) -> Vec<VehicleSnapshot> {
    let key = snapshot_history_key(current);
    if stored.iter().any(|p| snapshot_history_key(p) == key) {
        let start = stored.len().saturating_sub(max_points);
        return stored[start..].to_vec();
    }
    let mut next = stored.to_vec();
    next.push(current.clone());
    next.sort_by_key(|s| s.ts);
    if next.len() > max_points {
        next = next[next.len() - max_points..].to_vec();
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn onvo_status_without_tyre_window_heating_still_normalizes() {
        let payload: Value =
            serde_json::from_str(include_str!("../../../fixtures/onvo/status.json")).unwrap();
        let normalized = normalize_rvs_payload(&payload);
        let status = normalized["data"]["status"].as_object().unwrap();
        assert!(status.get("soc_status").is_some());
        assert!(status.get("tyre_status").is_none());
        assert!(status.get("window_status").is_none());
        assert!(status.get("heating_status").is_none());
        assert!(status.get("maintain_status").is_none());
        assert!(status.get("fota_status").is_none());

        let snapshot = snapshot_from_payload(&normalized).unwrap();
        assert_eq!(snapshot.soc, 62.0);
        assert_eq!(snapshot.range, 520.0);
        assert_eq!(snapshot.actual_range, 450.0);
        assert_eq!(snapshot.mileage, 1234.5);
        assert_eq!(snapshot.vehicle_state, Some(2.0));
        assert!(matches_vehicle(&normalized, "onvo-veh-1", true));
    }

    #[test]
    fn firefly_status_without_a_status_block_is_understood() {
        let payload: Value =
            serde_json::from_str(include_str!("../../../fixtures/firefly/status.json")).unwrap();
        let normalized = normalize_rvs_payload(&payload);
        let status = &normalized["data"]["status"];
        assert_eq!(status["tyre_status"]["front_left_wheel_press_bar"], 2.5);
        assert_eq!(status["window_status"]["win_front_left_posn"], 0);

        assert_eq!(
            status["mode_status"]["id"],
            "00000000000000000000000000000001"
        );
        assert_eq!(status["light_status"]["head_light_on"], 0);
        assert_eq!(status["tyre_status"]["front_left_wheel_temp"], 10);
        assert_eq!(status["window_status"]["sun_roof_posn"], 0);
        assert_eq!(status["fota_status"]["fota_status"], 0);
        assert_eq!(status["maintain_status"]["maintain_status"], 0);
        assert_eq!(status["hvac_status"]["air_conditioner_on"], false);
        assert_eq!(status["heating_status"]["seat_heat_frnt_le_sts"], 0);
        assert_eq!(status["offcar_mode_status"]["camping_mode"], 0);

        let snapshot = snapshot_from_payload(&normalized).unwrap();
        assert_eq!(snapshot.ts, 1_798_082_137_068);
        assert_eq!((snapshot.soc, snapshot.range), (66.0, 277.0));
        assert_eq!(snapshot.actual_range, 209.0);
        assert_eq!(snapshot.mileage, 11325.0);
        assert!(matches_vehicle(&normalized, "firefly-veh-1", true));
    }

    #[test]
    fn onvo_flat_rvs_fields_are_mapped_into_status() {
        let payload = json!({
            "result_code": "success",
            "data": {
                "vehicle_id": "onvo-veh-1",
                "soc": {"soc": 50, "remaining_range": 400, "sample_time": 1767000000},
                "exterior": {"vehicle_state": 2, "mileage": 10, "sample_time": 1767000000},
                "position": {"latitude": 31.2304, "longitude": 121.4737, "sample_time": 1767000000},
                "hvac": {"temperature": 20, "outside_temperature": 10, "sample_time": 1767000000},
                "door": {"vehicle_lock_status": 1},
                "connection": {"connected": true},
                "special": {},
                "offcar_mode_status": {"pet_mode": 0}
            }
        });
        let normalized = normalize_rvs_payload(&payload);
        let status = normalized["data"]["status"].as_object().unwrap();
        assert!(status.get("soc_status").is_some());
        assert!(status.get("door_status").is_some());
        assert!(status.get("special_status").is_some());
        assert_eq!(snapshot_from_payload(&normalized).unwrap().soc, 50.0);
    }
}
