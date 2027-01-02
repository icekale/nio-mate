use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::f64::consts::PI;

/// How many reports of a car `history.json` keeps.
pub const HISTORY_MAX_POINTS: usize = 2000;

/// One report of a car, as `history.json` and the database keep it. Zero where the car said nothing.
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

/// The Krasovsky ellipsoid that GCJ-02 is defined on: equatorial radius in metres and the square
/// of its eccentricity.
const AXIS: f64 = 6_378_245.0;
const E2: f64 = 0.006_693_421_622_965_943;

fn micro(degrees: f64) -> f64 {
    (degrees * 1e6).round() / 1e6
}

/// Four waves along one direction; the longer the period, the larger the swing.
fn sway(at: f64, long: f64, longest: f64) -> f64 {
    let wave = |size: f64, period: f64| size * (at * PI / period).sin();
    wave(20.0, 1.0) + wave(40.0, 3.0) + wave(long, 12.0) + wave(longest, 30.0)
}

/// How many metres GCJ-02 moves a point north and east. The formula is public and its numbers are
/// fixed; `gcj02ToWgs84` in `apps/web/modules/core.js` is the same one.
fn shift_at(lng: f64, lat: f64) -> (f64, f64) {
    let (x, y) = (lng - 105.0, lat - 35.0);
    let root = x.abs().sqrt();
    let ripple = 20.0 * (6.0 * x * PI).sin() + 20.0 * (2.0 * x * PI).sin();
    let north = 2.0 * x + 3.0 * y + 0.2 * y * y + 0.1 * x * y + 0.2 * root - 100.0
        + (ripple + sway(y, 160.0, 320.0)) * 2.0 / 3.0;
    let east = x
        + 2.0 * y
        + 0.1 * x * x
        + 0.1 * x * y
        + 0.1 * root
        + 300.0
        + (ripple + sway(x, 150.0, 300.0)) * 2.0 / 3.0;
    (north, east)
}

/// Takes and returns longitude first.
pub fn gcj02_to_wgs84(lng: f64, lat: f64) -> (f64, f64) {
    let (north, east) = shift_at(lng, lat);
    // Metres to degrees: at this latitude the ellipsoid curves differently along and across.
    let bulge = 1.0 - E2 * lat.to_radians().sin().powi(2);
    let across = AXIS / bulge.sqrt();
    let along = across * (1.0 - E2) / bulge;
    (
        micro(lng - (east / (across * lat.to_radians().cos())).to_degrees()),
        micro(lat - (north / along).to_degrees()),
    )
}

/// NIO reports GCJ-02, the records keep WGS-84. Outside China there is no shift.
pub fn map_coords_from_gcj02(lat: f64, lng: f64) -> (f64, f64) {
    if !(72.0..=138.0).contains(&lng) || !(0.8..=56.0).contains(&lat) {
        return (lat, lng);
    }
    let (lng, lat) = gcj02_to_wgs84(lng, lat);
    (lat, lng)
}

/// The way back, for services that expect GCJ-02. There is no formula for it: start from the
/// point itself and correct twice by how far off the result is.
pub fn map_coords_to_gcj02(lat: f64, lng: f64) -> (f64, f64) {
    (0..2).fold((lat, lng), |guess, _| {
        let back = map_coords_from_gcj02(guess.0, guess.1);
        (guess.0 + lat - back.0, guess.1 + lng - back.1)
    })
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// Blocks of the vehicle status that some answers also call by a shorter name, `soc` for
/// `soc_status`.
const SHORTENED: [&str; 21] = [
    "soc",
    "position",
    "exterior",
    "hvac",
    "door",
    "window",
    "connection",
    "heating",
    "maintain",
    "fota",
    "mode",
    "tyre",
    "lv_batt",
    "light",
    "key",
    "special",
    "trip_share",
    "remote_operate",
    "offcar_power_swap",
    "box",
    "frdg",
];
const ALWAYS_WHOLE: [&str; 6] = [
    "offcar_mode_status",
    "device_status",
    "charge_status_order",
    "nearby_car_ctrl",
    "power_swap_order",
    "mix_auth_status",
];

/// Puts every block where the pages look for it, in `data.status`. NIO answers that way itself;
/// ONVO and Firefly put blocks next to `status` or leave it out. A block that is there stays.
pub fn normalize_rvs_payload(answer: &Value) -> Value {
    let Some(data) = answer.get("data").and_then(Value::as_object) else {
        return answer.clone();
    };
    let inside = data.get("status").and_then(Value::as_object);
    let mut status = inside.cloned().unwrap_or_default();
    let mut adopt = |name: &str, called: &str| {
        let Some(block) = data.get(called).filter(|block| block.is_object()) else {
            return;
        };
        if !status.get(name).is_some_and(Value::is_object) {
            status.insert(name.to_string(), block.clone());
        }
    };
    for short in SHORTENED {
        let name = format!("{short}_status");
        adopt(&name, short);
        adopt(&name, &name);
    }
    for name in ALWAYS_WHOLE {
        adopt(name, name);
    }
    if let Some(id) = data
        .get("vehicle_id")
        .filter(|id| !matches!(id.as_str(), None | Some("")))
    {
        status.entry("vehicle_id").or_insert_with(|| id.clone());
    }
    let mut answer = answer.clone();
    if !status.is_empty() {
        answer["data"]["status"] = Value::Object(status);
    }
    answer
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

/// What the records keep of an answer. Without a battery level it is no report at all.
pub fn snapshot_from_payload(answer: &Value) -> Result<VehicleSnapshot, String> {
    let status = status_of(answer);
    let read = |block: &str, key: &str| num(status?.get(block)?.get(key));
    let soc = read("soc_status", "soc").ok_or("这次的车况里没有电量")?;
    if !(0.0..=100.0).contains(&soc) {
        return Err("这次的电量不对，保留上次的记录".into());
    }
    let place = |key: &str| read("position_status", key).unwrap_or(0.0);
    let (lat, lng) = map_coords_from_gcj02(place("latitude"), place("longitude"));
    let on_earth = lat.abs() <= 90.0 && lng.abs() <= 180.0 && (lat, lng) != (0.0, 0.0);
    // Battery and position are reported separately. The position counts, as trips are made of it.
    let at = |block: &str| read(block, "sample_time").filter(|at| *at != 0.0);
    let position_at = at("position_status").filter(|_| on_earth);
    let ts = match position_at.or_else(|| at("soc_status")) {
        // Some answers give seconds, others milliseconds.
        Some(seconds) if seconds < 1e11 => (seconds * 1000.0) as i64,
        Some(millis) => millis as i64,
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64),
    };
    let or_zero = |block: &str, key: &str| read(block, key).unwrap_or(0.0);
    Ok(VehicleSnapshot {
        ts,
        soc,
        range: or_zero("soc_status", "remaining_range"),
        actual_range: or_zero("soc_status", "remaining_actual_range"),
        mileage: or_zero("exterior_status", "mileage"),
        lat,
        lng,
        inside_temp: or_zero("hvac_status", "temperature"),
        outside_temp: or_zero("hvac_status", "outside_temperature"),
        // Installing software is no swap: the car stands.
        vehicle_state: match is_upgrading(answer) {
            true => Some(2.0),
            false => read("exterior_status", "vehicle_state"),
        },
    })
}

/// A parked car answers with the same report again and again: same time, same place to about ten
/// metres.
fn same_report(one: &VehicleSnapshot, other: &VehicleSnapshot) -> bool {
    let near = |one: f64, other: f64| (one * 1e4).round() == (other * 1e4).round();
    one.ts == other.ts && near(one.lat, other.lat) && near(one.lng, other.lng)
}

/// The history with this report, oldest first and no longer than `longest`.
pub fn append_snapshot_history(
    history: &[VehicleSnapshot],
    report: &VehicleSnapshot,
    longest: usize,
) -> Vec<VehicleSnapshot> {
    let mut history = history.to_vec();
    if !history.iter().any(|known| same_report(known, report)) {
        history.push(report.clone());
        history.sort_by_key(|report| report.ts);
    }
    history.drain(..history.len().saturating_sub(longest));
    history
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The same points are checked against `core.js` in `scripts/coordinates.test.ts`.
    #[test]
    fn coordinates_match_the_web_pages() {
        let cases: Vec<[f64; 4]> =
            serde_json::from_str(include_str!("../../../fixtures/coordinates.json")).unwrap();
        for [lat, lng, wgs_lat, wgs_lng] in cases {
            assert_eq!(map_coords_from_gcj02(lat, lng), (wgs_lat, wgs_lng));
            let back = map_coords_to_gcj02(wgs_lat, wgs_lng);
            assert!((back.0 - lat).abs() < 1e-5 && (back.1 - lng).abs() < 1e-5);
        }
    }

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

    #[test]
    fn the_history_takes_each_report_once() {
        let report = |ts: i64, lat: f64| VehicleSnapshot {
            ts,
            soc: 50.0,
            range: 300.0,
            actual_range: 250.0,
            mileage: 1000.0,
            lat,
            lng: 121.0,
            inside_temp: 20.0,
            outside_temp: 10.0,
            vehicle_state: None,
        };
        let days = |history: &[VehicleSnapshot]| history.iter().map(|r| r.ts).collect::<Vec<_>>();
        let history =
            append_snapshot_history(&[report(1, 31.0), report(3, 31.0)], &report(2, 31.0), 9);
        assert_eq!(days(&history), [1, 2, 3], "in order of time");
        // The position of a parked car trembles by a metre or so.
        let same = append_snapshot_history(&history, &report(2, 31.00001), 9);
        assert_eq!(same, history);
        let moved = append_snapshot_history(&history, &report(2, 31.001), 9);
        assert_eq!(days(&moved), [1, 2, 2, 3]);
        assert_eq!(
            days(&append_snapshot_history(&history, &report(4, 31.0), 3)),
            [2, 3, 4]
        );
    }

    #[test]
    fn a_report_needs_a_battery_level_and_takes_the_time_of_the_position() {
        let at = |soc: Value, position: Value| {
            snapshot_from_payload(&json!({"data": {"status": {
                "soc_status": {"soc": soc, "sample_time": 1_767_000_000},
                "position_status": position,
            }}}))
        };
        assert_eq!(
            at(json!(null), json!({})).unwrap_err(),
            "这次的车况里没有电量"
        );
        assert_eq!(
            at(json!(101), json!({})).unwrap_err(),
            "这次的电量不对，保留上次的记录"
        );
        let place =
            json!({"latitude": 31.2, "longitude": 121.4, "sample_time": 1_767_000_060_000_i64});
        assert_eq!(at(json!(50), place).unwrap().ts, 1_767_000_060_000);
        // Without a place, its time says nothing.
        let nowhere = json!({"latitude": 0, "longitude": 0, "sample_time": 1_767_000_060_000_i64});
        assert_eq!(at(json!(50), nowhere).unwrap().ts, 1_767_000_000_000);
    }
}
