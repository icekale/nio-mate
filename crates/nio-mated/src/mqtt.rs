//! Publishes every car to an MQTT broker, for Home Assistant and similar tools.
//! Topics and payloads: `docs/contracts/mqtt.md`.

use crate::workspace::parse_env_file;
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

/// The state payload of one car, or `None` without a usable sample.
pub fn state_payload(
    car: &str,
    vehicle: &Value,
    fetch: &Value,
    fences: &[GeofenceRecord],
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
    let sampled = flag("/position_status/sample_time").filter(|at| *at > 0.0);
    let position_at = sampled.map(|at| if at < 1e11 { at * 1000.0 } else { at } as i64);
    let version = |path: &str| at(path).and_then(Value::as_str).filter(|v| !v.is_empty());
    let fence = match_geofence(fences, Some(snapshot.lat), Some(snapshot.lng)).filter(|_| gps);
    Some(json!({
        "schema_version": 1,
        "car_id": car,
        "published_at": now,
        "sampled_at": snapshot.ts,
        "fetch": {"ok": fetch["ok"], "at": fetch["at"], "error": fetch["error"]},
        "state": state_of_position(&position),
        "soc": number(at("/soc_status/soc")),
        "range_km": number(at("/soc_status/remaining_range")),
        "actual_range_km": number(at("/soc_status/remaining_actual_range")),
        "mileage_km": number(at("/exterior_status/mileage")),
        "vehicle_state": whole(at("/exterior_status/vehicle_state")),
        "charge_state": whole(at("/soc_status/charge_state")),
        "charging_power_w": number(at("/soc_status/charging_power")),
        "inside_temp_c": number(at("/hvac_status/temperature")),
        "outside_temp_c": number(at("/hvac_status/outside_temperature")),
        "climate_on": at("/hvac_status/air_conditioner_on").and_then(Value::as_bool),
        "locked": match flag("/door_status/vehicle_lock_status") {
            Some(1.0) => Some(true),
            Some(0.0) => Some(false),
            _ => None,
        },
        "open_doors": open_doors,
        "latitude": place(snapshot.lat),
        "longitude": place(snapshot.lng),
        "position_at": position_at,
        "software_version": version("/fota_status/current_version"),
        "fota": {
            "status": whole(at("/fota_status/fota_status")),
            "last_version": version("/fota_status/last_version"),
            "download_percent": number(at("/fota_status/download_percent")),
        },
        "geofence": fence.map(|fence| json!({"id": fence.id, "name": fence.name})),
    }))
}

/// Home Assistant's description of each reading: topic and payload.
pub fn discovery(
    settings: &Settings,
    car: &NioCar,
    id: &str,
    version: &Value,
) -> Vec<(String, Value)> {
    if settings.discovery.is_empty() {
        return Vec::new();
    }
    let onoff = |test: &str, off: &str| format!("{{{{ 'ON' if {test} else {off} }}}}");
    let number = |name: &str| format!("{{{{ value_json.{name} }}}}");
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
    ];
    let switches = [
        // Home Assistant reads ON of this class as "unlocked".
        ("locked", "车门锁", "lock", onoff("value_json.locked == false", "('OFF' if value_json.locked == true else none)")),
        ("charging", "充电中", "battery_charging", onoff("value_json.state == 'charging'", "'OFF'")),
        ("doors_open", "门盖未关", "door", "{{ none if value_json.open_doors is none else ('ON' if value_json.open_doors > 0 else 'OFF') }}".to_string()),
    ];
    let mut device = json!({
        "identifiers": [format!("nio_mate_{id}")],
        "name": if car.name.is_empty() { format!("NIO Mate {}", &id[..6]) } else { car.name.clone() },
        "manufacturer": "NIO",
    });
    if let Some(model) = &car.model {
        device["model"] = json!(model);
    }
    if !version.is_null() {
        device["sw_version"] = version.clone();
    }
    let entity = |component: &str, slug: &str, name: &str, template: String, extra: Value| {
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
        let options = (slug == "state").then(|| json!(["driving", "charging", "parked", "swap"]));
        let extra = json!({
            "device_class": class, "unit_of_measurement": unit, "state_class": kind, "options": options,
        });
        out.push(entity("sensor", slug, name, template, extra));
    }
    for (slug, name, class, template) in switches {
        let extra = json!({"device_class": class, "payload_on": "ON", "payload_off": "OFF"});
        out.push(entity("binary_sensor", slug, name, template, extra));
    }
    out
}

/// What the broker was last told about one car.
#[derive(Default)]
struct CarFeed {
    stamp: Option<std::time::SystemTime>,
    published_at: i64,
    discovery: Vec<(String, Value)>,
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
    let vehicle = read_json(&dir.join("vehicle.json"));
    let fetch = read_json(&dir.join("last-fetch.json"));
    feed.stamp = stamp;
    let Some(state) = state_payload(&id, &vehicle, &fetch, &fences, now) else {
        return out;
    };
    feed.published_at = now;
    let described = discovery(settings, car, &id, &state["software_version"]);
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
            let account = core.session.account().filter(|_| active);
            account.map(|account| (account.login.profile.clone(), account.login.cars.clone()))
        };
        let settings = account.as_ref().and_then(|(profile, _)| {
            let fixed = std::env::var("NIO_ENV_FILE")
                .ok()
                .filter(|file| !file.trim().is_empty());
            let file = fixed.map(PathBuf::from);
            let file =
                file.unwrap_or_else(|| data_dir.join("profiles").join(profile).join("config.env"));
            let saved = parse_env_file(&std::fs::read_to_string(file).unwrap_or_default());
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
        let (Some(link), Some((profile, cars))) = (&link, account) else {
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
            !cars.iter().any(|car| vehicle_key(&profile, &car.id) == id)
        });
        for id in gone.cloned().collect::<Vec<_>>() {
            for (topic, _) in feeds
                .remove(&id)
                .map(|feed| feed.discovery)
                .unwrap_or_default()
            {
                link.publish(topic, true, &Value::Null).await;
            }
            let topic = settings.car_topic(&id, "availability");
            link.publish(topic, true, &json!("offline")).await;
        }
        for car in cars {
            let id = vehicle_key(&profile, &car.id);
            let mut feed = feeds.remove(&id).unwrap_or_default();
            let (settings_, db, profile_) = (settings.clone(), db_dir.clone(), profile.clone());
            let now = crate::persist::current_timestamp();
            let read = tokio::task::spawn_blocking(move || {
                let messages = collect(&mut feed, &settings_, &db, &profile_, &car, now);
                (feed, messages)
            });
            let Ok((feed, messages)) = read.await else {
                continue;
            };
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
