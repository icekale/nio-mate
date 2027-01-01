//! Publishes every car to an MQTT broker, for Home Assistant and similar tools.
//! Topics and payloads: `docs/contracts/mqtt.md`. Home Assistant can also read the same states
//! without a broker, see `home_assistant.rs`.

use crate::workspace::{env_text, parse_env_file};
use nio_api::AppState;
use nio_auth::{sha256_hex, vehicle_key, NioCar};
use nio_core::{match_geofence, state_of_position, GeofenceRecord, VehicleLogPosition};
use nio_store::Store;
use rumqttc::{
    AsyncClient, Event, LastWill, MqttOptions, Packet, QoS, TlsConfiguration, Transport,
};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(3);
/// Leaf below the car's topic with NIO's picture of it, or that of its model.
const PICTURE: &str = "picture";
/// Records older than this were not made just now, for example those from a restored backup.
const RECENT_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    host: String,
    port: u16,
    tls: bool,
    username: String,
    password: String,
    prefix: String,
    /// Empty turns the Home Assistant discovery off.
    discovery: String,
    interval_ms: i64,
    english: bool,
}

fn topic_part(input: Option<&str>, fallback: &str) -> String {
    let text = input.unwrap_or(fallback).trim().trim_matches('/');
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/');
    if text.chars().all(valid) {
        text.to_string()
    } else {
        fallback.to_string()
    }
}

impl Settings {
    /// `None` while MQTT is off or the address is unusable.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let text = |key: &str| get(key).map(|value| value.trim().to_string());
        if text("NIO_MQTT_ENABLED").as_deref() != Some("1") {
            return None;
        }
        let url = text("NIO_MQTT_URL").unwrap_or_default();
        let url = if url.contains("://") {
            url
        } else {
            format!("mqtt://{url}")
        };
        let url = url::Url::parse(&url).ok()?;
        let tls = match url.scheme() {
            "mqtt" => false,
            "mqtts" => true,
            _ => return None,
        };
        let interval = text("NIO_MQTT_PUBLISH_SEC").and_then(|sec| sec.parse::<i64>().ok());
        let interval = interval.filter(|sec| *sec > 0).unwrap_or(60);
        let prefix = topic_part(text("NIO_MQTT_TOPIC_PREFIX").as_deref(), "nio_mate");
        Some(Self {
            host: url.host_str().filter(|host| !host.is_empty())?.to_string(),
            port: url.port().unwrap_or(if tls { 8883 } else { 1883 }),
            tls,
            username: text("NIO_MQTT_USERNAME").unwrap_or_default(),
            password: get("NIO_MQTT_PASSWORD").unwrap_or_default(),
            prefix: if prefix.is_empty() {
                "nio_mate".to_string()
            } else {
                prefix
            },
            discovery: topic_part(
                text("NIO_MQTT_DISCOVERY_PREFIX").as_deref(),
                "homeassistant",
            ),
            interval_ms: interval.clamp(10, 3600) * 1000,
            english: crate::alert_rules::wants_english(&get),
        })
    }

    fn service_topic(&self) -> String {
        format!("{}/service/availability", self.prefix)
    }

    fn car_topic(&self, car: &str, leaf: &str) -> String {
        format!("{}/cars/{car}/{leaf}", self.prefix)
    }
}

/// `scripts/vehicle-log.ts` names: camelCase in JSON, snake_case on the broker.
fn snake(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// A record without the ids of the account and the car, which must not leave this program.
fn public_record(record: &impl Serialize) -> Map<String, Value> {
    let Ok(Value::Object(fields)) = serde_json::to_value(record) else {
        return Map::new();
    };
    let private = ["id", "profile", "vehicleId", "notes", "createdAt"];
    fields
        .into_iter()
        .filter(|(key, _)| !private.contains(&key.as_str()))
        .map(|(key, value)| (snake(&key), value))
        .collect()
}

fn reference(car: &str, id: &str) -> String {
    sha256_hex(&format!("{car}:{id}"))[..24].to_string()
}

fn number(value: Option<&Value>) -> Value {
    value.filter(|v| v.is_number()).cloned().unwrap_or_default()
}

fn whole(value: Option<&Value>) -> Value {
    let value = value.and_then(Value::as_f64);
    value.map_or(Value::Null, |v| json!(v as i64))
}

/// NIO gives some times in seconds and some in milliseconds.
fn epoch_ms(at: f64) -> i64 {
    (if at < 1e11 { at * 1000.0 } else { at }) as i64
}

/// What the database adds to a sample: since when the car is in this state, by its name, and the
/// energy of the last charge.
#[derive(Default)]
pub struct Recorded {
    pub state: Option<(String, i64)>,
    pub charged_kwh: Option<f64>,
}

/// The state payload of one car, or `None` without a usable sample.
pub fn state_payload(
    id: &str,
    car: &NioCar,
    vehicle: &Value,
    fetch: &Value,
    fences: &[GeofenceRecord],
    recorded: &Recorded,
    now: i64,
) -> Option<Value> {
    let snapshot = nio_fetch::snapshot_from_payload(vehicle).ok()?;
    let status = vehicle.pointer("/data/status")?;
    let at = |path: &str| status.pointer(path);
    let flag = |path: &str| at(path).and_then(Value::as_f64);
    let position: VehicleLogPosition = serde_json::from_value(json!({
        "vehicleId": "", "ts": snapshot.ts, "vehicleState": snapshot.vehicle_state,
        "chargeState": number(at("/soc_status/charge_state")),
    }))
    .ok()?;
    let gps = nio_core::is_valid_gps(Some(snapshot.lat), Some(snapshot.lng));
    let place = |value: f64| if gps { json!(value) } else { Value::Null };
    let doors = at("/door_status").filter(|doors| doors.is_object());
    let open_doors = doors.map(|doors| {
        let lids = [
            "door_ajar_front_left_status",
            "door_ajar_front_right_status",
            "door_ajar_rear_left_status",
            "door_ajar_rear_right_status",
            "engine_hood_ajar_status",
            "tailgate_ajar_status",
        ];
        let open = |lid: &str| doors[lid].as_f64().is_some_and(|state| state != 1.0);
        lids.into_iter().filter(|lid| open(lid)).count()
    });
    // 1 is closed for the doors; the windows say how far they are open in percent, and more than
    // that when they do not know.
    let ajar = |name: &str| flag(&format!("/door_status/{name}_status")).map(|state| state != 1.0);
    let window = |name: &str| {
        flag(&format!("/window_status/{name}_posn")).filter(|open| (0.0..=100.0).contains(open))
    };
    let windows = [
        ("front_left", window("win_front_left")),
        ("front_right", window("win_front_right")),
        ("rear_left", window("win_rear_left")),
        ("rear_right", window("win_rear_right")),
        ("sunroof", window("sun_roof")),
    ];
    let known: Vec<f64> = windows.iter().filter_map(|(_, open)| *open).collect();
    let open_windows = known.iter().filter(|open| **open > 0.0).count();
    let mode = |name: &str, on: f64| {
        flag(&format!("/offcar_mode_status/{name}_mode")).map(|value| value >= on)
    };
    let heating = |name: &str| flag(&format!("/heating_status/{name}_sts")).map(|on| on > 0.0);
    // 0 is what a wheel says that has not measured anything yet; its temperature means nothing then.
    let wheel = |corner: &str, what: &str| flag(&format!("/tyre_status/{corner}_wheel_{what}"));
    let pressure = |corner: &str| wheel(corner, "press_bar").filter(|bar| *bar > 0.0);
    let corners = ["front_left", "front_right", "rear_left", "rear_right"];
    let wheels = |read: &dyn Fn(&str) -> Option<f64>| -> Map<String, Value> {
        let values = corners.iter();
        values
            .map(|corner| (corner.to_string(), json!(read(corner))))
            .collect()
    };
    let charging = flag("/soc_status/charge_state") == Some(1.0);
    let minutes_left = flag("/soc_status/estimate_charge_time").filter(|_| charging);
    let full_at = minutes_left.filter(|left| *left > 0.0).and_then(|left| {
        let read_at = flag("/soc_status/sample_time").filter(|at| *at > 0.0)?;
        Some(epoch_ms(read_at) + (left * 60_000.0) as i64)
    });
    let range = flag("/soc_status/remaining_range").filter(|km| *km > 0.0);
    let achieved = flag("/soc_status/remaining_actual_range").zip(range);
    // `lock_soc` has a value all the time, but only counts while the lock is on.
    let locked_at =
        flag("/soc_status/lock_soc").filter(|_| flag("/soc_status/soc_lock_status") == Some(1.0));
    let limit = flag("/soc_status/charging_limit")
        .or(locked_at)
        .or(flag("/soc_status/max_soc"));
    let state = state_of_position(&position);
    let since = recorded.state.as_ref().filter(|(name, _)| *name == state);
    let sampled = flag("/position_status/sample_time").filter(|at| *at > 0.0);
    let position_at = sampled.map(epoch_ms);
    let version = |path: &str| at(path).and_then(Value::as_str).filter(|v| !v.is_empty());
    let newest = version("/fota_status/current_version");
    let step = flag("/fota_status/fota_status");
    let running = nio_core::running_version(step, newest, version("/fota_status/last_version"));
    let fence = match_geofence(fences, Some(snapshot.lat), Some(snapshot.lng)).filter(|_| gps);
    let mut out = json!({
        "schema_version": 1,
        "car_id": id,
        "name": Some(&car.name).filter(|name| !name.is_empty()),
        "model": car.model,
        "picture": car.image.as_deref().map(nio_auth::image_version),
        "published_at": now,
        "sampled_at": snapshot.ts,
        "fetch": {"ok": fetch["ok"], "at": fetch["at"], "error": fetch["error"]},
        "state": state,
        "state_since": since.map(|(_, at)| at),
        "connected": at("/connection_status/connected").and_then(Value::as_bool),
        "awake": at("/connection_status/cdc_connected").and_then(Value::as_bool),
        "soc": number(at("/soc_status/soc")),
        "range_km": number(at("/soc_status/remaining_range")),
        "actual_range_km": number(at("/soc_status/remaining_actual_range")),
        "range_achieved_percent": achieved.map(|(actual, range)| (actual / range * 1000.0).round() / 10.0),
        "mileage_km": number(at("/exterior_status/mileage")),
        "vehicle_state": whole(at("/exterior_status/vehicle_state")),
        "charge_state": whole(at("/soc_status/charge_state")),
        "inside_temp_c": number(at("/hvac_status/temperature")),
        "outside_temp_c": number(at("/hvac_status/outside_temperature")),
        "climate_on": at("/hvac_status/air_conditioner_on").and_then(Value::as_bool),
        "locked": match flag("/door_status/vehicle_lock_status") {
            Some(1.0) => Some(true),
            Some(0.0) => Some(false),
            _ => None,
        },
        "latitude": place(snapshot.lat),
        "longitude": place(snapshot.lng),
        "position_at": position_at,
        "software_version": running,
        "fota": {
            "status": whole(at("/fota_status/fota_status")),
            "last_version": version("/fota_status/last_version"),
            "new_version": newest.filter(|_| newest != running),
            "download_percent": number(at("/fota_status/download_percent")),
            // Counted in thousandths.
            "install_percent": flag("/fota_status/flash_progress").map(|done| done / 10.0),
        },
        "geofence": fence.map(|fence| json!({"id": fence.id, "name": fence.name})),
    });
    // In parts: the macro only takes so many at once.
    let charge = json!({
        "charging_power_w": number(at("/soc_status/charging_power")),
        "charging_voltage_v": number(at("/soc_status/charging_voltage")),
        "charging_current_a": number(at("/soc_status/charging_current")),
        "charge_minutes_left": minutes_left,
        "charge_full_at": full_at,
        "charge_limit_soc": limit,
        "charge_energy_added_kwh": recorded.charged_kwh,
        "battery_preheating": heating("hv_batt_pre"),
        "battery_warming": heating("btry_warm_up"),
        "lv_battery_front_soc": number(at("/lv_batt_status/lv_batt_soc_fr")),
        "lv_battery_rear_soc": number(at("/lv_batt_status/lv_batt_soc_re")),
    });
    let openings = json!({
        "open_doors": open_doors,
        "doors": {
            "front_left": ajar("door_ajar_front_left"),
            "front_right": ajar("door_ajar_front_right"),
            "rear_left": ajar("door_ajar_rear_left"),
            "rear_right": ajar("door_ajar_rear_right"),
            "hood": ajar("engine_hood_ajar"),
            "trunk": ajar("tailgate_ajar"),
            "charge_port": ajar("second_charge_port_ajar"),
        },
        "open_windows": (!known.is_empty()).then_some(open_windows),
        "windows": windows.into_iter().map(|(name, open)| (name.to_string(), json!(open))).collect::<Map<_, _>>(),
        "modes": {
            "guard": mode("defender", 2.0),
            "camping": mode("camping", 1.0),
            "pet": mode("pet", 1.0),
            "power_hold": mode("power_hold", 1.0),
        },
        "tyre_bar": wheels(&pressure),
        "tyre_temp_c": wheels(&|corner| wheel(corner, "temp").filter(|_| pressure(corner).is_some())),
    });
    for (name, value) in [charge, openings]
        .iter()
        .filter_map(Value::as_object)
        .flatten()
    {
        out[name] = value.clone();
    }
    Some(out)
}

/// Home Assistant's description of each reading: topic and payload.
pub fn discovery(
    settings: &Settings,
    car: &NioCar,
    id: &str,
    state: &Value,
) -> Vec<(String, Value)> {
    if settings.discovery.is_empty() {
        return Vec::new();
    }
    let onoff = |test: &str, off: &str| format!("{{{{ 'ON' if {test} else {off} }}}}");
    let number = |name: &str| format!("{{{{ value_json.{name} }}}}");
    let time = |name: &str| {
        format!("{{{{ (value_json.{name} / 1000) | as_datetime if value_json.{name} else none }}}}")
    };
    let sensors = [
        (
            "soc",
            "电量",
            number("soc"),
            Some("battery"),
            Some("%"),
            Some("measurement"),
        ),
        (
            "range",
            "标准续航",
            number("range_km"),
            Some("distance"),
            Some("km"),
            Some("measurement"),
        ),
        (
            "actual_range",
            "实际续航",
            number("actual_range_km"),
            Some("distance"),
            Some("km"),
            Some("measurement"),
        ),
        (
            "range_achieved",
            "续航达成率",
            number("range_achieved_percent"),
            None,
            Some("%"),
            Some("measurement"),
        ),
        (
            "mileage",
            "总里程",
            number("mileage_km"),
            Some("distance"),
            Some("km"),
            Some("total_increasing"),
        ),
        (
            "state",
            "车辆状态",
            number("state"),
            Some("enum"),
            None,
            None,
        ),
        (
            "inside_temp",
            "车内温度",
            number("inside_temp_c"),
            Some("temperature"),
            Some("°C"),
            Some("measurement"),
        ),
        (
            "outside_temp",
            "车外温度",
            number("outside_temp_c"),
            Some("temperature"),
            Some("°C"),
            Some("measurement"),
        ),
        (
            "charging_power",
            "充电功率",
            number("charging_power_w"),
            Some("power"),
            Some("W"),
            Some("measurement"),
        ),
        (
            "geofence",
            "地理围栏",
            "{{ value_json.geofence.name if value_json.geofence else 'none' }}".to_string(),
            None,
            None,
            None,
        ),
        (
            "state_since",
            "当前状态开始时间",
            time("state_since"),
            Some("timestamp"),
            None,
            None,
        ),
        (
            "sampled_at",
            "车况时间",
            time("sampled_at"),
            Some("timestamp"),
            None,
            None,
        ),
        (
            "charging_voltage",
            "充电电压",
            number("charging_voltage_v"),
            Some("voltage"),
            Some("V"),
            Some("measurement"),
        ),
        (
            "charging_current",
            "充电电流",
            number("charging_current_a"),
            Some("current"),
            Some("A"),
            Some("measurement"),
        ),
        (
            "charge_minutes_left",
            "充满还需",
            number("charge_minutes_left"),
            Some("duration"),
            Some("min"),
            Some("measurement"),
        ),
        (
            "charge_full_at",
            "预计充满时间",
            time("charge_full_at"),
            Some("timestamp"),
            None,
            None,
        ),
        (
            "charge_limit",
            "充电上限",
            number("charge_limit_soc"),
            None,
            Some("%"),
            Some("measurement"),
        ),
        (
            "charge_energy_added",
            "最近一次充入电量",
            number("charge_energy_added_kwh"),
            Some("energy"),
            Some("kWh"),
            Some("total_increasing"),
        ),
        (
            "lv_battery_front",
            "前低压电瓶",
            number("lv_battery_front_soc"),
            Some("battery"),
            Some("%"),
            Some("measurement"),
        ),
        (
            "lv_battery_rear",
            "后低压电瓶",
            number("lv_battery_rear_soc"),
            Some("battery"),
            Some("%"),
            Some("measurement"),
        ),
        (
            "software_version",
            "软件版本",
            number("software_version"),
            None,
            None,
            None,
        ),
        (
            "update_download",
            "升级下载进度",
            number("fota.download_percent"),
            None,
            Some("%"),
            Some("measurement"),
        ),
        (
            "update_install",
            "升级安装进度",
            number("fota.install_percent"),
            None,
            Some("%"),
            Some("measurement"),
        ),
    ];
    let tyres = [
        ("front_left", "左前胎压", "左前胎温"),
        ("front_right", "右前胎压", "右前胎温"),
        ("rear_left", "左后胎压", "左后胎温"),
        ("rear_right", "右后胎压", "右后胎温"),
    ];
    let switches = [
        // Home Assistant reads ON of this class as "unlocked".
        ("locked", "车门锁", "lock", onoff("value_json.locked == false", "('OFF' if value_json.locked == true else none)")),
        ("charging", "充电中", "battery_charging", onoff("value_json.state == 'charging'", "'OFF'")),
        ("doors_open", "门盖未关", "door", "{{ none if value_json.open_doors is none else ('ON' if value_json.open_doors > 0 else 'OFF') }}".to_string()),
        ("windows_open", "车窗未关", "window", "{{ none if value_json.open_windows is none else ('ON' if value_json.open_windows > 0 else 'OFF') }}".to_string()),
        ("update_available", "有新版本", "update", "{{ none if value_json.fota.status is none else ('ON' if value_json.fota.status > 0 else 'OFF') }}".to_string()),
        ("fetch_problem", "读取异常", "problem", onoff("value_json.fetch.ok == false", "('OFF' if value_json.fetch.ok == true else none)")),
    ];
    // Each of these is true, false or not known.
    let flags = [
        ("door_front_left", "左前门", "door", "doors.front_left"),
        ("door_front_right", "右前门", "door", "doors.front_right"),
        ("door_rear_left", "左后门", "door", "doors.rear_left"),
        ("door_rear_right", "右后门", "door", "doors.rear_right"),
        ("hood", "前舱盖", "door", "doors.hood"),
        ("trunk", "尾门", "door", "doors.trunk"),
        ("charge_port", "充电口", "opening", "doors.charge_port"),
        (
            "window_front_left",
            "左前窗",
            "window",
            "windows.front_left",
        ),
        (
            "window_front_right",
            "右前窗",
            "window",
            "windows.front_right",
        ),
        ("window_rear_left", "左后窗", "window", "windows.rear_left"),
        (
            "window_rear_right",
            "右后窗",
            "window",
            "windows.rear_right",
        ),
        ("sunroof", "天窗", "window", "windows.sunroof"),
        ("guard_mode", "守卫模式", "running", "modes.guard"),
        ("camping_mode", "露营模式", "running", "modes.camping"),
        ("pet_mode", "宠物模式", "running", "modes.pet"),
        ("power_hold", "离车不下电", "running", "modes.power_hold"),
        ("climate", "空调", "running", "climate_on"),
        (
            "battery_preheating",
            "电池预热",
            "running",
            "battery_preheating",
        ),
        ("battery_warming", "电池保温", "running", "battery_warming"),
        ("connected", "车辆联网", "connectivity", "connected"),
        ("awake", "车机在线", "connectivity", "awake"),
    ];
    let flags = flags.map(|(slug, name, class, field)| {
        let value = format!("value_json.{field}");
        let template =
            format!("{{{{ none if {value} is none else ('ON' if {value} else 'OFF') }}}}");
        (slug, name, class, template)
    });
    // About the car's systems and the reading of them, not about the car on the road.
    let diagnostic = [
        "sampled_at",
        "lv_battery_front",
        "lv_battery_rear",
        "software_version",
        "update_download",
        "update_install",
        "update_available",
        "fetch_problem",
        "connected",
        "awake",
    ];
    let mut device = json!({
        "identifiers": [format!("nio_mate_{id}")],
        "name": if car.name.is_empty() { format!("NIO Mate {}", &id[..6]) } else { car.name.clone() },
        "manufacturer": "NIO",
    });
    if let Some(model) = &car.model {
        device["model"] = json!(model);
    }
    if !state["software_version"].is_null() {
        device["sw_version"] = state["software_version"].clone();
    }
    let entity = |component: &str, slug: &str, name: &str, template: String, extra: Value| {
        let name = match settings.english {
            true => nio_core::words::english(name),
            false => name.to_string(),
        };
        let mut config = json!({
            "name": name,
            "unique_id": format!("nio_mate_{id}_{slug}"),
            "state_topic": settings.car_topic(id, "state"),
            "availability": [
                {"topic": settings.service_topic()},
                {"topic": settings.car_topic(id, "availability")},
            ],
            "availability_mode": "all",
            "payload_available": "online",
            "payload_not_available": "offline",
            "value_template": template,
            "device": device,
        });
        if diagnostic.contains(&slug) {
            config["entity_category"] = json!("diagnostic");
        }
        if let Some(icon) = icon(slug) {
            config["icon"] = json!(format!("mdi:{icon}"));
        }
        if let Some(decimals) = decimals(slug) {
            config["suggested_display_precision"] = json!(decimals);
        }
        for (key, value) in extra.as_object().into_iter().flatten() {
            if !value.is_null() {
                config[key] = value.clone();
            }
        }
        let topic = format!(
            "{}/{component}/nio_mate_{id}_{slug}/config",
            settings.discovery
        );
        (topic, config)
    };
    let mut out = Vec::new();
    for (slug, name, template, class, unit, kind) in sensors {
        // Only some cars tell about their low-voltage batteries.
        if slug.starts_with("lv_battery") && state[format!("{slug}_soc")].is_null() {
            continue;
        }
        let options = (slug == "state").then(|| json!(["driving", "charging", "parked", "swap"]));
        let extra = json!({
            "device_class": class, "unit_of_measurement": unit, "state_class": kind, "options": options,
        });
        out.push(entity("sensor", slug, name, template, extra));
    }
    for (corner, pressure, temperature) in tyres {
        // Not every car tells about its tyres.
        if state["tyre_bar"][corner].is_null() {
            continue;
        }
        for (kind, field, name, class, unit) in [
            ("tyre", "tyre_bar", pressure, "pressure", "bar"),
            ("tyre_temp", "tyre_temp_c", temperature, "temperature", "°C"),
        ] {
            let extra = json!({
                "device_class": class, "unit_of_measurement": unit, "state_class": "measurement",
            });
            let value = number(&format!("{field}.{corner}"));
            let slug = format!("{kind}_{corner}");
            out.push(entity("sensor", &slug, name, value, extra));
        }
    }
    for (slug, name, class, template) in switches.into_iter().chain(flags) {
        let extra = json!({"device_class": class, "payload_on": "ON", "payload_off": "OFF"});
        out.push(entity("binary_sensor", slug, name, template, extra));
    }
    // Puts the car on the map. It takes the position from the attributes and works out the zone.
    let (topic, mut place) = entity(
        "device_tracker",
        "location",
        "位置",
        String::new(),
        json!({"source_type": "gps"}),
    );
    if let Some(place) = place.as_object_mut() {
        place.remove("state_topic");
        place.remove("value_template");
    }
    let extra = json!({
        "image_topic": settings.car_topic(id, PICTURE), "content_type": "image/webp",
    });
    let (picture_topic, mut picture) = entity("image", PICTURE, "车图", String::new(), extra);
    if let Some(picture) = picture.as_object_mut() {
        picture.remove("state_topic");
        picture.remove("value_template");
    }
    out.push((picture_topic, picture));
    place["json_attributes_topic"] = json!(settings.car_topic(id, "state"));
    place["json_attributes_template"] = json!("{{ {'latitude': value_json.latitude, 'longitude': value_json.longitude, 'gps_accuracy': 0} | tojson if value_json.latitude is not none else '{}' }}");
    out.push((topic, place));
    out
}

/// For entities whose class has no icon of its own, or one that has nothing to do with cars.
fn icon(slug: &str) -> Option<&'static str> {
    Some(match slug {
        "state" | "location" | "hood" => "car",
        "range" => "map-marker-distance",
        "actual_range" => "road-variant",
        "range_achieved" => "percent-outline",
        "mileage" => "counter",
        "geofence" => "map-marker-radius",
        "charge_limit" => "battery-lock",
        "charge_energy_added" => "battery-plus",
        "software_version" => "chip",
        "update_download" => "download",
        "update_install" => "progress-wrench",
        "trunk" => "car-back",
        "charge_port" => "ev-plug-type2",
        "guard_mode" => "shield-car",
        "camping_mode" => "tent",
        "pet_mode" => "paw",
        "power_hold" => "power",
        "climate" => "fan",
        "battery_preheating" | "battery_warming" => "heat-wave",
        "awake" => "car-connected",
        _ if slug.starts_with("door") => "car-door",
        _ if slug.starts_with("tyre") && !slug.starts_with("tyre_temp") => "tire",
        _ => return None,
    })
}

/// Without this Home Assistant shows a distance as "352.00 km".
fn decimals(slug: &str) -> Option<u8> {
    Some(match slug {
        "soc" | "range" | "actual_range" | "range_achieved" | "mileage" => 0,
        "charge_limit" | "charging_power" => 0,
        "inside_temp" | "outside_temp" | "charge_energy_added" => 1,
        _ if slug.starts_with("tyre_temp") => 0,
        _ if slug.starts_with("tyre") => 1,
        _ => return None,
    })
}

/// What the broker was last told about one car.
#[derive(Default)]
struct CarFeed {
    stamp: Option<std::time::SystemTime>,
    published_at: i64,
    discovery: Vec<(String, Value)>,
    /// The version of the picture the broker has, or the model it shows.
    picture: Option<String>,
    /// `None` until the first sample was compared.
    seen: Option<Seen>,
}

#[derive(Default)]
struct Seen {
    fence: Option<GeofenceRecord>,
    /// Id of a finished drive, version or session, and what was said about it.
    records: HashMap<String, (i64, bool)>,
}

/// Leaf below the car's topic, whether the broker keeps it, and the payload.
type Message = (String, bool, Value);

impl CarFeed {
    /// Trips, charges, arrivals and new software since the last look.
    fn events(
        &mut self,
        store: &Store,
        (profile, vehicle, car): (&str, &str, &str),
        state: &Value,
        fences: &[GeofenceRecord],
        now: i64,
    ) -> Vec<Message> {
        let first = self.seen.is_none();
        let seen = self.seen.get_or_insert_with(Seen::default);
        let mut out = Vec::new();
        let mut send = |leaf: &str, event: &str, at: i64, fields: Map<String, Value>| {
            let mut body = json!({
                "schema_version": 1, "car_id": car, "event": event, "at": at, "published_at": now,
            });
            for (key, value) in fields {
                body[key] = value;
            }
            if !first && now - at < RECENT_MS {
                out.push((format!("events/{leaf}"), false, body));
            }
        };

        let here = state["geofence"]["id"].as_str();
        let here = fences.iter().find(|fence| Some(fence.id.as_str()) == here);
        if here.map(|fence| &fence.id) != seen.fence.as_ref().map(|fence| &fence.id) {
            let at = state["sampled_at"].as_i64().unwrap_or(now);
            let left = std::mem::replace(&mut seen.fence, here.cloned());
            for (event, fence) in [("leave", left.as_ref()), ("enter", here)] {
                let Some(fence) = fence else { continue };
                let fields = json!({
                    "geofence": {
                        "id": fence.id, "name": fence.name, "lat": fence.lat, "lng": fence.lng,
                        "radius_m": fence.radius_m, "cost_per_kwh": fence.cost_per_kwh,
                        "cost_per_minute": fence.cost_per_minute, "session_fee": fence.session_fee,
                    },
                    "latitude": state["latitude"], "longitude": state["longitude"],
                });
                send(
                    "geofence",
                    event,
                    at,
                    fields.as_object().cloned().unwrap_or_default(),
                );
            }
        }

        let moving = state["state"] == "driving";
        let drives = store
            .list_drives(profile, vehicle, Some(5))
            .unwrap_or_default();
        for (index, drive) in drives.iter().enumerate().rev() {
            let ended = index > 0 || !moving;
            let before = seen.records.insert(drive.id.clone(), (drive.end_at, ended));
            let mut fields = public_record(drive);
            fields.insert("drive_ref".into(), json!(reference(car, &drive.id)));
            if before.is_none() {
                let mut start = fields.clone();
                for (key, value) in start.iter_mut() {
                    if !key.starts_with("start_") && key != "drive_ref" {
                        *value = Value::Null;
                    }
                }
                send("drive", "started", drive.start_at, start);
            }
            if ended && !before.is_some_and(|(_, told)| told) {
                send("drive", "ended", drive.end_at, fields);
            }
        }

        let sessions = store.list_energy_sessions(profile, vehicle, None);
        for session in sessions
            .map(|list| list.sessions)
            .unwrap_or_default()
            .iter()
            .take(20)
        {
            // A charge stays open until a sample shows the car doing something else.
            let open = session.kind == nio_core::EnergyKind::Charge
                && state["state"] == "charging"
                && session.end_at.is_none_or(|end| now - end < 30 * 60_000);
            let mut record = public_record(session);
            let changed = record.remove("updated_at");
            let digest = sha256_hex(&Value::Object(record.clone()).to_string());
            let digest = i64::from_str_radix(&digest[..15], 16).unwrap_or(0);
            let before = seen.records.insert(session.id.clone(), (digest, !open));
            record.insert("updated_at".into(), changed.unwrap_or_default());
            let event = match before {
                None if open => "started",
                None => "ended",
                Some((_, false)) if !open => "ended",
                Some((known, _)) if known != digest => "updated",
                Some(_) => continue,
            };
            let at = session.end_at.unwrap_or(session.start_at);
            let fields = json!({"session_ref": reference(car, &session.id), "session": record});
            send(
                "energy_session",
                event,
                at,
                fields.as_object().cloned().unwrap_or_default(),
            );
        }

        let updates = store.list_software_updates(profile, vehicle, Some(3));
        for update in updates.unwrap_or_default().iter().rev() {
            let ended = update.end_at.is_some();
            let before = seen.records.insert(update.id.clone(), (0, ended));
            let mut fields = public_record(update);
            fields.insert("update_ref".into(), json!(reference(car, &update.id)));
            if before.is_none() {
                let mut start = fields.clone();
                start.insert("end_at".into(), Value::Null);
                send("software_update", "started", update.start_at, start);
            }
            if let Some(end) = update
                .end_at
                .filter(|_| !before.is_some_and(|(_, told)| told))
            {
                send("software_update", "ended", end, fields);
            }
        }
        out
    }
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// The last reading of one car with what is known about it here; `None` before the first one.
pub(crate) fn car_state(
    store: &Store,
    db_dir: &Path,
    (profile, car, id): (&str, &NioCar, &str),
    fences: &[GeofenceRecord],
    now: i64,
) -> Option<Value> {
    let dir = crate::vehicle_extra::resolve_extra_data_dir(db_dir, profile, Some(&car.id));
    let vehicle = read_json(&dir.join("vehicle.json"));
    let fetch = read_json(&dir.join("last-fetch.json"));
    let charge = nio_store::EnergyListQuery {
        kind: Some(nio_core::EnergyKind::Charge),
        limit: Some(1.0),
        ..Default::default()
    };
    let states = store.list_vehicle_states(profile, &car.id, Some(1));
    let charges = store.list_energy_sessions(profile, &car.id, Some(&charge));
    let recorded = Recorded {
        state: states
            .ok()
            .and_then(|mut states| states.pop())
            .map(|last| (last.state, last.start_at)),
        charged_kwh: charges
            .ok()
            .and_then(|list| list.sessions.first()?.energy_kwh),
    };
    state_payload(id, car, &vehicle, &fetch, fences, &recorded, now)
}

/// Everything new about one car; reads files and the database, so not for an async thread.
fn collect(
    feed: &mut CarFeed,
    settings: &Settings,
    db_dir: &Path,
    profile: &str,
    car: &NioCar,
    now: i64,
) -> Vec<Message> {
    let id = vehicle_key(profile, &car.id);
    let dir = crate::vehicle_extra::resolve_extra_data_dir(db_dir, profile, Some(&car.id));
    let mut out = Vec::new();
    if feed.stamp.is_none() && feed.seen.is_none() {
        out.push(("availability".to_string(), true, json!("online")));
    }
    let stamp = std::fs::metadata(dir.join("last-fetch.json"));
    let stamp = stamp.and_then(|meta| meta.modified()).ok();
    if stamp.is_none() || stamp == feed.stamp || now - feed.published_at < settings.interval_ms {
        return out;
    }
    let Ok(store) = Store::open_data_dir(db_dir) else {
        return out;
    };
    let fences = store.list_geofences(profile, &car.id).unwrap_or_default();
    feed.stamp = stamp;
    let Some(state) = car_state(&store, db_dir, (profile, car, &id), &fences, now) else {
        return out;
    };
    feed.published_at = now;
    let mut described = discovery(settings, car, &id, &state);
    // What was described before stays, so that it can be taken back later.
    for (topic, body) in &feed.discovery {
        if !described.iter().any(|(known, _)| known == topic) {
            described.push((topic.clone(), body.clone()));
        }
    }
    if described != feed.discovery {
        // Topics outside of the car's own tree are marked by a leading slash.
        out.extend(
            described
                .iter()
                .map(|(topic, body)| (format!("/{topic}"), true, body.clone())),
        );
        feed.discovery = described;
    }
    let scope = (profile, car.id.as_str(), id.as_str());
    let events = feed.events(&store, scope, &state, &fences, now);
    out.push(("state".to_string(), true, state));
    out.extend(events);
    out
}

/// The connection to one broker.
struct Link {
    settings: Settings,
    client: AsyncClient,
    online: Arc<AtomicBool>,
    sent: AtomicU64,
    confirmed: Arc<AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl Link {
    async fn publish(&self, topic: String, retain: bool, body: &Value) {
        let bytes = match body {
            Value::Null => Vec::new(),
            Value::String(text) => text.clone().into_bytes(),
            body => body.to_string().into_bytes(),
        };
        self.publish_bytes(topic, retain, bytes).await;
    }

    async fn publish_bytes(&self, topic: String, retain: bool, bytes: Vec<u8>) {
        let sent = self.client.publish(topic, QoS::AtLeastOnce, retain, bytes);
        if sent.await.is_ok() {
            self.sent.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Hanging up while confirmations are on their way can cost the broker the last messages.
    async fn close(self) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.confirmed.load(Ordering::SeqCst) < self.sent.load(Ordering::SeqCst)
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = self.client.disconnect().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.task).await;
    }
}

fn connect(settings: Settings, data_dir: &Path) -> Link {
    // Stable, different for every installation, and says nothing about the owner.
    let own = sha256_hex(&format!("{}:{}", data_dir.display(), std::process::id()));
    let mut options = MqttOptions::new(
        format!("nio-mate-{}", &own[..12]),
        &settings.host,
        settings.port,
    );
    options.set_keep_alive(Duration::from_secs(30));
    options.set_max_packet_size(256 * 1024, 256 * 1024);
    if !settings.username.is_empty() {
        options.set_credentials(&settings.username, &settings.password);
    }
    let gone = LastWill::new(settings.service_topic(), "offline", QoS::AtLeastOnce, true);
    options.set_last_will(gone);
    if settings.tls {
        options.set_transport(Transport::Tls(TlsConfiguration::default()));
    }
    let (client, mut events) = AsyncClient::new(options, 200);
    let online = Arc::new(AtomicBool::new(false));
    let confirmed = Arc::new(AtomicU64::new(0));
    let (up, count) = (online.clone(), confirmed.clone());
    let task = tokio::spawn(async move {
        let mut warned = false;
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => up.store(true, Ordering::SeqCst),
                Ok(Event::Incoming(Packet::PubAck(_))) => {
                    count.fetch_add(1, Ordering::SeqCst);
                }
                Ok(Event::Outgoing(rumqttc::Outgoing::Disconnect)) => return,
                Ok(_) => {}
                Err(err) => {
                    up.store(false, Ordering::SeqCst);
                    if !warned {
                        eprintln!("[mqtt] 连接中断，稍后重试: {err}");
                        warned = true;
                    }
                    tokio::time::sleep(Duration::from_secs(15)).await;
                }
            }
        }
    });
    Link {
        settings,
        client,
        online,
        sent: AtomicU64::new(0),
        confirmed,
        task,
    }
}

/// The picture of a car when the broker has another one or none: its own, or that of its model.
async fn new_picture(
    feed: &CarFeed,
    dir: &Path,
    car: &NioCar,
    web_dir: &Path,
) -> Option<(String, Vec<u8>)> {
    if let Some(source) = &car.image {
        let version = nio_auth::image_version(source);
        if feed.picture.as_ref() == Some(&version) {
            return None;
        }
        match crate::car_images::picture(dir, source, false).await {
            Ok(bytes) => return Some((version, bytes)),
            Err(error) => eprintln!("[mqtt] 车辆图片读取失败: {error}"),
        }
    }
    // One that is there stays, also when its own picture could not be loaded this time.
    if feed.picture.is_some() {
        return None;
    }
    let file = format!("{}.webp", nio_api::model_picture(web_dir, car)?);
    let bytes = std::fs::read(web_dir.join("cars").join(&file));
    Some((file, bytes.ok()?))
}

/// Runs until aborted. Reads the settings again all the time, so changes apply at once.
pub async fn run(state: Arc<AppState>, data_dir: PathBuf) {
    let db_dir = data_dir.join("data");
    let mut link: Option<Link> = None;
    let mut feeds: BTreeMap<String, CarFeed> = BTreeMap::new();
    loop {
        tokio::time::sleep(TICK).await;
        let account = {
            let core = state.core.lock().unwrap();
            let active = core.session.has_active_account();
            active.then(|| core.session.cars_read())
        };
        let settings = account.as_ref().and_then(|_| {
            let file = crate::accounts::settings_file(&data_dir);
            let saved = parse_env_file(&env_text(&file));
            Settings::from_lookup(|key| {
                let value = saved.get(key).and_then(Value::as_str).map(str::to_string);
                value.or_else(|| std::env::var(key).ok())
            })
        });
        if link.as_ref().map(|link| &link.settings) != settings.as_ref() {
            if let Some(old) = link.take() {
                // Switched off or changed: take back what the broker keeps for new listeners.
                for (id, feed) in &feeds {
                    for (topic, _) in &feed.discovery {
                        old.publish(topic.clone(), true, &Value::Null).await;
                    }
                    if feed.picture.is_some() {
                        let topic = old.settings.car_topic(id, PICTURE);
                        old.publish(topic, true, &Value::Null).await;
                    }
                    let topic = old.settings.car_topic(id, "availability");
                    old.publish(topic, true, &json!("offline")).await;
                }
                let topic = old.settings.service_topic();
                old.publish(topic, true, &json!("offline")).await;
                old.close().await;
            }
            feeds.clear();
            link = settings.map(|settings| connect(settings, &data_dir));
            continue;
        }
        let (Some(link), Some(cars)) = (&link, account) else {
            continue;
        };
        let settings = &link.settings;
        if !link.online.load(Ordering::SeqCst) {
            // The broker may have forgotten everything by the time it is back.
            feeds.clear();
            continue;
        }
        if feeds.is_empty() {
            link.publish(settings.service_topic(), true, &json!("online"))
                .await;
        }
        let gone = feeds.keys().filter(|id| {
            let id = id.as_str();
            !cars
                .iter()
                .any(|(profile, car)| vehicle_key(profile, &car.id) == id)
        });
        for id in gone.cloned().collect::<Vec<_>>() {
            let feed = feeds.remove(&id).unwrap_or_default();
            for (topic, _) in feed.discovery {
                link.publish(topic, true, &Value::Null).await;
            }
            if feed.picture.is_some() {
                let topic = settings.car_topic(&id, PICTURE);
                link.publish(topic, true, &Value::Null).await;
            }
            let topic = settings.car_topic(&id, "availability");
            link.publish(topic, true, &json!("offline")).await;
        }
        for (profile, car) in cars {
            let id = vehicle_key(&profile, &car.id);
            let mut feed = feeds.remove(&id).unwrap_or_default();
            let (settings_, db, profile_) = (settings.clone(), db_dir.clone(), profile);
            let now = crate::persist::current_timestamp();
            let dir = crate::vehicle_extra::resolve_extra_data_dir(&db, &profile_, Some(&car.id));
            let read = tokio::task::spawn_blocking(move || {
                let messages = collect(&mut feed, &settings_, &db, &profile_, &car, now);
                (feed, car, messages)
            });
            let Ok((mut feed, car, messages)) = read.await else {
                continue;
            };
            // With a new reading only, so that a picture that fails to load is not asked for all
            // the time.
            let told = messages.iter().any(|(leaf, ..)| leaf == "state");
            if let Some((shown, bytes)) = match told {
                true => new_picture(&feed, &dir, &car, &state.web_dir).await,
                false => None,
            } {
                let topic = settings.car_topic(&id, PICTURE);
                link.publish_bytes(topic, true, bytes).await;
                feed.picture = Some(shown);
            }
            for (leaf, retain, body) in messages {
                let topic = match leaf.strip_prefix('/') {
                    Some(topic) => topic.to_string(),
                    None => settings.car_topic(&id, &leaf),
                };
                link.publish(topic, retain, &body).await;
            }
            feeds.insert(id, feed);
        }
    }
}
