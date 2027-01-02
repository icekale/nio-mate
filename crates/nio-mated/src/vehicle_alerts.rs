use crate::alert_rules::AlertRules;
use crate::push::Channel;
use nio_auth::Level;
use nio_core::DAY_MS;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Vehicle alert rules ported from `scripts/vehicle-alerts.ts`: low SOC, unlocked,
/// charge complete, tyre pressure / temperature, plus what guard mode and the car itself report.
#[derive(Debug, Clone)]
pub struct AlertConfig {
    pub low_soc: f64,
    pub tyre_min_bar: f64,
    pub tyre_max_bar: f64,
    pub tyre_max_temp: f64,
    pub cooldown_ms: i64,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            low_soc: 20.0,
            tyre_min_bar: 2.2,
            tyre_max_bar: 3.4,
            tyre_max_temp: 75.0,
            cooldown_ms: 6 * 60 * 60 * 1000,
        }
    }
}

impl AlertConfig {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F: Fn(&str) -> Option<String>>(get: F) -> Self {
        let defaults = Self::default();
        let parse = |key: &str, fallback: f64| -> f64 {
            let raw = get(key).unwrap_or_default();
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return fallback;
            }
            trimmed
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(fallback)
        };
        let low_soc = parse("NIO_ALERT_LOW_SOC", defaults.low_soc);
        let cooldown_min = parse(
            "NIO_ALERT_COOLDOWN_MIN",
            defaults.cooldown_ms as f64 / 60_000.0,
        );
        Self {
            low_soc: if low_soc >= 0.0 {
                low_soc
            } else {
                defaults.low_soc
            },
            cooldown_ms: if cooldown_min > 0.0 {
                (cooldown_min * 60_000.0) as i64
            } else {
                defaults.cooldown_ms
            },
            ..defaults
        }
    }
}

/// Minimal `config.env` parser (KEY=VALUE, optional quotes) for alert/webhook settings.
pub fn read_env_file(path: &Path) -> BTreeMap<String, String> {
    crate::workspace::parse_env_file(&crate::workspace::env_text(path))
        .into_iter()
        .filter_map(|(key, value)| Some((key, value.as_str()?.to_string())))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleAlert {
    pub key: &'static str,
    pub title: &'static str,
    pub body: String,
    /// `None` means notify once when the condition first appears.
    pub cooldown_ms: Option<i64>,
    /// Sent again as soon as one of these is new, whatever the cooldown.
    pub parts: Vec<String>,
}

/// The warnings the car shows right now, worded by NIO.
pub fn car_warnings(payload: &Value) -> Vec<String> {
    let entries = payload.pointer("/data/alarm").and_then(Value::as_array);
    let mut texts: Vec<String> = Vec::new();
    for entry in entries.into_iter().flatten() {
        let text = ["app_display", "description"]
            .iter()
            .filter_map(|key| entry["wti_info"][key].as_str())
            .map(str::trim)
            .find(|text| !text.is_empty());
        if let Some(text) = text.filter(|text| !texts.iter().any(|known| known == text)) {
            texts.push(text.to_string());
        }
    }
    texts
}

const DOOR_AJAR_KEYS: [&str; 7] = [
    "door_ajar_front_left_status",
    "door_ajar_front_right_status",
    "door_ajar_rear_left_status",
    "door_ajar_rear_right_status",
    "engine_hood_ajar_status",
    "tailgate_ajar_status",
    "second_charge_port_ajar_status",
];

const TYRE_CORNERS: [(&str, &str); 4] = [
    ("front_left", "左前"),
    ("front_right", "右前"),
    ("rear_left", "左后"),
    ("rear_right", "右后"),
];

fn block<'a>(value: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    value.get(key).and_then(Value::as_object)
}

fn num(map: Option<&Map<String, Value>>, key: &str) -> Option<f64> {
    map?.get(key)?.as_f64().filter(|v| v.is_finite())
}

pub fn status_from_payload(payload: &Value) -> Option<&Value> {
    block(payload, "data")
        .and_then(|data| data.get("status"))
        .filter(|v| v.is_object())
}

fn js_num(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn fmt_soc(soc: f64) -> String {
    if soc.fract() == 0.0 {
        format!("{}", soc as i64)
    } else {
        format!("{soc:.1}")
    }
}

pub fn collect_vehicle_alerts(status: &Value, config: &AlertConfig) -> Vec<VehicleAlert> {
    let mut alerts = Vec::new();
    let Some(status) = status.as_object() else {
        return alerts;
    };
    let soc_block = status.get("soc_status").and_then(Value::as_object);
    let exterior = status.get("exterior_status").and_then(Value::as_object);
    let door = status.get("door_status").and_then(Value::as_object);
    let tyre = status.get("tyre_status").and_then(Value::as_object);

    let soc = num(soc_block, "soc");
    let charge_state = num(soc_block, "charge_state");
    let vehicle_state = num(exterior, "vehicle_state");
    let locked = num(door, "vehicle_lock_status");

    // Low battery: skip while charging.
    if let Some(soc) = soc {
        if config.low_soc > 0.0 && soc <= config.low_soc && charge_state != Some(1.0) {
            let range = num(soc_block, "remaining_actual_range")
                .or_else(|| num(soc_block, "remaining_range"));
            let mut body = format!("当前电量 {}%", fmt_soc(soc));
            if let Some(range) = range {
                body.push_str(&format!("，实际续航 {} km", js_num(range)));
            }
            alerts.push(VehicleAlert {
                key: "low_battery",
                title: "车辆电量偏低",
                body,
                cooldown_ms: Some(config.cooldown_ms),
                parts: Vec::new(),
            });
        }
    }

    // Unlocked: parked / charging, unlocked, and all doors closed.
    if locked == Some(0.0) && matches!(vehicle_state, Some(2.0) | Some(3.0)) {
        let any_open = DOOR_AJAR_KEYS
            .iter()
            .any(|key| matches!(num(door, key), Some(v) if v != 1.0));
        if !any_open {
            alerts.push(VehicleAlert {
                key: "unlocked",
                title: "车辆未上锁",
                body: "车辆已驻车但尚未上锁，请确认后锁车".to_string(),
                cooldown_ms: Some(config.cooldown_ms),
                parts: Vec::new(),
            });
        }
    }

    // Charge complete: once when entering the state.
    if charge_state == Some(2.0) {
        let body = match soc {
            Some(soc) => format!("电量已充至 {}%", fmt_soc(soc)),
            None => "车辆充电已完成".to_string(),
        };
        alerts.push(VehicleAlert {
            key: "charge_complete",
            title: "充电完成",
            body,
            cooldown_ms: None,
            parts: Vec::new(),
        });
    }

    // Tyre pressure / temperature.
    if let Some(tyre) = tyre {
        let mut issues: Vec<String> = Vec::new();
        for (corner, label) in TYRE_CORNERS {
            let press = num(Some(tyre), &format!("{corner}_wheel_press_bar"));
            let temp = num(Some(tyre), &format!("{corner}_wheel_temp"));
            if let Some(press) = press {
                if press > 0.0 && (press < config.tyre_min_bar || press > config.tyre_max_bar) {
                    issues.push(format!("{label} {press:.1} bar"));
                }
            }
            if let Some(temp) = temp {
                if temp > config.tyre_max_temp {
                    issues.push(format!("{label} {}°C", (temp + 0.5).floor() as i64));
                }
            }
        }
        if !issues.is_empty() {
            alerts.push(VehicleAlert {
                key: "tyre",
                title: "胎压异常",
                body: format!(
                    "{}（正常 {}–{} bar，胎温 ≤ {}°C）",
                    issues.join("，"),
                    js_num(config.tyre_min_bar),
                    js_num(config.tyre_max_bar),
                    js_num(config.tyre_max_temp)
                ),
                cooldown_ms: Some(config.cooldown_ms),
                parts: Vec::new(),
            });
        }
    }

    // Guard mode only tells how often it was set off since it was switched on.
    let offcar = status.get("offcar_mode_status").and_then(Value::as_object);
    let guarding = num(offcar, "defender_mode").is_some_and(|mode| mode >= 2.0);
    let count = num(offcar, "defender_mode_warn_count").unwrap_or(0.0) as i64;
    if guarding && count > 0 {
        alerts.push(VehicleAlert {
            key: "guard",
            title: "守卫模式告警",
            body: format!("这次开启后已告警 {count} 次，录像请在蔚来 APP 查看"),
            cooldown_ms: None,
            parts: (1..=count.min(MAX_GUARD_PARTS))
                .map(|n| n.to_string())
                .collect(),
        });
    }

    alerts
}

const MAX_GUARD_PARTS: i64 = 200;
/// Just parked is not forgotten: the car has to stay unlocked for this long.
const UNLOCKED_WAIT_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Default)]
struct AlertState {
    active: BTreeMap<String, bool>,
    notified_at: BTreeMap<String, i64>,
    parts: BTreeMap<String, Vec<String>>,
    /// When something was first read that is told only once it has lasted for a while.
    since: BTreeMap<String, i64>,
}

impl AlertState {
    fn to_json(&self) -> Value {
        let mut value = json!({ "active": self.active, "notifiedAt": self.notified_at });
        if !self.parts.is_empty() {
            value["parts"] = json!(self.parts);
        }
        if !self.since.is_empty() {
            value["since"] = json!(self.since);
        }
        value
    }
}

fn read_state(file: &Path) -> AlertState {
    let Ok(text) = std::fs::read_to_string(file) else {
        return AlertState::default();
    };
    let Ok(raw) = serde_json::from_str::<Value>(&text) else {
        return AlertState::default();
    };
    let mut state = AlertState::default();
    if let Some(active) = raw.get("active").and_then(Value::as_object) {
        for (key, value) in active {
            if let Some(flag) = value.as_bool() {
                state.active.insert(key.clone(), flag);
            }
        }
    }
    if let Some(notified) = raw.get("notifiedAt").and_then(Value::as_object) {
        for (key, value) in notified {
            if let Some(at) = value.as_i64() {
                state.notified_at.insert(key.clone(), at);
            }
        }
    }
    state.parts = serde_json::from_value(raw["parts"].clone()).unwrap_or_default();
    state.since = serde_json::from_value(raw["since"].clone()).unwrap_or_default();
    state
}

#[derive(Debug, Clone, Default)]
pub struct DispatchOptions {
    pub desktop_notify_file: Option<PathBuf>,
    pub push: Vec<Channel>,
    /// Named in the title when the account has several cars.
    pub car: Option<String>,
    /// `vehicle_key` of the car, for the visitors who may see it.
    pub key: Option<String>,
    pub rules: AlertRules,
}

impl DispatchOptions {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F: Fn(&str) -> Option<String>>(get: F) -> Self {
        let desktop = std::env::var("NIO_DESKTOP_NOTIFY_FILE")
            .ok()
            .or_else(|| get("NIO_DESKTOP_NOTIFY_FILE"))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Self {
            desktop_notify_file: desktop.map(PathBuf::from),
            push: crate::push::channels(&get),
            car: None,
            key: None,
            rules: AlertRules::from_lookup(get),
        }
    }
}

/// Evaluates alerts for one vehicle payload, persists cooldown state to
/// `<data_dir>/vehicle-alerts.json` and dispatches due alerts. Never fails the caller.
pub fn evaluate_and_dispatch(
    data_dir: &Path,
    payload: &Value,
    now: i64,
    config: &AlertConfig,
    options: &DispatchOptions,
) -> Vec<VehicleAlert> {
    // Nothing is evaluated in the quiet hours, so whatever is still true afterwards is reported.
    if options.rules.quiet_ms(now) > 0 {
        return Vec::new();
    }
    let file = data_dir.join("vehicle-alerts.json");
    let prev = read_state(&file);
    let mut candidates = status_from_payload(payload)
        .map(|status| collect_vehicle_alerts(status, config))
        .unwrap_or_default();
    let warnings = car_warnings(payload);
    if !warnings.is_empty() {
        candidates.push(VehicleAlert {
            key: "warning",
            title: "车辆报警",
            body: warnings.join("；"),
            cooldown_ms: Some(DAY_MS),
            parts: warnings,
        });
    }
    candidates.retain(|alert| options.rules.wants(alert.key));
    let mut next = AlertState::default();
    // By the time of reading: a sleeping car keeps sending the same old sample.
    candidates.retain(|alert| {
        let key = alert.key;
        if key != "unlocked" || prev.active.get(key) == Some(&true) {
            return true;
        }
        let since = prev.since.get(key).copied().filter(|at| *at <= now);
        let since = since.unwrap_or(now);
        let lasted = now - since >= UNLOCKED_WAIT_MS;
        if !lasted {
            next.since.insert(key.to_string(), since);
        }
        lasted
    });
    let active_keys: std::collections::BTreeSet<&str> =
        candidates.iter().map(|alert| alert.key).collect();

    // Warnings that could not be read this time are not gone.
    if payload.pointer("/data/alarm").is_none() {
        let key = "warning";
        next.active
            .extend(prev.active.get(key).map(|on| (key.to_string(), *on)));
        next.notified_at
            .extend(prev.notified_at.get(key).map(|at| (key.to_string(), *at)));
        next.parts.extend(
            prev.parts
                .get(key)
                .map(|parts| (key.to_string(), parts.clone())),
        );
    }
    for (key, at) in &prev.notified_at {
        if active_keys.contains(key.as_str()) {
            next.notified_at.insert(key.clone(), *at);
        }
    }
    let mut due = Vec::new();
    for alert in candidates {
        let was_active = prev.active.get(alert.key) == Some(&true);
        let last = prev.notified_at.get(alert.key).copied().unwrap_or(0);
        let repeat = alert
            .cooldown_ms
            .is_some_and(|cooldown| now - last >= cooldown);
        let known = prev.parts.get(alert.key);
        let grown = alert
            .parts
            .iter()
            .any(|part| known.is_none_or(|known| !known.contains(part)));
        next.active.insert(alert.key.to_string(), true);
        if !alert.parts.is_empty() {
            next.parts
                .insert(alert.key.to_string(), alert.parts.clone());
        }
        if !was_active || repeat || grown {
            next.notified_at.insert(alert.key.to_string(), now);
            due.push(alert);
        }
    }

    if next.active != prev.active
        || next.notified_at != prev.notified_at
        || next.parts != prev.parts
        || next.since != prev.since
    {
        if let Ok(bytes) = serde_json::to_vec(&next.to_json()) {
            if let Err(err) = nio_auth::write_private_atomic(&file, &bytes) {
                eprintln!("[vehicle-alerts] 写入提醒状态失败: {err}");
            }
        }
    }

    for alert in &due {
        let about = (alert.title, alert.body.as_str(), Level::Status);
        dispatch(data_dir, about, now, options);
    }
    due
}

/// Sends one alert as a desktop notification and to the push channels, and notes it in the fetch log.
/// The level is the one a visitor needs to read it.
pub(crate) fn dispatch(
    data_dir: &Path,
    (title, body, level): (&str, &str, Level),
    now: i64,
    options: &DispatchOptions,
) {
    let shown = match &options.car {
        Some(car) => format!("{car} · {title}"),
        None => title.to_string(),
    };
    if let Some(queue) = options.desktop_notify_file.as_ref() {
        let about = About {
            cars: options.key.clone().into_iter().collect(),
            level,
        };
        let (shown, body) = (options.rules.say(&shown), options.rules.say(body));
        enqueue_desktop_notification(queue, &shown, &body, "vehicle", Some(about), now);
    }
    let message = (shown.as_str(), body, "vehicle");
    crate::push::post(
        &options.push,
        &options.rules,
        Some(data_dir),
        message,
        now,
        || (),
    );
    crate::fetch_log::append(
        data_dir,
        "vehicle",
        "info",
        &format!("提醒 · {title}：{body}"),
        None,
    );
}

const MAX_DESKTOP_ITEMS: usize = 50;

/// Which cars an alert is about (their `vehicle_key`), and the level a visitor needs to read it.
pub(crate) struct About {
    pub cars: Vec<String>,
    pub level: Level,
}

/// Only this process writes the queue. A lock file would stay behind when the app is killed.
static QUEUE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Takes the notices about these cars (their `vehicle_key`) and no others out of the queue.
pub(crate) fn forget_notices(file: &Path, cars: &[String]) -> Result<(), String> {
    let _turn = QUEUE.lock().unwrap_or_else(|err| err.into_inner());
    let queue = std::fs::read(file).ok();
    let Some(mut queue) = queue.and_then(|text| serde_json::from_slice::<Vec<Value>>(&text).ok())
    else {
        return Ok(());
    };
    let before = queue.len();
    queue.retain(|item| {
        let mut about = item["cars"].as_array().into_iter().flatten().peekable();
        let other = |car: &Value| !cars.iter().any(|gone| car == gone);
        about.peek().is_none() || about.any(other)
    });
    if queue.len() == before {
        return Ok(());
    }
    let bytes = serde_json::to_vec(&queue).unwrap_or_default();
    nio_auth::write_private_atomic(file, &bytes).map_err(|err| err.to_string())
}

pub(crate) fn enqueue_desktop_notification(
    file: &Path,
    title: &str,
    body: &str,
    tag: &str,
    about: Option<About>,
    now: i64,
) -> Option<i64> {
    let _turn = QUEUE.lock().unwrap_or_else(|err| err.into_inner());
    let mut queue: Vec<Value> = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|item| {
            item.get("id").and_then(Value::as_f64).is_some()
                && item.get("title").and_then(Value::as_str).is_some()
        })
        .collect();
    let next_id = queue
        .iter()
        .filter_map(|item| item.get("id").and_then(Value::as_i64))
        .max()
        .unwrap_or(0)
        + 1;
    let mut item = json!({
        "id": next_id,
        "title": title,
        "body": body,
        "tag": tag,
        "at": now,
    });
    if let Some(about) = about {
        item["cars"] = json!(about.cars);
        item["level"] = json!(about.level);
    }
    queue.push(item);
    if queue.len() > MAX_DESKTOP_ITEMS {
        let drop = queue.len() - MAX_DESKTOP_ITEMS;
        queue.drain(0..drop);
    }
    let bytes = serde_json::to_vec(&queue).ok()?;
    match nio_auth::write_private_atomic(file, &bytes) {
        Ok(()) => Some(next_id),
        Err(err) => {
            eprintln!("[desktop-notify] 写入提醒队列失败: {err}");
            None
        }
    }
}

/// Webhook payload matching `notificationPayload` in `scripts/notify.ts`.
pub fn notification_payload(url: &str, title: &str, body: &str, tag: &str, now: i64) -> Value {
    let text = if body.is_empty() {
        title.to_string()
    } else {
        format!("{title}\n{body}")
    };
    let lower = url.to_ascii_lowercase();
    if lower.contains("open.feishu.cn") || lower.contains("open.larksuite.cn") {
        return json!({ "msg_type": "text", "content": { "text": text } });
    }
    if lower.contains("qyapi.weixin.qq.com") || lower.contains("oapi.dingtalk.com") {
        return json!({ "msgtype": "text", "text": { "content": text } });
    }
    json!({ "title": title, "body": body, "text": text, "tag": tag, "at": now })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nio-alerts-{tag}-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn payload_with(soc: f64, charge: f64, vehicle_state: f64, locked: f64) -> Value {
        json!({
            "data": { "status": {
                "soc_status": {"soc": soc, "remaining_actual_range": 55.0, "charge_state": charge},
                "exterior_status": {"vehicle_state": vehicle_state},
                "door_status": {
                    "vehicle_lock_status": locked,
                    "door_ajar_front_left_status": 1,
                    "engine_hood_ajar_status": 1,
                    "tailgate_ajar_status": 1,
                },
                "tyre_status": {
                    "front_left_wheel_press_bar": 2.5,
                    "front_right_wheel_press_bar": 2.5,
                    "rear_left_wheel_press_bar": 2.5,
                    "rear_right_wheel_press_bar": 2.5,
                    "front_left_wheel_temp": 40.0
                }
            }}
        })
    }

    #[test]
    fn config_reads_env_with_node_defaults() {
        let defaults = AlertConfig::from_lookup(|_| None);
        assert_eq!(defaults.low_soc, 20.0);
        assert_eq!(defaults.cooldown_ms, 21_600_000);
        let custom = AlertConfig::from_lookup(|k| match k {
            "NIO_ALERT_LOW_SOC" => Some("15".into()),
            "NIO_ALERT_COOLDOWN_MIN" => Some("30".into()),
            _ => None,
        });
        assert_eq!(custom.low_soc, 15.0);
        assert_eq!(custom.cooldown_ms, 1_800_000);
        let invalid = AlertConfig::from_lookup(|k| match k {
            "NIO_ALERT_LOW_SOC" => Some("-3".into()),
            "NIO_ALERT_COOLDOWN_MIN" => Some("0".into()),
            _ => None,
        });
        assert_eq!(invalid.low_soc, 20.0);
        assert_eq!(invalid.cooldown_ms, 21_600_000);
    }

    #[test]
    fn rule_low_soc_unlocked_charge_complete_and_tyre() {
        let config = AlertConfig::default();

        let low = collect_vehicle_alerts(
            payload_with(12.5, 0.0, 0.0, 1.0)
                .get("data")
                .unwrap()
                .get("status")
                .unwrap(),
            &config,
        );
        assert_eq!(low.len(), 1);
        assert_eq!(low[0].key, "low_battery");
        assert_eq!(low[0].body, "当前电量 12.5%，实际续航 55 km");

        // Charging suppresses low battery.
        let charging = collect_vehicle_alerts(
            payload_with(12.5, 1.0, 0.0, 1.0)
                .get("data")
                .unwrap()
                .get("status")
                .unwrap(),
            &config,
        );
        assert!(charging.is_empty());

        // Unlocked while parked, all doors closed.
        let unlocked = collect_vehicle_alerts(
            payload_with(80.0, 0.0, 2.0, 0.0)
                .get("data")
                .unwrap()
                .get("status")
                .unwrap(),
            &config,
        );
        assert_eq!(
            unlocked.iter().map(|a| a.key).collect::<Vec<_>>(),
            vec!["unlocked"]
        );

        // Door ajar (status != 1) suppresses unlocked alert.
        let mut open = payload_with(80.0, 0.0, 2.0, 0.0);
        open["data"]["status"]["door_status"]["door_ajar_front_left_status"] = json!(0);
        let open_alerts =
            collect_vehicle_alerts(open.get("data").unwrap().get("status").unwrap(), &config);
        assert!(open_alerts.is_empty());

        // Charge complete is one-shot.
        let done = collect_vehicle_alerts(
            payload_with(100.0, 2.0, 0.0, 1.0)
                .get("data")
                .unwrap()
                .get("status")
                .unwrap(),
            &config,
        );
        assert_eq!(done[0].key, "charge_complete");
        assert_eq!(done[0].body, "电量已充至 100%");
        assert_eq!(done[0].cooldown_ms, None);

        // Tyre pressure + temperature.
        let mut tyre = payload_with(80.0, 0.0, 0.0, 1.0);
        tyre["data"]["status"]["tyre_status"]["front_left_wheel_press_bar"] = json!(1.9);
        tyre["data"]["status"]["tyre_status"]["rear_right_wheel_temp"] = json!(82.4);
        let tyre_alerts =
            collect_vehicle_alerts(tyre.get("data").unwrap().get("status").unwrap(), &config);
        assert_eq!(tyre_alerts.len(), 1);
        assert_eq!(tyre_alerts[0].key, "tyre");
        assert_eq!(
            tyre_alerts[0].body,
            "左前 1.9 bar，右后 82°C（正常 2.2–3.4 bar，胎温 ≤ 75°C）"
        );
    }

    #[test]
    fn cooldown_state_dedupes_repeats_and_cleans_inactive_entries() {
        let dir = temp_dir("cooldown");
        let config = AlertConfig::default();
        let options = DispatchOptions::default();
        let low = payload_with(10.0, 0.0, 0.0, 1.0);
        let normal = payload_with(80.0, 0.0, 0.0, 1.0);

        let first = evaluate_and_dispatch(&dir, &low, 1_000, &config, &options);
        assert_eq!(first.len(), 1);
        let state: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("vehicle-alerts.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(state["active"]["low_battery"], true);
        assert_eq!(state["notifiedAt"]["low_battery"], 1_000);

        // Still active within cooldown: no duplicate.
        assert!(evaluate_and_dispatch(&dir, &low, 2_000, &config, &options).is_empty());
        // Still active after cooldown: repeats.
        let again =
            evaluate_and_dispatch(&dir, &low, 1_000 + config.cooldown_ms, &config, &options);
        assert_eq!(again.len(), 1);

        // Charge complete notifies once regardless of cooldown.
        let done = payload_with(100.0, 2.0, 0.0, 1.0);
        assert_eq!(
            evaluate_and_dispatch(&dir, &done, 5_000, &config, &options).len(),
            1
        );
        assert!(evaluate_and_dispatch(
            &dir,
            &done,
            5_000 + 10 * config.cooldown_ms,
            &config,
            &options
        )
        .is_empty());

        // Condition clears: active entry removed and notifiedAt cleaned.
        evaluate_and_dispatch(&dir, &normal, 6_000, &config, &options);
        let state: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("vehicle-alerts.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(state, json!({"active": {}, "notifiedAt": {}}));

        // Re-activation notifies immediately.
        assert_eq!(
            evaluate_and_dispatch(&dir, &low, 7_000, &config, &options).len(),
            1
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn desktop_queue_appends_with_incrementing_ids_and_cap() {
        let dir = temp_dir("desktop");
        let queue = dir.join("desktop-notifications.json");
        std::fs::write(
            &queue,
            r#"[{"id":4,"title":"old","body":"","tag":"stock","at":1}]"#,
        )
        .unwrap();
        let options = DispatchOptions {
            desktop_notify_file: Some(queue.clone()),
            ..Default::default()
        };
        let config = AlertConfig::default();
        let low = payload_with(10.0, 0.0, 0.0, 1.0);
        evaluate_and_dispatch(&dir, &low, 9_000, &config, &options);
        let items: Value = serde_json::from_str(&std::fs::read_to_string(&queue).unwrap()).unwrap();
        let items = items.as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["id"], 5);
        assert_eq!(items[1]["title"], "车辆电量偏低");
        assert_eq!(items[1]["tag"], "vehicle");
        assert_eq!(items[1]["at"], 9_000);
        assert_eq!(items[1]["body"], "当前电量 10%，实际续航 55 km");

        // Cap at 50 entries, keeping the newest.
        let many: Vec<Value> = (1..=50)
            .map(|id| json!({"id": id, "title": "t", "body": "", "tag": "x", "at": id}))
            .collect();
        std::fs::write(&queue, serde_json::to_vec(&many).unwrap()).unwrap();
        let charged = payload_with(100.0, 2.0, 2.0, 1.0);
        evaluate_and_dispatch(&dir, &charged, 10_000, &config, &options);
        let items: Value = serde_json::from_str(&std::fs::read_to_string(&queue).unwrap()).unwrap();
        let items = items.as_array().unwrap();
        assert_eq!(items.len(), 50);
        assert_eq!(items[0]["id"], 2);
        assert_eq!(items[49]["id"], 51);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quiet_hours_put_alerts_off_and_unwanted_kinds_stay_silent() {
        let (dir, waiting) = (temp_dir("rules"), temp_dir("rules-waiting"));
        let config = AlertConfig::default();
        let options = DispatchOptions::from_lookup(|key| match key {
            "NIO_ALERT_OFF" => Some("low_battery,tyre".to_string()),
            "NIO_ALERT_QUIET" => Some("23:00-07:00".to_string()),
            _ => None,
        });
        // 2026-03-01 in Shanghai. The battery is low and the car is not locked.
        let at = |hour: i64, minute: i64| 1_772_294_400_000 + (hour * 60 + minute) * 60_000;
        let payload = payload_with(10.0, 0.0, 2.0, 0.0);
        let sent = |dir: &Path, hour, minute| -> Vec<&'static str> {
            evaluate_and_dispatch(dir, &payload, at(hour, minute), &config, &options)
                .iter()
                .map(|alert| alert.key)
                .collect()
        };
        assert!(sent(&dir, 2, 0).is_empty());
        assert!(sent(&dir, 7, 0).is_empty(), "the wait starts now");
        assert_eq!(sent(&dir, 7, 5), ["unlocked"]);
        assert!(sent(&dir, 8, 0).is_empty(), "reported once");

        // Read shortly before the quiet hours and still not locked after them.
        assert!(sent(&waiting, -2, 58).is_empty());
        assert!(sent(&waiting, 2, 0).is_empty());
        assert_eq!(sent(&waiting, 7, 0), ["unlocked"]);
        for dir in [dir, waiting] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn an_unlocked_car_is_reported_once_it_stayed_so_for_five_minutes() {
        let config = AlertConfig::default();
        const START: i64 = 1_800_000_000_000;
        let unlocked = || payload_with(80.0, 0.0, 2.0, 0.0);
        let sent = |dir: &Path, second: i64, payload: &Value| -> Vec<&'static str> {
            let options = DispatchOptions::default();
            evaluate_and_dispatch(dir, payload, START + second * 1000, &config, &options)
                .iter()
                .map(|alert| alert.key)
                .collect()
        };
        let none: [&str; 0] = [];

        // Nothing is kept in between but the file, as after a restart. Reading more often, as a
        // refresh by hand does, does not shorten the wait.
        let dir = temp_dir("unlocked");
        for second in [0, 10, 299] {
            assert_eq!(sent(&dir, second, &unlocked()), none, "after {second} s");
        }
        assert_eq!(sent(&dir, 300, &unlocked()), ["unlocked"]);
        assert_eq!(sent(&dir, 600, &unlocked()), none, "reported once");
        let repeat = 300 + config.cooldown_ms / 1000;
        assert_eq!(sent(&dir, repeat - 1, &unlocked()), none);
        assert_eq!(sent(&dir, repeat, &unlocked()), ["unlocked"]);
        std::fs::remove_dir_all(dir).unwrap();

        // Locked, a door opened or driven on in between: the wait starts again.
        let mut open = unlocked();
        open["data"]["status"]["door_status"]["door_ajar_front_left_status"] = json!(0);
        let locked = payload_with(80.0, 0.0, 2.0, 1.0);
        let driving = payload_with(80.0, 0.0, 1.0, 0.0);
        for (name, between) in [("locked", locked), ("open", open), ("driving", driving)] {
            let dir = temp_dir("unlocked-again");
            assert_eq!(sent(&dir, 0, &unlocked()), none, "{name}");
            assert_eq!(sent(&dir, 200, &between), none, "{name}");
            assert_eq!(sent(&dir, 400, &unlocked()), none, "{name}");
            assert_eq!(sent(&dir, 699, &unlocked()), none, "{name}");
            assert_eq!(sent(&dir, 700, &unlocked()), ["unlocked"], "{name}");
            std::fs::remove_dir_all(dir).unwrap();
        }

        // The other alerts do not wait.
        let dir = temp_dir("unlocked-low");
        let low = payload_with(10.0, 0.0, 2.0, 0.0);
        assert_eq!(sent(&dir, 0, &low), ["low_battery"]);
        assert_eq!(sent(&dir, 300, &low), ["unlocked"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_update_neither_repeats_nor_drops_the_alert_about_an_unlocked_car() {
        let dir = temp_dir("unlocked-update");
        let file = dir.join("vehicle-alerts.json");
        let unlocked = payload_with(80.0, 0.0, 2.0, 0.0);
        let now = 1_800_000_000_000;
        let sent = |now: i64| {
            let (config, options) = (AlertConfig::default(), DispatchOptions::default());
            evaluate_and_dispatch(&dir, &unlocked, now, &config, &options).len()
        };
        // Written by v2.18.0: told a minute ago.
        let told = json!({"active": {"unlocked": true}, "notifiedAt": {"unlocked": now - 60_000}});
        std::fs::write(&file, told.to_string()).unwrap();
        assert_eq!(sent(now), 0);
        assert_eq!(sent(now + UNLOCKED_WAIT_MS), 0);
        // Nothing told yet.
        std::fs::write(&file, r#"{"active":{},"notifiedAt":{}}"#).unwrap();
        assert_eq!(sent(now), 0);
        assert_eq!(sent(now + UNLOCKED_WAIT_MS), 1);
        // The clock was ahead when the wait began.
        let ahead = json!({"active": {}, "notifiedAt": {}, "since": {"unlocked": now + DAY_MS}});
        std::fs::write(&file, ahead.to_string()).unwrap();
        assert_eq!(sent(now), 0);
        assert_eq!(sent(now + UNLOCKED_WAIT_MS), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn webhook_payload_variants_match_node() {
        let feishu = notification_payload(
            "https://open.feishu.cn/open-apis/bot/v2/hook/abc",
            "车辆电量偏低",
            "当前电量 12%",
            "vehicle",
            123,
        );
        assert_eq!(
            feishu,
            json!({"msg_type": "text", "content": {"text": "车辆电量偏低\n当前电量 12%"}})
        );
        let weixin = notification_payload(
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=x",
            "T",
            "B",
            "vehicle",
            123,
        );
        assert_eq!(
            weixin,
            json!({"msgtype": "text", "text": {"content": "T\nB"}})
        );
        let ding = notification_payload(
            "https://oapi.dingtalk.com/robot/send?access_token=x",
            "T",
            "",
            "vehicle",
            123,
        );
        assert_eq!(ding, json!({"msgtype": "text", "text": {"content": "T"}}));
        let plain = notification_payload("https://example.com/hook", "T", "B", "vehicle", 123);
        assert_eq!(
            plain,
            json!({"title": "T", "body": "B", "text": "T\nB", "tag": "vehicle", "at": 123})
        );
        let lark = notification_payload("https://open.larksuite.cn/hook", "T", "B", "vehicle", 1);
        assert_eq!(lark["msg_type"], "text");
    }

    #[test]
    fn a_leftover_lock_file_does_not_stop_the_notifications() {
        let dir = temp_dir("lock");
        let queue = dir.join("queue.json");
        std::fs::write(dir.join("queue.json.lock"), "").unwrap();
        for id in 1..=2 {
            let added = enqueue_desktop_notification(&queue, "T", "B", "vehicle", None, 1);
            assert_eq!(added, Some(id));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn env_file_overrides_alert_config_and_webhook() {
        let dir = temp_dir("env");
        let file = dir.join("config.env");
        std::fs::write(
            &file,
            "NIO_ALERT_LOW_SOC=\"15\"\nNIO_ALERT_COOLDOWN_MIN=30\nNIO_NOTIFY_WEBHOOK=https://example.com/hook\n# comment\n",
        )
        .unwrap();
        let map = read_env_file(&file);
        let lookup = |key: &str| map.get(key).cloned();
        let config = AlertConfig::from_lookup(lookup);
        assert_eq!(config.low_soc, 15.0);
        assert_eq!(config.cooldown_ms, 1_800_000);
        let options = DispatchOptions::from_lookup(lookup);
        assert_eq!(
            options.push,
            [Channel::Webhook("https://example.com/hook".to_string())]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_warnings_and_guard_alarms_are_reported_once_each() {
        let dir = temp_dir("warnings");
        let warning = |text: &str| json!({"wti_code": "WTIL-1", "wti_info": {"app_display": text}});
        let mut payload = payload_with(80.0, 0.0, 2.0, 1.0);
        payload["data"]["status"]["offcar_mode_status"] =
            json!({"defender_mode": 2, "defender_mode_warn_count": 1});
        payload["data"]["alarm"] = json!([warning("左前轮胎压力低")]);
        let mut minute = 0;
        let mut sent = |payload: &Value| {
            minute += 1;
            let (config, options) = (AlertConfig::default(), DispatchOptions::default());
            let now = 1_700_000_000_000 + minute * 60_000;
            evaluate_and_dispatch(&dir, payload, now, &config, &options)
                .into_iter()
                .map(|alert| (alert.key, alert.body))
                .collect::<Vec<_>>()
        };
        let first = sent(&payload);
        assert_eq!(first[0].0, "guard");
        assert_eq!(first[1], ("warning", "左前轮胎压力低".to_string()));
        assert!(sent(&payload).is_empty(), "nothing new");

        // A poll that could not read the warnings does not make them new again.
        let mut unread = payload.clone();
        unread["data"].as_object_mut().unwrap().remove("alarm");
        assert!(sent(&unread).is_empty());
        assert!(sent(&payload).is_empty());

        payload["data"]["alarm"] = json!([warning("左前轮胎压力低"), warning("制动液不足")]);
        payload["data"]["status"]["offcar_mode_status"]["defender_mode_warn_count"] = json!(2);
        let grown = sent(&payload);
        assert_eq!(grown.len(), 2);
        assert!(grown[0].1.contains("2 次"), "{}", grown[0].1);
        assert_eq!(grown[1].1, "左前轮胎压力低；制动液不足");

        payload["data"]["alarm"] = json!([warning("制动液不足")]);
        assert!(sent(&payload).is_empty(), "one was cleared");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
