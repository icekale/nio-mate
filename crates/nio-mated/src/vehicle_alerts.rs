use crate::alert_rules::AlertRules;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Vehicle alert rules ported from `scripts/vehicle-alerts.ts`: low SOC, unlocked,
/// charge complete, tyre pressure / temperature.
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
    let text = std::fs::read_to_string(path).unwrap_or_default();
    crate::workspace::parse_env_file(&text)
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
            });
        }
    }

    alerts
}

#[derive(Debug, Default)]
struct AlertState {
    active: BTreeMap<String, bool>,
    notified_at: BTreeMap<String, i64>,
}

impl AlertState {
    fn to_json(&self) -> Value {
        json!({ "active": self.active, "notifiedAt": self.notified_at })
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
    state
}

#[derive(Debug, Clone, Default)]
pub struct DispatchOptions {
    pub desktop_notify_file: Option<PathBuf>,
    pub webhook_url: Option<String>,
    /// Named in the title when the account has several cars.
    pub car: Option<String>,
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
        let webhook = get("NIO_NOTIFY_WEBHOOK")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Self {
            desktop_notify_file: desktop.map(PathBuf::from),
            webhook_url: webhook,
            car: None,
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
    candidates.retain(|alert| options.rules.wants(alert.key));
    let active_keys: std::collections::BTreeSet<&str> =
        candidates.iter().map(|alert| alert.key).collect();

    let mut next = AlertState::default();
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
        next.active.insert(alert.key.to_string(), true);
        if !was_active || repeat {
            next.notified_at.insert(alert.key.to_string(), now);
            due.push(alert);
        }
    }

    if next.active != prev.active || next.notified_at != prev.notified_at {
        if let Ok(bytes) = serde_json::to_vec(&next.to_json()) {
            if let Err(err) = nio_auth::write_private_atomic(&file, &bytes) {
                eprintln!("[vehicle-alerts] 写入提醒状态失败: {err}");
            }
        }
    }

    for alert in &due {
        dispatch(data_dir, alert.title, &alert.body, now, options);
    }
    due
}

/// Sends one alert as a desktop notification and to the webhook, and notes it in the fetch log.
pub(crate) fn dispatch(
    data_dir: &Path,
    title: &str,
    body: &str,
    now: i64,
    options: &DispatchOptions,
) {
    let shown = match &options.car {
        Some(car) => format!("{car} · {title}"),
        None => title.to_string(),
    };
    if let Some(queue) = options.desktop_notify_file.as_ref() {
        enqueue_desktop_notification(queue, &shown, body, "vehicle", now);
    }
    if let Some(url) = options.webhook_url.as_deref() {
        let payload = notification_payload(url, &shown, body, "vehicle", now);
        post_webhook(url.to_string(), payload);
    }
    crate::fetch_log::append(
        data_dir,
        "vehicle",
        "info",
        &format!("提醒 · {title}：{body}"),
        None,
    );
}

const MAX_DESKTOP_ITEMS: usize = 50;

pub(crate) fn enqueue_desktop_notification(
    file: &Path,
    title: &str,
    body: &str,
    tag: &str,
    now: i64,
) -> Option<i64> {
    let lock = file.with_extension("json.lock");
    for _ in 0..50 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => {
                let result = enqueue_desktop_notification_locked(file, title, body, tag, now);
                let _ = std::fs::remove_file(&lock);
                return result;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
    None
}

fn enqueue_desktop_notification_locked(
    file: &Path,
    title: &str,
    body: &str,
    tag: &str,
    now: i64,
) -> Option<i64> {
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
    queue.push(json!({
        "id": next_id,
        "title": title,
        "body": body,
        "tag": tag,
        "at": now,
    }));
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

pub(crate) fn post_webhook(url: String, payload: Value) {
    // Detached thread with its own runtime so scheduled polls (which run inside a short-lived
    // current-thread runtime) do not cancel the request when poll_vehicle returns.
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()
            else {
                return;
            };
            let _ = client.post(&url).json(&payload).send().await;
        });
    });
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
        let unlocked = payload_with(80.0, 0.0, 2.0, 0.0);
        evaluate_and_dispatch(&dir, &unlocked, 10_000, &config, &options);
        let items: Value = serde_json::from_str(&std::fs::read_to_string(&queue).unwrap()).unwrap();
        let items = items.as_array().unwrap();
        assert_eq!(items.len(), 50);
        assert_eq!(items[0]["id"], 2);
        assert_eq!(items[49]["id"], 51);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quiet_hours_put_alerts_off_and_unwanted_kinds_stay_silent() {
        let dir = temp_dir("rules");
        let config = AlertConfig::default();
        let options = DispatchOptions::from_lookup(|key| match key {
            "NIO_ALERT_OFF" => Some("low_battery,tyre".to_string()),
            "NIO_ALERT_QUIET" => Some("23:00-07:00".to_string()),
            _ => None,
        });
        // 2026-03-01 in Shanghai. The battery is low and the car is not locked.
        let at = |hour: i64| 1_772_294_400_000 + hour * 3_600_000;
        let payload = payload_with(10.0, 0.0, 2.0, 0.0);
        let sent = |hour| -> Vec<&'static str> {
            evaluate_and_dispatch(&dir, &payload, at(hour), &config, &options)
                .iter()
                .map(|alert| alert.key)
                .collect()
        };
        assert!(sent(2).is_empty());
        assert_eq!(sent(7), ["unlocked"]);
        assert!(sent(8).is_empty(), "reported once");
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
            options.webhook_url.as_deref(),
            Some("https://example.com/hook")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn webhook_post_delivers_json_from_sync_context() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        });
        post_webhook(
            format!("http://{addr}/hook"),
            json!({"title": "T", "body": "B"}),
        );
        let request = rx
            .recv_timeout(std::time::Duration::from_secs(4))
            .expect("webhook request delivered");
        assert!(request.contains("POST /hook"));
        assert!(request.contains("\"title\":\"T\""));
    }
}
