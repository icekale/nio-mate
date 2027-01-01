use crate::accounts::Switches;
use nio_api::{
    StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceResponse, WorkspaceScope,
};
use nio_store::{earlier_accounts::EarlierAccount, place_names::PlaceName, Store};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCheckin {
    pub seq: u64,
    pub submit: bool,
    /// Profile of the account; `None` is the one shown first.
    pub account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingWelfare {
    pub seq: u64,
    pub account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChange {
    /// 0 when nobody waits for it.
    pub seq: u64,
    /// `account_key` of the login; `None` is the one shown first.
    pub account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingStockWatch {
    pub seq: u64,
    pub target_id: Option<String>,
}

/// Next run of one poller slot, shown by `/api/fetch-log` and the tray.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotSchedule {
    pub next_at: Option<i64>,
    pub interval_sec: Option<i64>,
    pub detail: Option<String>,
}

pub fn set_schedule(slot: &Mutex<SlotSchedule>, next: SlotSchedule) {
    if let Ok(mut current) = slot.lock() {
        *current = next;
    }
}

pub struct Triggers {
    pub vehicle: AtomicBool,
    /// Ids of the cars to read; empty means the car shown first.
    pub vehicle_wanted: Mutex<BTreeSet<String>>,
    pub vehicle_running: AtomicBool,
    pub vehicle_schedule: Mutex<SlotSchedule>,
    pub change_schedule: Mutex<SlotSchedule>,
    pub checkin_schedule: Mutex<SlotSchedule>,
    pub change: AtomicBool,
    pub change_running: AtomicBool,
    /// Which account a change trigger is for, consumed one at a time.
    pub change_pending: Mutex<VecDeque<PendingChange>>,
    pub checkin: AtomicBool,
    pub checkin_running: AtomicBool,
    /// Queued checkin triggers (seq + submit flag), consumed one at a time by the checkin
    /// scheduler so a trigger arriving during an in-flight run is never coalesced into it.
    pub checkin_pending: Mutex<VecDeque<PendingCheckin>>,
    pub welfare: AtomicBool,
    pub welfare_running: AtomicBool,
    /// Queued welfare refresh triggers, consumed one at a time by the welfare scheduler.
    pub welfare_pending: Mutex<VecDeque<PendingWelfare>>,
    /// Sequence of quick-auth style vehicle trigger requests; the scheduler mirrors it
    /// into `vehicle_done_seq` after the triggered poll completes.
    pub vehicle_request_seq: AtomicU64,
    pub vehicle_done_seq: AtomicU64,
    pub vehicle_error: Mutex<Option<String>>,
    /// Change trigger sequence, mirrored into `change_done_seq` by the change poller.
    pub change_request_seq: AtomicU64,
    pub change_done_seq: AtomicU64,
    pub change_error: Mutex<Option<String>>,
    /// Checkin trigger sequence, mirrored into `checkin_done_seq` by the checkin poller.
    pub checkin_request_seq: AtomicU64,
    pub checkin_done_seq: AtomicU64,
    pub checkin_error: Mutex<Option<String>>,
    /// Welfare trigger sequence, mirrored into `welfare_done_seq` by the welfare poller.
    pub welfare_request_seq: AtomicU64,
    pub welfare_done_seq: AtomicU64,
    pub welfare_error: Mutex<Option<String>>,
    /// Next scheduled welfare run (epoch ms) and schedule detail for `/api/fetch-log`.
    pub welfare_next_at: AtomicI64,
    pub welfare_schedule_detail: Mutex<Option<String>>,
    pub stock_watch: AtomicBool,
    pub stock_watch_running: AtomicBool,
    /// Queued stock-watch check triggers, consumed one at a time by the stock-watch scheduler.
    pub stock_watch_pending: Mutex<VecDeque<PendingStockWatch>>,
    pub stock_watch_request_seq: AtomicU64,
    pub stock_watch_done_seq: AtomicU64,
    pub stock_watch_error: Mutex<Option<String>>,
    /// Next scheduled stock-watch run (epoch ms), interval and detail for `/api/fetch-log`.
    pub stock_watch_next_at: AtomicI64,
    pub stock_watch_interval_sec: AtomicI64,
    pub stock_watch_schedule_detail: Mutex<Option<String>>,
    pub scheduler_active: AtomicBool,
    /// Ends the pause of the schedulers, so a request or a new login does not wait for it.
    wake: tokio::sync::watch::Sender<()>,
}

impl Triggers {
    pub fn wake(&self) {
        self.wake.send_replace(());
    }

    /// Asks for a new reading of this car, or of the one shown first.
    pub fn want_vehicle(&self, vehicle_id: Option<&str>) {
        if let (Some(id), Ok(mut wanted)) = (vehicle_id, self.vehicle_wanted.lock()) {
            wanted.insert(id.to_string());
        }
        self.vehicle.store(true, Ordering::SeqCst);
        self.wake();
    }

    /// Asks for the orders of this account, or of the one shown first.
    pub fn want_change(&self, seq: u64, account: Option<String>) {
        if let Ok(mut pending) = self.change_pending.lock() {
            pending.push_back(PendingChange { seq, account });
        }
        self.change.store(true, Ordering::SeqCst);
        self.wake();
    }

    pub(crate) fn pause(&self) -> Pause {
        Pause {
            wake: self.wake.subscribe(),
            next_at: 0,
        }
    }
}

/// The rest a scheduler takes between two looks at what is due.
pub(crate) struct Pause {
    wake: tokio::sync::watch::Receiver<()>,
    next_at: i64,
}

impl Pause {
    /// Settings edited by hand are noticed within this time.
    const LONGEST_MS: i64 = 5_000;

    /// Something is due then: do not rest longer.
    pub(crate) fn look_at(&mut self, at: i64) {
        self.next_at = self.next_at.min(at);
    }

    /// A `wake` ends the rest, also one that came since the last look. Work that wakes the
    /// schedulers when it ends and is due again at once still leaves a gap.
    pub(crate) async fn rest(&mut self) {
        let shortest = tokio::time::Instant::now() + std::time::Duration::from_millis(200);
        let rest = (self.next_at - now_ms()).clamp(1_000, Self::LONGEST_MS) as u64;
        self.next_at = i64::MAX;
        let rest = std::time::Duration::from_millis(rest);
        if tokio::time::timeout(rest, self.wake.changed())
            .await
            .is_ok()
        {
            tokio::time::sleep_until(shortest).await;
        }
    }
}

impl Default for Triggers {
    fn default() -> Self {
        Self {
            vehicle: AtomicBool::new(false),
            vehicle_wanted: Mutex::default(),
            vehicle_running: AtomicBool::new(false),
            vehicle_schedule: Mutex::default(),
            change_schedule: Mutex::default(),
            checkin_schedule: Mutex::default(),
            change: AtomicBool::new(false),
            change_running: AtomicBool::new(false),
            change_pending: Mutex::default(),
            checkin: AtomicBool::new(false),
            checkin_running: AtomicBool::new(false),
            checkin_pending: Mutex::new(VecDeque::new()),
            welfare: AtomicBool::new(false),
            welfare_running: AtomicBool::new(false),
            welfare_pending: Mutex::new(VecDeque::new()),
            vehicle_request_seq: AtomicU64::new(0),
            vehicle_done_seq: AtomicU64::new(0),
            vehicle_error: Mutex::new(None),
            change_request_seq: AtomicU64::new(0),
            change_done_seq: AtomicU64::new(0),
            change_error: Mutex::new(None),
            checkin_request_seq: AtomicU64::new(0),
            checkin_done_seq: AtomicU64::new(0),
            checkin_error: Mutex::new(None),
            welfare_request_seq: AtomicU64::new(0),
            welfare_done_seq: AtomicU64::new(0),
            welfare_error: Mutex::new(None),
            welfare_next_at: AtomicI64::new(0),
            welfare_schedule_detail: Mutex::new(None),
            stock_watch: AtomicBool::new(false),
            stock_watch_running: AtomicBool::new(false),
            stock_watch_pending: Mutex::new(VecDeque::new()),
            stock_watch_request_seq: AtomicU64::new(0),
            stock_watch_done_seq: AtomicU64::new(0),
            stock_watch_error: Mutex::new(None),
            stock_watch_next_at: AtomicI64::new(0),
            stock_watch_interval_sec: AtomicI64::new(0),
            stock_watch_schedule_detail: Mutex::new(None),
            scheduler_active: AtomicBool::new(false),
            wake: tokio::sync::watch::Sender::new(()),
        }
    }
}

pub fn triggers() -> &'static Arc<Triggers> {
    static TRIGGERS: OnceLock<Arc<Triggers>> = OnceLock::new();
    TRIGGERS.get_or_init(|| Arc::new(Triggers::default()))
}

const VEHICLE_ENV_KEYS: &[&str] = &[
    "NIO_VEHICLE_API_URL",
    "NIO_VEHICLE_ACCESS_TOKEN",
    "NIO_VEHICLE_USER_AGENT",
    "NIO_VEHICLE_API_METHOD",
    "NIO_VEHICLE_POLL_DRIVING_SEC",
    "NIO_VEHICLE_POLL_DAY_SEC",
    "NIO_VEHICLE_POLL_NIGHT_SEC",
    "NIO_DRIVE_TRACKING",
    "NIO_PAUSED_CARS",
    "NIO_CHECKIN_AUTO",
    "NIO_CHECKIN_RANDOM",
    "NIO_RADIO_CHECKIN_AUTO",
    "NIO_WELFARE_AUTO_COMPENSATE",
    "NIO_WELFARE_AUTO_CLAIM",
    "NIO_WELFARE_AUTO_CLAIM_CENTER",
    "NIO_WELFARE_AUTO_BROWSE",
    "NIO_WELFARE_AUTO_DAILY",
    "NIO_GROUP_BOX_AUTO_RECEIVE",
    "NIO_GROUP_BOX_LINKS",
    "NIO_LANDING_BOX_AUTO_OPEN",
    "NIO_ACTIVITY_AUTO_CHECKIN",
    "NIO_ACTIVITY_IDS",
    "NIO_MYSTERY_BOX_AUTO_OPEN",
    "NIO_MYSTERY_BOX_CHANNEL",
    "NIO_MYSTERY_BOX_BLACKBOX",
    "NIO_MYSTERY_BOX_APPVER",
    "NIO_MYSTERY_BOX_DEVICE_ID",
    "NIO_ONVO_DAILY_AUTO",
    "NIO_ONVO_AUTO_CLAIM",
    "NIO_FIREFLY_CHECKIN_AUTO",
    "NIO_FIREFLY_BROWSE_AUTO",
    "NIO_CHECKIN_API_URL",
    "NIO_CHECKIN_ACCESS_TOKEN",
    "NIO_VEHICLE_STATUS_URL",
    "NIO_JOURNEY_API_URL",
    "NIO_DAILY_API_URL",
    "NIO_VEHICLE_EXTRA_TOKEN",
];
const CHANGE_ENV_KEYS: &[&str] = &[
    "NIO_CHANGE_API_URL",
    "NIO_CHANGE_ACCESS_TOKEN",
    "NIO_CHANGE_USER_AGENT",
    "NIO_CHANGE_MOBILEINFO",
    "NIO_CHANGE_API_METHOD",
    "NIO_CHANGE_API_BODY",
    "NIO_CHANGE_API_MODE",
    "NIO_CHANGE_POLL_INTERVAL",
];
const GENERAL_ENV_KEYS: &[&str] = &["NIO_POLL_INTERVAL", "WEB_PORT", "NIO_TRAY_DISPLAY"];
const TRAY_ENV_KEYS: &[&str] = &["NIO_TRAY_DISPLAY"];
const MAP_ENV_KEYS: &[&str] = &["NIO_AMAP_WEB_SERVICE_KEY", "NIO_PLACE_NAMES"];
const MQTT_ENV_KEYS: &[&str] = &[
    "NIO_MQTT_ENABLED",
    "NIO_MQTT_URL",
    "NIO_MQTT_USERNAME",
    "NIO_MQTT_PASSWORD",
    "NIO_MQTT_TOPIC_PREFIX",
    "NIO_MQTT_DISCOVERY_PREFIX",
    "NIO_MQTT_PUBLISH_SEC",
];
const ALERT_ENV_KEYS: &[&str] = &[
    "NIO_ALERT_OFF",
    "NIO_ALERT_QUIET",
    "NIO_NOTIFY_WEBHOOK",
    "NIO_TELEGRAM_BOT_TOKEN",
    "NIO_TELEGRAM_CHAT_ID",
    "NIO_LANG",
];
const MASKED: &str = "••••••••";

fn masked_key(key: &str) -> bool {
    // The address of the broker holds no secret; its password has a field of its own.
    if key == "NIO_MQTT_URL" {
        return false;
    }
    [
        "_PASSWORD",
        "_TOKEN",
        "_URL",
        "_KEY",
        "_CODE",
        "_BODY",
        "_MOBILEINFO",
        "_WEBHOOK",
        "_BLACKBOX",
    ]
    .iter()
    .any(|suffix| key.ends_with(suffix))
}

/// Reverses the escaping done by [`format_env_value`].
fn unescape_env_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match (ch, chars.peek()) {
            ('\\', Some('n')) => out.push('\n'),
            ('\\', Some(next @ ('"' | '\\'))) => out.push(*next),
            _ => {
                out.push(ch);
                continue;
            }
        }
        chars.next();
    }
    out
}

pub(crate) fn parse_env_file(content: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(eq) = trimmed.find('=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = trimmed[..eq].trim().to_string();
        let raw = trimmed[eq + 1..].trim();
        let quoted = |quote: char| {
            raw.strip_prefix(quote)
                .and_then(|rest| rest.strip_suffix(quote))
        };
        let value = match (quoted('"'), quoted('\'')) {
            (Some(inner), _) => unescape_env_value(inner),
            (_, Some(inner)) => inner.to_string(),
            _ => raw.to_string(),
        };
        out.insert(key, Value::String(value));
    }
    out
}

fn format_env_value(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let cleaned = value.replace(['\r', '\n'], " ");
    if cleaned
        .chars()
        .any(|c| c.is_whitespace() || c == '#' || c == '"' || c == ',')
        || cleaned.starts_with('{')
    {
        format!("\"{}\"", cleaned.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        cleaned
    }
}

/// `config.env` as text, empty without one. A byte that is not UTF-8, for example from another
/// editor, spoils only its own line.
pub(crate) fn env_text(file: &Path) -> String {
    let bytes = std::fs::read(file).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Changes these settings in `config.env`. A file that cannot be read stays as it is, because
/// writing it again would drop all other settings.
pub(crate) fn update_env_file(file: &Path, updates: &Map<String, Value>) -> Result<(), String> {
    static SAVING: Mutex<()> = Mutex::new(());
    let _turn = SAVING.lock().unwrap_or_else(|err| err.into_inner());
    let content = match std::fs::read(file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("[nio-mated] 读取配置文件失败: {err}");
            return Err("读不出配置文件，为了不丢失其他设置，这次没有保存".to_string());
        }
        content => content.unwrap_or_default(),
    };
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    nio_auth::write_private_atomic(file, &apply_env_updates(&content, updates))
        .map_err(|_| "保存配置失败".to_string())?;
    triggers().wake();
    Ok(())
}

/// All other lines, comments and blank lines stay byte for byte as they were.
fn apply_env_updates(content: &[u8], updates: &Map<String, Value>) -> Vec<u8> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = content
        .split(|byte| *byte == b'\n')
        .map(|bytes| {
            let line = String::from_utf8_lossy(bytes);
            let trimmed = line.trim();
            let key = match trimmed.split_once('=') {
                Some((key, _)) if !key.is_empty() && !trimmed.starts_with('#') => key.trim(),
                _ => return bytes.to_vec(),
            };
            let Some(value) = updates.get(key).and_then(Value::as_str) else {
                return bytes.to_vec();
            };
            seen.insert(key.to_string());
            let indent = &line[..line.len() - line.trim_start().len()];
            format!("{indent}{key}={}", format_env_value(value)).into_bytes()
        })
        .collect::<Vec<_>>()
        .join(&b'\n');
    for (key, value) in updates {
        let Some(text) = value.as_str().filter(|_| !seen.contains(key)) else {
            continue;
        };
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend(format!("{key}={}\n", format_env_value(text)).into_bytes());
    }
    out
}

fn pick_section(all: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    for key in keys {
        let raw = all
            .get(*key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let value = if !raw.is_empty() && masked_key(key) {
            MASKED.to_string()
        } else {
            raw
        };
        out.insert((*key).to_string(), Value::String(value));
    }
    out
}

pub struct DaemonWorkspace {
    pub inner: Arc<StoreWorkspace>,
    pub env_file: PathBuf,
    pub card_layout_file: PathBuf,
    pub data_dir: PathBuf,
}

fn json_response(status: u16, body: Value) -> WorkspaceResponse {
    WorkspaceResponse::json(status, body)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn storage_label(name: &str) -> &'static str {
    match name {
        "vehicle.json" => "最新车况",
        "history.json" => "位置历史",
        "last-fetch.json" => "车辆拉取记录",
        "change.json" => "换电订单",
        "last-fetch-change.json" => "换电拉取记录",
        "change-ledger.json" => "换电台账",
        "change-ledger-state.json" => "换电台账状态",
        "checkin.json" => "签到数据",
        "checkin-history.json" => "签到历史",
        "last-fetch-checkin.json" => "签到拉取记录",
        "welfare.json" => "福利任务",
        "daily.json" | "daily-history.json" => "每日里程",
        "journey.json" | "journey-history.json" => "行程",
        "power.json" => "家充数据",
        "fetch-log.json" => "运行日志",
        _ => "其他数据",
    }
}

fn read_json_file(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn numberish(value: Option<&Value>) -> Option<Value> {
    match value? {
        Value::Number(_) => value.cloned(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return None;
            }
            let parsed: f64 = trimmed.parse().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            if parsed.fract() == 0.0 && parsed.abs() <= i64::MAX as f64 {
                Some(json!(parsed as i64))
            } else {
                Some(json!(parsed))
            }
        }
        _ => None,
    }
}

fn finite_number(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| matches!(v, Value::Number(n) if n.as_f64().is_some_and(f64::is_finite)))
}

fn number_or_null(value: Option<&Value>) -> Value {
    finite_number(value).cloned().unwrap_or(Value::Null)
}

/// Today's check-in and what waits to be collected, from the files of one account.
fn tray_checkin(account_dir: &Path, now: i64) -> Value {
    let checkin_today = crate::checkin::todays_checkin(account_dir, now);
    let checkin_today = checkin_today.as_ref();
    let welfare = read_welfare_snapshot(account_dir);
    let w_checkin = welfare
        .as_ref()
        .and_then(|w| w.get("checkin"))
        .filter(|v| v.is_object());
    let w_center = welfare
        .as_ref()
        .and_then(|w| w.get("center"))
        .filter(|v| v.is_object());
    let center_tasks = w_center
        .and_then(|c| c.get("tasks"))
        .and_then(Value::as_array);
    let claimable_center = center_tasks
        .map(|tasks| {
            tasks
                .iter()
                .filter(|t| {
                    t.get("state").and_then(Value::as_str) == Some("claimable")
                        && t.get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| !id.trim().is_empty())
                })
                .count()
        })
        .unwrap_or(0);
    let claimable_welfare = welfare
        .as_ref()
        .and_then(|w| w.get("claimable"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let boxes = welfare
        .as_ref()
        .and_then(|w| w.get("boxes"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let checked_in = js_truthy(checkin_today.and_then(|c| c.get("checked_in")));
    let continuous_days = finite_number(checkin_today.and_then(|c| c.get("continuous_days")))
        .or_else(|| finite_number(w_checkin.and_then(|c| c.get("continuousDays"))))
        .cloned()
        .unwrap_or_else(|| json!(0));
    let credit = numberish(w_center.and_then(|c| c.get("credit")))
        .or_else(|| numberish(w_checkin.and_then(|c| c.get("credit"))))
        .unwrap_or(Value::Null);
    let welfare_at = welfare
        .as_ref()
        .map(|w| {
            finite_number(w.get("at"))
                .cloned()
                .unwrap_or_else(|| json!(0))
        })
        .unwrap_or(Value::Null);
    let welfare_error = welfare
        .as_ref()
        .and_then(|w| w.get("error"))
        .and_then(Value::as_str)
        .map(Value::from)
        .unwrap_or(Value::Null);
    json!({
                    "checkedIn": checked_in,
                    "continuousDays": continuous_days,
                    "credit": credit,
                    "claimable": claimable_welfare + claimable_center,
                    "boxes": boxes,
                    "welfareAt": welfare_at,
                    "welfareError": welfare_error,
    })
}

/// What the menu-bar panel shows for one car. Leaves out the rest of the status, which includes
/// where the car is.
fn tray_car_reading(data_dir: &Path, id: &str) -> Value {
    let vehicle = read_json_file(&data_dir.join("vehicle.json")).unwrap_or(Value::Null);
    let meta = read_json_file(&data_dir.join("last-fetch.json")).unwrap_or(Value::Null);
    let status = vehicle.pointer("/data/status").and_then(Value::as_object);
    let shown = status.map(|status| {
        [
            "soc_status",
            "exterior_status",
            "door_status",
            "window_status",
            "fota_status",
        ]
        .iter()
        .filter_map(|key| Some((key.to_string(), status.get(*key)?.clone())))
        .collect::<serde_json::Map<_, _>>()
    });
    json!({
        "id": id,
        "at": number_or_null(meta.get("at")),
        "ok": meta.get("ok").and_then(Value::as_bool),
        "error": meta.get("error").and_then(Value::as_str),
        "status": shown,
    })
}

/// JavaScript `Boolean(value)` for the JSON value kinds that can appear in data files.
fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        _ => false,
    }
}

/// Process env wins; `config.env` fills any gaps, matching the daemon's config lookup.
fn tray_env(env_file: &Path) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars().collect();
    for (key, value) in parse_env_file(&env_text(env_file)) {
        if let Some(text) = value.as_str() {
            env.insert(key, text.to_string());
        }
    }
    env
}

pub(crate) fn poll_label(reason: &str) -> &'static str {
    match reason {
        "driving" => "行驶中",
        "day" => "白天",
        "night" => "夜间",
        "fota" => "系统更新",
        _ => "",
    }
}

fn slot_schedule_snapshot(slot: &Mutex<SlotSchedule>) -> Value {
    let current = slot.lock().map(|s| s.clone()).unwrap_or_default();
    json!({
        "nextAt": current.next_at,
        "intervalSec": current.interval_sec,
        "detail": current.detail,
    })
}

fn welfare_running(flags: &Triggers) -> bool {
    flags.welfare.load(Ordering::Relaxed)
        || flags.welfare_running.load(Ordering::Relaxed)
        || flags
            .welfare_pending
            .lock()
            .is_ok_and(|pending| !pending.is_empty())
}

fn stock_watch_running(flags: &Triggers) -> bool {
    flags.stock_watch_running.load(Ordering::Relaxed)
        || flags.stock_watch.load(Ordering::Relaxed)
        || flags
            .stock_watch_pending
            .lock()
            .is_ok_and(|pending| !pending.is_empty())
}

fn stock_watch_schedule_snapshot(flags: &Triggers) -> Value {
    let next_at = flags.stock_watch_next_at.load(Ordering::Relaxed);
    let interval = flags.stock_watch_interval_sec.load(Ordering::Relaxed);
    let detail = flags
        .stock_watch_schedule_detail
        .lock()
        .ok()
        .and_then(|detail| detail.clone());
    json!({
        "nextAt": (next_at > 0).then_some(next_at),
        "intervalSec": (interval > 0).then_some(interval),
        "detail": detail,
    })
}

fn welfare_schedule_snapshot(flags: &Triggers) -> Value {
    let next_at = flags.welfare_next_at.load(Ordering::Relaxed);
    let detail = flags
        .welfare_schedule_detail
        .lock()
        .ok()
        .and_then(|detail| detail.clone());
    json!({
        "nextAt": (next_at > 0).then_some(next_at),
        "intervalSec": (next_at > 0).then_some(crate::welfare::WELFARE_INTERVAL_MS / 1000),
        "detail": detail,
    })
}

struct RustRunning {
    vehicle: bool,
    change: bool,
    checkin: bool,
    stock_watch: bool,
    welfare: bool,
}

impl RustRunning {
    fn any(&self) -> bool {
        self.vehicle || self.change || self.checkin || self.stock_watch || self.welfare
    }
}

fn rust_running(flags: &Triggers) -> RustRunning {
    RustRunning {
        vehicle: flags.vehicle.load(Ordering::Relaxed)
            || flags.vehicle_running.load(Ordering::Relaxed),
        change: flags.change.load(Ordering::Relaxed)
            || flags.change_running.load(Ordering::Relaxed),
        checkin: flags.checkin.load(Ordering::Relaxed)
            || flags.checkin_running.load(Ordering::Relaxed)
            || flags
                .checkin_pending
                .lock()
                .is_ok_and(|pending| !pending.is_empty()),
        stock_watch: stock_watch_running(flags),
        welfare: welfare_running(flags),
    }
}

/// Mirrors `readWelfareSnapshot` in `scripts/fetch-welfare.ts` (accepts `{snapshot}` or bare snapshot).
fn read_welfare_snapshot(account_dir: &Path) -> Option<Value> {
    let value = read_json_file(&account_dir.join("welfare.json"))?;
    let raw = value.get("snapshot").unwrap_or(&value);
    let object = raw.as_object()?;
    if !object.get("ok").is_some_and(Value::is_boolean) {
        return None;
    }
    Some(raw.clone())
}

impl DaemonWorkspace {
    pub fn new(inner: Arc<StoreWorkspace>, env_file: PathBuf, card_layout_file: PathBuf) -> Self {
        let data_dir = env_file
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .map(|p| p.join("data"))
            .unwrap_or_else(|| PathBuf::from("/data/data"));
        Self::new_with_data_dir(inner, env_file, card_layout_file, data_dir)
    }

    /// `env_file` has the settings of the owner, see `accounts.rs`.
    pub fn new_with_data_dir(
        inner: Arc<StoreWorkspace>,
        env_file: PathBuf,
        card_layout_file: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            inner,
            env_file,
            card_layout_file,
            data_dir,
        }
    }

    /// The profile whose switches a request is about: that of a named ONVO or Firefly account, else
    /// the NIO account's.
    fn switch_owner(request: &WorkspaceRequest) -> Option<(nio_auth::Brand, &str)> {
        let scope = request.scope.as_ref()?;
        let mut names = request.headers.iter().map(|(name, _)| name);
        let named = names.any(|name| name.eq_ignore_ascii_case("x-account"));
        let brand = scope.login.as_ref().map(|login| login.brand);
        Some(match brand.filter(|_| named) {
            Some(brand) if brand != nio_auth::Brand::Nio => (brand, scope.account_profile()),
            _ => (nio_auth::Brand::Nio, scope.nio_profile()),
        })
    }

    fn switches_for(&self, request: &WorkspaceRequest) -> Switches {
        let shared = self.env_file.clone();
        let profiles = self.data_dir.parent().map(|root| root.join("profiles"));
        match (&request.scope, Self::switch_owner(request), profiles) {
            (Some(scope), Some((_, profile)), Some(profiles)) => {
                Switches::new(shared, &profiles, scope.settings_profile(), profile)
            }
            _ => Switches {
                shared,
                own: None,
                first: true,
            },
        }
    }

    fn handle_vehicle_photos(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/vehicle-photos"
            && !request.path.starts_with("/api/vehicle-photos/")
        {
            return None;
        }
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        crate::vehicle_photos::handle(request, &data_dir)
    }

    /// Scope-aware context for quick-auth routes; docker mode matches the sidecar,
    /// which switches to `NIO_APP_MODE=docker` whenever a managed login session exists.
    fn quick_auth_context(
        &self,
        request: &WorkspaceRequest,
    ) -> crate::quick_auth::QuickAuthContext {
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        let docker = std::env::var("NIO_APP_MODE").ok().as_deref() == Some("docker")
            || self
                .data_dir
                .parent()
                .is_some_and(|root| root.join("session.enc").exists());
        crate::quick_auth::QuickAuthContext {
            data_dir,
            orders_dir: self.orders_dir(request),
            env_file: self.env_file.clone(),
            docker,
            login: request.scope.as_ref().and_then(|scope| scope.login.clone()),
        }
    }

    fn handle_config(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        let path = request
            .path
            .strip_prefix("/api")
            .filter(|p| *p == "/config" || p.starts_with("/config/"))
            .unwrap_or(&request.path);
        if path != "/config" && !path.starts_with("/config/") {
            return None;
        }
        let env_file = self.env_file.clone();
        if path == "/config" && request.method == "GET" {
            let all = self.switches_for(request).saved();
            let mut body = Map::new();
            body.insert("ok".into(), json!(true));
            body.insert("path".into(), json!(env_file.to_string_lossy()));
            body.insert(
                "vehicle".into(),
                Value::Object(pick_section(&all, VEHICLE_ENV_KEYS)),
            );
            body.insert(
                "change".into(),
                Value::Object(pick_section(&all, CHANGE_ENV_KEYS)),
            );
            body.insert(
                "general".into(),
                Value::Object(pick_section(&all, GENERAL_ENV_KEYS)),
            );
            body.insert(
                "map".into(),
                Value::Object(pick_section(&all, MAP_ENV_KEYS)),
            );
            body.insert(
                "mqtt".into(),
                Value::Object(pick_section(&all, MQTT_ENV_KEYS)),
            );
            body.insert(
                "alerts".into(),
                Value::Object(pick_section(&all, ALERT_ENV_KEYS)),
            );
            return Some(json_response(200, Value::Object(body)));
        }
        let keys = match path {
            "/config/vehicle" => VEHICLE_ENV_KEYS,
            "/config/change" => CHANGE_ENV_KEYS,
            "/config/map" => MAP_ENV_KEYS,
            "/config/mqtt" => MQTT_ENV_KEYS,
            "/config/alerts" => ALERT_ENV_KEYS,
            "/config/tray" => TRAY_ENV_KEYS,
            _ => {
                return Some(json_response(
                    404,
                    json!({"ok": false, "error": "not_found"}),
                ))
            }
        };
        if request.method != "PUT" {
            return Some(json_response(
                404,
                json!({"ok": false, "error": "not_found"}),
            ));
        }
        if request.body.len() > 256 * 1024 {
            return Some(json_response(
                413,
                json!({"ok": false, "error": "请求体过大"}),
            ));
        }
        let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(&request.body) else {
            return Some(json_response(
                500,
                json!({"ok": false, "error": "请求内容格式不正确"}),
            ));
        };
        let mut updates = Map::new();
        for key in keys {
            if let Some(value) = body.get(*key).and_then(Value::as_str) {
                if value != MASKED {
                    updates.insert((*key).to_string(), Value::String(value.to_string()));
                }
            }
        }
        if updates.is_empty() {
            if keys
                .iter()
                .any(|k| body.get(*k).and_then(Value::as_str) == Some(MASKED))
            {
                return Some(json_response(200, json!({"ok": true, "updated": []})));
            }
            return Some(json_response(
                400,
                json!({"ok": false, "error": "没有可更新的字段"}),
            ));
        }
        let updated = updates.keys().cloned().collect::<Vec<_>>();
        if let Err(error) = self.switches_for(request).save(updates) {
            return Some(json_response(500, json!({"ok": false, "error": error})));
        }
        if path == "/config/change" {
            let scope = request.scope.as_ref();
            let login = scope.and_then(|scope| scope.login.as_ref());
            triggers().want_change(0, login.map(|login| login.account_key()));
        }
        if path == "/config/vehicle" {
            let owner = Self::switch_owner(request);
            let account = owner.map(|(brand, profile)| crate::welfare::run_id(brand, profile));
            crate::welfare::wake_welfare(account);
        }
        Some(json_response(200, json!({"ok": true, "updated": updated})))
    }

    fn backup_targets(&self, request: &WorkspaceRequest) -> Vec<(&'static str, PathBuf)> {
        let (account, data) = self.account_and_data_dirs(request);
        let orders = self.orders_dir(request);
        vec![
            ("vehicle.json", data.join("vehicle.json")),
            ("history.json", data.join("history.json")),
            ("last-fetch.json", data.join("last-fetch.json")),
            ("change.json", orders.join("change.json")),
            (
                "last-fetch-change.json",
                orders.join("last-fetch-change.json"),
            ),
            ("change-ledger.json", orders.join("change-ledger.json")),
            (
                "change-ledger-state.json",
                orders.join("change-ledger-state.json"),
            ),
            ("checkin.json", account.join("checkin.json")),
            ("checkin-history.json", account.join("checkin-history.json")),
            (
                "last-fetch-checkin.json",
                account.join("last-fetch-checkin.json"),
            ),
            ("welfare.json", account.join("welfare.json")),
            ("daily.json", data.join("daily.json")),
            ("daily-history.json", data.join("daily-history.json")),
            ("journey.json", data.join("journey.json")),
            ("journey-history.json", data.join("journey-history.json")),
            ("power.json", data.join("power.json")),
            ("card-layout.json", self.card_layout_path(request)),
            ("fetch-log.json", data.join("fetch-log.json")),
        ]
    }

    /// The car a backup is about, when it belongs to an account shown here that does not have it any
    /// more. It cannot be chosen before its records are back, so the file says where they go.
    fn former_car(&self, request: &WorkspaceRequest, database: &Value) -> Option<WorkspaceScope> {
        let scope = request.scope.as_ref()?;
        let profile = database["account"].as_str();
        let (profile, id) = (
            profile.or(database["profile"].as_str())?,
            database["vehicleId"].as_str()?,
        );
        if id == nio_core::DEFAULT_VEHICLE || !is_folder_name(id) {
            return None;
        }
        let cars = scope.all_cars();
        let own = scope.vehicle_id.as_deref() == Some(id) || cars.iter().any(|(_, c)| c.id == id);
        let known = scope.profile == profile
            || scope.account_profile() == profile
            || scope.accounts.iter().any(|own| own == profile)
            || cars.iter().any(|(p, _)| p == profile);
        (known && !own).then(|| WorkspaceScope {
            profile: self
                .inner
                .keeper(profile, id)
                .unwrap_or_else(|_| profile.to_string()),
            account: Some(profile.to_string()),
            vehicle_id: Some(id.to_string()),
            ..Default::default()
        })
    }

    fn handle_backup(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/backup" {
            return None;
        }
        if request.method == "GET" {
            let mut files = Map::new();
            for (name, path) in self.backup_targets(request) {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    files.insert(name.to_string(), value);
                }
            }
            let database = match self.inner.backup(request) {
                Ok(database) => database,
                Err(err) => {
                    eprintln!("[nio-mated] 导出数据库失败: {err}");
                    return Some(json_response(
                        500,
                        json!({"ok": false, "error": "读取数据库失败，没有导出备份"}),
                    ));
                }
            };
            return Some(json_response(
                200,
                json!({
                    "ok": true,
                    "format": "nio-mate-backup",
                    "version": 2,
                    "exportedAt": now_ms(),
                    "files": Value::Object(files),
                    "database": database
                }),
            ));
        }
        if request.method == "POST" {
            let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(&request.body) else {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "备份格式不正确"}),
                ));
            };
            let Some(Value::Object(files)) = body.get("files") else {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "备份缺少 files"}),
                ));
            };
            // First, because it checks whose backup this is. Files of version 1 have no database.
            let database = body.get("database").filter(|value| value.is_object());
            let former = database.and_then(|database| self.former_car(request, database));
            let companion = former.is_some();
            let owner = WorkspaceRequest {
                body: Vec::new(),
                scope: former.or(request.scope.clone()),
                method: request.method.clone(),
                path: request.path.clone(),
                query: String::new(),
                headers: Vec::new(),
            };
            if let Some(database) = database {
                let left_at = companion.then(now_ms);
                if let Err(err) = self.inner.restore(&owner, database, left_at) {
                    return Some(json_response(
                        400,
                        json!({"ok": false, "error": err.to_string()}),
                    ));
                }
            }
            let mut targets = self.backup_targets(&owner);
            // Whose orders and check-ins it has; the account may have been another one then.
            let of = database.map(|database| match &database["account"] {
                Value::Null => database["profile"].as_str(),
                account => account.as_str(),
            });
            let own = request.scope.as_ref().map(|scope| scope.account_profile());
            if !companion && of.is_some_and(|of| own.is_some_and(|own| of != Some(own))) {
                let (_, car) = self.account_and_data_dirs(&owner);
                targets.retain(|(name, path)| path.starts_with(&car) && !is_order_file(name));
            }
            if companion {
                // The check-ins and the layout of the account go on without this car.
                let (_, own) = self.account_and_data_dirs(&owner);
                targets.retain(|(_, path)| path.starts_with(&own));
            }
            let mut imported = Vec::new();
            for (name, value) in files {
                let Some((_, path)) = targets.iter().find(|(n, _)| *n == name.as_str()) else {
                    continue;
                };
                if !value.is_object() && !value.is_array() {
                    continue;
                }
                if name == "fetch-log.json" && !value.is_array() {
                    continue;
                }
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let bytes = serde_json::to_vec(value).unwrap_or_default();
                if nio_auth::write_private_atomic(path, &bytes).is_ok() {
                    imported.push(name.clone());
                }
            }
            if imported.is_empty() && database.is_none() {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "备份中没有可恢复的数据"}),
                ));
            }
            return Some(json_response(
                200,
                json!({"ok": true, "imported": imported, "companion": companion}),
            ));
        }
        None
    }

    fn handle_storage_files(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/storage-files" || request.method != "GET" {
            return None;
        }
        let mut files = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut push = |id: &str, label: &str, path: &std::path::Path, kind: &str| {
            if !seen.insert(path.to_path_buf()) {
                return;
            }
            let (exists, size_bytes, modified_at) = match std::fs::metadata(path) {
                Ok(meta) if meta.is_file() => (
                    true,
                    Some(meta.len()),
                    meta.modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64),
                ),
                _ => (false, None, None),
            };
            files.push(json!({
                "id": id,
                "label": label,
                "path": path.to_string_lossy(),
                "kind": kind,
                "exists": exists,
                "sizeBytes": size_bytes,
                "modifiedAt": modified_at
            }));
        };
        push("config.env", "主配置", &self.env_file, "config");
        push(
            "card-layout.json",
            "卡片布局",
            &self.card_layout_path(request),
            "config",
        );
        for (name, path) in self.backup_targets(request) {
            if name == "card-layout.json" {
                continue;
            }
            push(name, storage_label(name), &path, "data");
        }
        if let Ok(entries) = std::fs::read_dir(self.account_and_data_dirs(request).1) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown.json")
                        .to_string();
                    push(&name, "其他数据", &path, "data");
                }
            }
        }
        Some(json_response(
            200,
            json!({
                "ok": true,
                "dataDir": self.account_and_data_dirs(request).1.to_string_lossy(),
                "userDataDir": self.data_dir.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                "envFile": self.env_file.to_string_lossy(),
                "files": files
            }),
        ))
    }

    /// How much of what NIO recorded before this app is still to be read, for all cars that are
    /// recorded together.
    fn import_progress(&self, request: &WorkspaceRequest) -> WorkspaceResponse {
        if request.method != "GET" {
            return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
        }
        let env = crate::change::job_env(&self.env_file);
        let scope = request.scope.clone().unwrap_or_default();
        let cars = scope.cars.iter().map(|car| car.id.clone());
        let cars: Vec<_> = cars
            .filter(|car| !nio_fetch::poll::car_paused(&env, car) && !scope.ended.contains(car))
            .collect();
        // After the first login the orders come first; until then their number is unknown.
        let ordering = triggers().change_running.load(Ordering::SeqCst);
        let progress = Store::open_data_dir(&self.data_dir).and_then(|store| {
            let mut progress = store.import_progress(scope.account_profile(), &cars, now_ms())?;
            if let Some(progress) = progress.as_mut().filter(|_| ordering) {
                if store.analytics_summary(scope.account_profile())?.orders == 0 {
                    progress.orders += 1;
                }
            }
            Ok(progress)
        });
        match progress {
            Ok(progress) => {
                let mut progress = json!(progress);
                if progress.is_object() {
                    // The Mac app reads only while it runs.
                    progress["keepOpen"] = json!(crate::updates::on_mac());
                }
                json_response(200, json!({"ok": true, "progress": progress}))
            }
            Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
        }
    }

    fn handle_tray(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/tray" || request.method != "GET" {
            return None;
        }
        let now = now_ms();
        let offset = nio_fetch::poll::shanghai_offset();
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        // The check-in is the NIO account's, also while a car of another brand is shown.
        let account_dir = match (&request.scope, data_dir.ancestors().nth(2)) {
            (Some(scope), Some(profiles)) => profiles.join(scope.nio_profile()),
            _ => data_dir.clone(),
        };
        let env = tray_env(&self.env_file);

        let vehicle = read_json_file(&data_dir.join("vehicle.json")).unwrap_or(Value::Null);
        let meta = read_json_file(&data_dir.join("last-fetch.json")).unwrap_or(Value::Null);
        let status = vehicle.get("data").and_then(|d| d.get("status"));
        let soc = status.and_then(|s| s.get("soc_status"));
        let exterior = status.and_then(|s| s.get("exterior_status"));
        let hvac = status.and_then(|s| s.get("hvac_status"));
        let doors = status
            .and_then(|s| s.get("door_status"))
            .filter(|v| v.is_object());
        const DOOR_KEYS: [&str; 6] = [
            "door_ajar_front_left_status",
            "door_ajar_front_right_status",
            "door_ajar_rear_left_status",
            "door_ajar_rear_right_status",
            "engine_hood_ajar_status",
            "tailgate_ajar_status",
        ];
        let open_doors = doors
            .map(|d| {
                Value::from(
                    DOOR_KEYS
                        .iter()
                        .filter(|key| {
                            d.get(*key)
                                .and_then(Value::as_f64)
                                .is_some_and(|v| v != 1.0)
                        })
                        .count(),
                )
            })
            .unwrap_or(Value::Null);
        let locked = doors
            .and_then(|d| d.get("vehicle_lock_status"))
            .and_then(Value::as_f64)
            .map(|v| Value::Bool(v == 1.0))
            .unwrap_or(Value::Null);

        let poll = nio_fetch::poll::vehicle_poll_info(
            &env,
            exterior
                .and_then(|e| e.get("vehicle_state"))
                .and_then(Value::as_f64)
                .map(|state| state as i64),
            status
                .and_then(|s| s.get("fota_status"))
                .and_then(|f| f.get("fota_status"))
                .and_then(Value::as_f64)
                .map(|status| status as i64),
            now,
            offset,
        );

        let checkin = tray_checkin(&account_dir, now);
        // The check-ins of all accounts, for a line each.
        let accounts = request.scope.iter().flat_map(|s| &s.nio_accounts);
        let checkins: Vec<_> = accounts
            .filter_map(|(profile, key, title)| {
                let mut line = tray_checkin(&data_dir.ancestors().nth(2)?.join(profile), now);
                line["account"] = json!(key);
                line["title"] = json!(title);
                Some(line)
            })
            .collect();

        let log_entries = read_json_file(&data_dir.join("fetch-log.json"))
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        let logs: Vec<Value> = log_entries
            .iter()
            .rev()
            .take(4)
            .filter_map(|entry| {
                let entry = entry.as_object()?;
                Some(json!({
                    "at": entry.get("at").and_then(Value::as_i64).unwrap_or(0),
                    "slot": entry.get("slot").and_then(Value::as_str).unwrap_or("system"),
                    "level": entry.get("level").and_then(Value::as_str).unwrap_or("info"),
                    "message": entry.get("message").and_then(Value::as_str).unwrap_or(""),
                }))
            })
            .collect();

        let flags = triggers();
        let running = rust_running(flags);
        let scope = request.scope.as_ref();
        let logged_in = scope.is_some();
        let cars = scope
            .map(|s| {
                let car = |(profile, car): &(String, nio_auth::NioCar)| {
                    let image = car.image_path(profile);
                    let mut entry = json!(nio_auth::NioCar {
                        image,
                        ..car.clone()
                    });
                    let ended = s.ended.contains(&car.id);
                    if ended {
                        entry["expired"] = json!(true);
                    }
                    if s.unbound.contains(&car.id) {
                        entry["unbound"] = json!(true);
                    }
                    // Older apps know only this mark for a car that nothing reads.
                    if ended || nio_fetch::poll::car_paused(&env, &car.id) {
                        entry["paused"] = json!(true);
                    }
                    entry
                };
                s.all_cars().iter().map(car).collect()
            })
            .unwrap_or_else(|| json!([]));
        let readings: Vec<Value> = scope
            .map(|s| {
                let reading = |(profile, car): &(String, nio_auth::NioCar)| {
                    let dir = crate::vehicle_extra::resolve_extra_data_dir(
                        &self.data_dir,
                        profile,
                        Some(&car.id),
                    );
                    tray_car_reading(&dir, &car.id)
                };
                s.all_cars().iter().map(reading).collect()
            })
            .unwrap_or_default();
        let vehicle_id = scope.and_then(|s| s.vehicle_id.clone());
        let car = vehicle_id.as_deref().and_then(|id| {
            cars.as_array().and_then(|list| {
                list.iter()
                    .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
            })
        });
        let car_name = car
            .and_then(|c| c.get("name"))
            .filter(|v| v.is_string())
            .cloned()
            .unwrap_or(Value::Null);
        let car_model = car
            .and_then(|c| c.get("model"))
            .filter(|v| v.is_string())
            .cloned()
            .unwrap_or(Value::Null);
        let vehicle_id_value = vehicle_id.map(Value::from).unwrap_or(Value::Null);

        Some(json_response(
            200,
            json!({
                "ok": true,
                "at": now,
                "account": {
                    "loggedIn": logged_in,
                    "carName": car_name,
                    "carModel": car_model,
                    "cars": cars,
                    "vehicleId": vehicle_id_value,
                    "brand": scope
                        .and_then(|s| s.login.as_ref())
                        .map(|login| login.brand)
                        .unwrap_or_default(),
                    "nio": scope.is_none_or(|s| {
                        let own = s.login.as_ref();
                        let own = own.is_none_or(|l| l.brand == nio_auth::Brand::Nio);
                        s.nio.is_some() || own && !s.limited
                    }),
                },
                "cars": readings,
                "vehicle": {
                    "at": number_or_null(meta.get("at")),
                    "ok": meta.get("ok").and_then(Value::as_bool),
                    "error": meta.get("error").and_then(Value::as_str),
                    "soc": number_or_null(soc.and_then(|s| s.get("soc"))),
                    "range": number_or_null(soc.and_then(|s| s.get("remaining_range"))),
                    "actualRange": number_or_null(soc.and_then(|s| s.get("remaining_actual_range"))),
                    "vehicleState": number_or_null(exterior.and_then(|e| e.get("vehicle_state"))),
                    "chargeState": number_or_null(soc.and_then(|s| s.get("charge_state"))),
                    "chargingPower": number_or_null(soc.and_then(|s| s.get("charging_power"))),
                    "mileage": number_or_null(exterior.and_then(|e| e.get("mileage"))),
                    "insideTemp": number_or_null(hvac.and_then(|h| h.get("temperature"))),
                    "outsideTemp": number_or_null(hvac.and_then(|h| h.get("outside_temperature"))),
                    "locked": locked,
                    "openDoors": open_doors,
                },
                "checkin": checkin,
                "checkins": checkins,
                "poll": {
                    "vehicleReason": poll.reason,
                    "vehicleReasonLabel": poll_label(poll.reason),
                    "vehicleIntervalSec": poll.interval_sec,
                    "changeIntervalSec": nio_fetch::poll::change_poll_interval_sec(&env),
                },
                "schedule": {
                    "vehicle": slot_schedule_snapshot(&flags.vehicle_schedule),
                    "change": slot_schedule_snapshot(&flags.change_schedule),
                    "checkin": slot_schedule_snapshot(&flags.checkin_schedule),
                    "welfare": welfare_schedule_snapshot(flags),
                },
                "running": {
                    "all": running.any(),
                    "vehicle": running.vehicle,
                    "change": running.change,
                    "checkin": running.checkin,
                    "welfare": running.welfare,
                },
                "logs": logs,
                "display": env.get("NIO_TRAY_DISPLAY"),
                "orders": read_json_file(&self.orders_dir(request).join("change.json")).and_then(|change| {
                    change.pointer("/resultData/data")?.as_array().map(Vec::len)
                }),
            }),
        ))
    }

    /// The layout belongs to the signed-in account: `profiles/<profile>/card-layout.json`.
    fn card_layout_path(&self, request: &WorkspaceRequest) -> PathBuf {
        match request.scope {
            Some(_) => self
                .account_and_data_dirs(request)
                .0
                .join("card-layout.json"),
            None => self.card_layout_file.clone(),
        }
    }

    fn handle_card_layout(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/card-layout" {
            return None;
        }
        let layout_file = self.card_layout_path(request);
        if request.method == "GET" {
            // Before a first save for this account, show the layout kept beside the data root.
            let body = [&layout_file, &self.card_layout_file]
                .into_iter()
                .find_map(|path| read_json_file(path))
                .unwrap_or_else(|| json!({}));
            return Some(json_response(200, body));
        }
        if request.method == "PUT" {
            if request.body.len() > 64 * 1024 {
                return Some(json_response(
                    413,
                    json!({"ok": false, "error": "请求体过大"}),
                ));
            }
            let Ok(value) = serde_json::from_slice::<Value>(&request.body) else {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "invalid_body"}),
                ));
            };
            if !value.is_object() {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "invalid_body"}),
                ));
            }
            if let Some(parent) = layout_file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let bytes = serde_json::to_vec(&value).unwrap_or_default();
            if nio_auth::write_private_atomic(&layout_file, &bytes).is_err() {
                return Some(json_response(
                    500,
                    json!({"ok": false, "error": "保存失败"}),
                ));
            }
            return Some(json_response(200, json!({"ok": true})));
        }
        None
    }

    fn change_job(&self, request: &WorkspaceRequest) -> crate::change::ChangeJob {
        let files_dir = self.orders_dir(request);
        let account = request
            .scope
            .as_ref()
            .map(|scope| crate::change::ChangeAccount {
                profile: nio_core::canonical_profile(Some(scope.account_profile())).to_string(),
                vehicle_id: scope
                    .vehicle_id
                    .clone()
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| nio_core::DEFAULT_VEHICLE.to_string()),
            });
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let mut job = crate::change::ChangeJob::new(
            self.data_dir.clone(),
            files_dir,
            crate::change::job_env(&self.env_file),
            account,
            now_ms(),
        );
        job.log_dir = self.account_and_data_dirs(request).1;
        job.login = login;
        job
    }

    fn checkin_job(&self, request: &WorkspaceRequest) -> crate::checkin::CheckinJob {
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let (account_dir, data_dir) = self.account_and_data_dirs(request);
        let profile = request
            .scope
            .as_ref()
            .map(|scope| nio_core::canonical_profile(Some(scope.account_profile())).to_string());
        let submit = request.headers.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("x-nio-checkin") && value.trim() == "submit"
        });
        let mut job = crate::checkin::CheckinJob::new(
            account_dir,
            data_dir,
            self.data_dir.clone(),
            self.switches_for(request).env(),
            profile,
            now_ms(),
        );
        job.login = login;
        job.account = request.scope.as_ref().and_then(|s| s.account_title());
        job.submit = submit;
        job
    }

    /// The folder of the account and the one with the records of the car. The first is not always
    /// around the second: the records stay where they are when another account goes on with the car.
    fn account_and_data_dirs(&self, request: &WorkspaceRequest) -> (PathBuf, PathBuf) {
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        let account_dir = match (&request.scope, self.orders_dir(request).parent()) {
            (Some(_), Some(account_dir)) => account_dir.to_path_buf(),
            _ => data_dir.clone(),
        };
        (account_dir, data_dir)
    }

    /// The orders are read for a car, but they are those of the account.
    fn orders_dir(&self, request: &WorkspaceRequest) -> PathBuf {
        let Some(scope) = &request.scope else {
            return self.data_dir.clone();
        };
        let car = scope.vehicle_id.as_deref();
        crate::vehicle_extra::resolve_extra_data_dir(&self.data_dir, scope.account_profile(), car)
    }

    fn monthly_report_job(&self, request: &WorkspaceRequest) -> crate::monthly_report::Job {
        let env = crate::change::job_env(&self.env_file);
        let (account_dir, _) = self.account_and_data_dirs(request);
        let scope = request.scope.clone().unwrap_or_default();
        let own = match scope.own_cars.is_empty() {
            true => scope.cars.clone(),
            false => scope.own_cars.clone(),
        };
        let cars = own.into_iter().map(|car| (car.id, car.name)).collect();
        crate::monthly_report::Job {
            account: scope.account_title(),
            db_dir: self.data_dir.clone(),
            account_dir,
            profile: scope.account_profile().to_string(),
            vehicle_id: scope.vehicle_id,
            cars,
            options: crate::vehicle_alerts::DispatchOptions::from_lookup(|key| {
                env.get(key).cloned()
            }),
        }
    }

    fn welfare_job(&self, request: &WorkspaceRequest) -> crate::welfare::WelfareJob {
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let (account_dir, data_dir) = self.account_and_data_dirs(request);
        let profile = request
            .scope
            .as_ref()
            .map(|scope| nio_core::canonical_profile(Some(scope.account_profile())).to_string());
        let mut job = crate::welfare::WelfareJob::new(
            account_dir,
            data_dir,
            self.data_dir.clone(),
            self.switches_for(request).env(),
            profile,
            now_ms(),
        );
        job.login = login;
        job.account = request.scope.as_ref().and_then(|s| s.account_title());
        job
    }

    fn stock_watch_job(&self, request: &WorkspaceRequest) -> crate::stock_watch::StockWatchJob {
        let (_, data_dir) = self.account_and_data_dirs(request);
        let env = crate::change::job_env(&self.env_file);
        let notices = self.data_dir.join(nio_api::NOTICES_FILE);
        crate::stock_watch::StockWatchJob::new(data_dir, notices, self.env_file.clone(), env)
    }

    fn handle_stock_watch(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        let path = request.path.as_str();
        let method = request.method.as_str();
        let is_stock_path = matches!(
            path,
            "/api/stock-watch"
                | "/api/stock-watch/check"
                | "/api/stock-watch/auth"
                | "/api/stock-watch/poll-sec"
                | "/api/stock-watch/ack-alert"
        );
        if !is_stock_path && path != "/data/stock-watch.json" {
            return None;
        }
        if path == "/data/stock-watch.json" {
            if method != "GET" {
                return Some(json_response(
                    405,
                    json!({"ok": false, "error": "method_not_allowed"}),
                ));
            }
            let (_, data_dir) = self.account_and_data_dirs(request);
            let file = crate::stock_watch::stock_watch_file(&data_dir);
            return Some(match std::fs::read(&file) {
                Ok(body) => WorkspaceResponse {
                    status: 200,
                    content_type: "application/json; charset=utf-8".to_string(),
                    body,
                },
                Err(_) => json_response(404, json!({"ok": false, "error": "not_found"})),
            });
        }
        let expected = match path {
            "/api/stock-watch" => "GET",
            "/api/stock-watch/check" | "/api/stock-watch/ack-alert" => "POST",
            "/api/stock-watch/auth" | "/api/stock-watch/poll-sec" => "PUT",
            _ => return None,
        };
        if method != expected {
            return Some(json_response(
                405,
                json!({"ok": false, "error": "method_not_allowed"}),
            ));
        }
        if path == "/api/stock-watch" {
            let job = self.stock_watch_job(request);
            return Some(json_response(
                200,
                serde_json::to_value(crate::stock_watch::load_state(&job)).unwrap_or(Value::Null),
            ));
        }
        if path == "/api/stock-watch/ack-alert" {
            let job = self.stock_watch_job(request);
            let target_id = (request.body.len() <= crate::stock_watch::max_body_bytes())
                .then(|| serde_json::from_slice::<Value>(&request.body).ok())
                .flatten()
                .and_then(|body| body.get("id").and_then(Value::as_str).map(str::to_string));
            return Some(json_response(
                200,
                serde_json::to_value(crate::stock_watch::ack_alert(&job, target_id.as_deref()))
                    .unwrap_or(Value::Null),
            ));
        }
        if path == "/api/stock-watch/auth" || path == "/api/stock-watch/poll-sec" {
            if request.body.len() > crate::stock_watch::max_body_bytes() {
                return Some(json_response(
                    413,
                    json!({"ok": false, "error": "请求体过大"}),
                ));
            }
            let raw = String::from_utf8_lossy(&request.body);
            let trimmed = raw.trim();
            let body: Value = if trimmed.is_empty() {
                json!({})
            } else {
                match serde_json::from_str(trimmed) {
                    Ok(value) => value,
                    Err(err) => {
                        return Some(json_response(
                            400,
                            json!({"ok": false, "error": err.to_string()}),
                        ))
                    }
                }
            };
            let job = self.stock_watch_job(request);
            if body.is_null() {
                let field = if path == "/api/stock-watch/auth" {
                    "cookie"
                } else {
                    "pollSec"
                };
                return Some(json_response(
                    400,
                    json!({
                        "ok": false,
                        "error": format!("Cannot read properties of null (reading '{field}')"),
                    }),
                ));
            }
            if path == "/api/stock-watch/auth" {
                let cookie = body.get("cookie").and_then(Value::as_str);
                let token = body.get("token").and_then(Value::as_str);
                if let Err(error) = crate::stock_watch::save_auth(&job, cookie, token) {
                    return Some(json_response(400, json!({"ok": false, "error": error})));
                }
                return Some(json_response(
                    200,
                    json!({
                        "ok": true,
                        "state": serde_json::to_value(crate::stock_watch::load_state(&job))
                            .unwrap_or(Value::Null),
                    }),
                ));
            }
            let poll_sec = match crate::stock_watch::save_poll_sec(&job, body.get("pollSec")) {
                Ok(poll_sec) => poll_sec,
                Err(error) => {
                    return Some(json_response(400, json!({"ok": false, "error": error})))
                }
            };
            crate::stock_watch::reschedule_stock_watch(poll_sec);
            return Some(json_response(
                200,
                json!({
                    "ok": true,
                    "pollSec": poll_sec,
                    "state": serde_json::to_value(crate::stock_watch::load_state(&job))
                        .unwrap_or(Value::Null),
                }),
            ));
        }
        None
    }

    fn trigger_target(&self, request: &WorkspaceRequest) -> Option<&'static str> {
        if request.method != "POST" {
            return None;
        }
        match request.path.as_str() {
            "/trigger" | "/api/fetch-now" => Some("all"),
            "/trigger/vehicle" | "/api/fetch-vehicle" => Some("vehicle"),
            "/trigger/change" | "/api/fetch-change" => Some("change"),
            "/trigger/checkin" | "/api/fetch-checkin" => Some("checkin"),
            _ => None,
        }
    }

    async fn execute_trigger(
        target: &'static str,
        job: Option<crate::change::ChangeJob>,
        checkin: Option<crate::checkin::CheckinJob>,
        vehicle_id: Option<String>,
    ) -> WorkspaceResponse {
        let flags = triggers();
        if target == "all" || target == "vehicle" {
            flags.want_vehicle(vehicle_id.as_deref());
        }
        if let Some(job) = job {
            return match crate::change::trigger_change(job).await {
                Ok(_) => json_response(200, json!({"ok": true, "target": target, "at": now_ms()})),
                Err(err) => json_response(
                    500,
                    json!({"ok": false, "target": target, "error": err.message}),
                ),
            };
        }
        if let Some(job) = checkin {
            return match crate::checkin::trigger_checkin(job).await {
                Ok(_) => json_response(200, json!({"ok": true, "target": target, "at": now_ms()})),
                Err(err) => json_response(
                    500,
                    json!({"ok": false, "target": target, "error": err.message}),
                ),
            };
        }
        json_response(200, json!({"ok": true, "target": target, "at": now_ms()}))
    }

    fn handle_fetch_log(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/fetch-log" && request.path != "/fetch-log" {
            return None;
        }
        let flags = triggers();
        let running = rust_running(flags);
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        let schedule = json!({
            "vehicle": slot_schedule_snapshot(&flags.vehicle_schedule),
            "change": slot_schedule_snapshot(&flags.change_schedule),
            "checkin": slot_schedule_snapshot(&flags.checkin_schedule),
            "stock_watch": stock_watch_schedule_snapshot(flags),
            "welfare": welfare_schedule_snapshot(flags),
        });
        let running = json!({
            "all": running.any(),
            "vehicle": running.vehicle,
            "change": running.change,
            "checkin": running.checkin,
            "stock_watch": running.stock_watch,
            "welfare": running.welfare
        });
        let mut query = url::form_urlencoded::parse(request.query.as_bytes());
        let brief = query.any(|(name, value)| name == "brief" && value == "1");
        Some(json_response(
            200,
            crate::fetch_log::snapshot(&data_dir, schedule, running, brief),
        ))
    }
}

/// Files Node keeps in `getAccountDir()`, shared by all vehicles of one account.
fn is_account_file(name: &str) -> bool {
    matches!(
        name,
        "checkin.json" | "checkin-history.json" | "last-fetch-checkin.json" | "welfare.json"
    )
}

/// Kept for the account that ordered, see `ChangeJob::files_dir`.
fn is_order_file(name: &str) -> bool {
    matches!(
        name,
        "change.json"
            | "last-fetch-change.json"
            | "change-ledger.json"
            | "change-ledger-state.json"
    )
}

/// A car that left before the app was there has no list of its own; its orders are in the store.
fn orders_of_former(
    db_dir: &Path,
    request: &WorkspaceRequest,
    status: u16,
) -> Option<WorkspaceResponse> {
    let scope = request.scope.as_ref()?;
    let car = scope.vehicle_id.as_deref()?;
    if status != 404 || scope.until.is_none() {
        return None;
    }
    let orders = Store::open_data_dir(db_dir).ok()?;
    let orders = orders.orders_naming(car).ok()?;
    let list = json!({"data": orders, "total": orders.len(), "hasMore": false});
    let found = json!({"resultCode": "success", "resultDesc": "", "resultData": list});
    (!orders.is_empty()).then(|| json_response(200, found))
}

/// The orders with those that other accounts made for this car, with what the benefits covered and how
/// workshop visits ended; `None` to send them as they are.
fn with_payments(db_dir: &Path, request: &WorkspaceRequest, body: &[u8]) -> Option<Vec<u8>> {
    let scope = request.scope.as_ref()?;
    let account = scope.account_profile();
    let mut change: Value = serde_json::from_slice(body).ok()?;
    let orders = change.pointer_mut("/resultData/data")?.as_array_mut()?;
    let store = Store::open_data_dir(db_dir).ok()?;
    if let Some(car) = &scope.vehicle_id {
        for order in store.orders_elsewhere(account, car).ok()? {
            if !orders.iter().any(|own| own["orderNo"] == order["orderNo"]) {
                orders.push(order);
            }
        }
    }
    store.add_payments(account, orders).ok()?;
    store.add_visit_ends(orders).ok()?;
    let count = orders.len();
    if change
        .pointer("/resultData/total")
        .is_some_and(Value::is_number)
    {
        change["resultData"]["total"] = json!(count);
    }
    serde_json::to_vec(&change).ok()
}

fn handle_data(
    account_dir: &std::path::Path,
    data_dir: &std::path::Path,
    orders_dir: &std::path::Path,
    request: &WorkspaceRequest,
) -> Option<WorkspaceResponse> {
    if !request.path.starts_with("/data/") {
        return None;
    }
    if request.method != "GET" {
        return Some(json_response(
            405,
            json!({"ok": false, "error": "method_not_allowed"}),
        ));
    }
    if !nio_api::data_file_allowed(&request.path) {
        return Some(json_response(404, json!({})));
    }
    let name = request.path.trim_start_matches("/data/");
    if request.scope.is_some() {
        // Signed in: only this vehicle's (or account's) own file, never another vehicle's.
        let dir = if is_account_file(name) {
            account_dir
        } else if is_order_file(name) {
            orders_dir
        } else {
            data_dir
        };
        if name == "checkin.json" {
            if let Some(today) = crate::checkin::todays_checkin(dir, crate::checkin::now_ms()) {
                return Some(json_response(200, today));
            }
        }
        return Some(match std::fs::read(dir.join(name)) {
            Ok(body) => WorkspaceResponse {
                status: 200,
                content_type: "application/json; charset=utf-8".to_string(),
                body,
            },
            Err(_) => json_response(404, json!({})),
        });
    }
    if let Ok(bytes) = std::fs::read(data_dir.join(name)) {
        return Some(WorkspaceResponse {
            status: 200,
            content_type: "application/json; charset=utf-8".to_string(),
            body: bytes,
        });
    }
    // Account- and vehicle-scoped files live under profiles/<profile>/[vehicleId]/.
    // Pick the most recently modified copy when several profiles or vehicles exist.
    let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    let profile_roots: Vec<std::path::PathBuf> = [
        data_dir.parent().map(|p| p.join("profiles")),
        Some(data_dir.join("profiles")),
    ]
    .into_iter()
    .flatten()
    .collect();
    for profiles_root in profile_roots {
        let Ok(profiles) = std::fs::read_dir(&profiles_root) else {
            continue;
        };
        for profile in profiles.flatten() {
            if let Ok(entries) = std::fs::read_dir(profile.path()) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let candidate = if path.is_dir() {
                        path.join(name)
                    } else if path.file_name().and_then(|v| v.to_str()) == Some(name) {
                        path.clone()
                    } else {
                        continue;
                    };
                    if let Ok(meta) = std::fs::metadata(&candidate) {
                        if let Ok(modified) = meta.modified() {
                            if newest.as_ref().is_none_or(|(at, _)| modified > *at) {
                                newest = Some((modified, candidate));
                            }
                        }
                    }
                }
            }
        }
    }
    match newest.and_then(|(_, path)| std::fs::read(path).ok()) {
        Some(bytes) => Some(WorkspaceResponse {
            status: 200,
            content_type: "application/json; charset=utf-8".to_string(),
            body: bytes,
        }),
        None => Some(json_response(404, json!({}))),
    }
}

/// The name of a place. Where the car has stood it is kept with its records, so that nobody has to
/// ask for it again.
async fn handle_geocode(
    request: &WorkspaceRequest,
    env_file: &Path,
    db_dir: &Path,
) -> Option<WorkspaceResponse> {
    if request.path != "/api/geocode/reverse" || request.method != "GET" {
        return None;
    }
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(request.query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let get = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let (Some(lat), Some(lng)) = (
        get("lat").and_then(|v| v.parse::<f64>().ok()),
        get("lng").and_then(|v| v.parse::<f64>().ok()),
    ) else {
        return Some(json_response(
            400,
            json!({"ok": false, "error": "invalid_lat_lng"}),
        ));
    };
    if !lat.is_finite() || !lng.is_finite() {
        return Some(json_response(
            400,
            json!({"ok": false, "error": "invalid_lat_lng"}),
        ));
    }
    let (provider, answer) = look_up_address(env_file, lat, lng).await;
    if let (Ok(name), Some(scope)) = (&answer, &request.scope) {
        if let Err(err) = keep_name(scope, db_dir, (lat, lng), name) {
            eprintln!("[nio-mated] 地名保存失败: {err}");
        }
    }
    Some(match answer {
        Ok(address) => json_response(
            200,
            json!({"ok": true, "provider": provider, "address": address}),
        ),
        // An answer as well: the next place can be asked for.
        Err(message @ (GAODE_NO_NAME | OSM_NO_NAME)) => json_response(
            404,
            json!({"ok": false, "error": "no_name", "message": message}),
        ),
        Err(message) => json_response(
            502,
            json!({"ok": false, "error": format!("{provider}_geocode_failed"), "message": message}),
        ),
    })
}

/// Coordinates are GCJ-02. Only for a place where the chosen car has stood.
fn keep_name(
    scope: &nio_api::server::WorkspaceScope,
    db_dir: &Path,
    (lat, lng): (f64, f64),
    name: &str,
) -> nio_store::Result<()> {
    if let Some(car) = &scope.vehicle_id {
        let (lat, lng) = nio_fetch::map_coords_from_gcj02(lat, lng);
        let name = name.to_string();
        let place = PlaceName { lat, lng, name };
        let store = Store::open_data_dir(db_dir)?;
        store.save_visited_name(&scope.profile, car, place, now_ms())?;
    }
    Ok(())
}

/// Coordinates are GCJ-02.
async fn look_up_address(
    env_file: &Path,
    lat: f64,
    lng: f64,
) -> (&'static str, Result<String, &'static str>) {
    let key = crate::change::job_env(env_file)
        .remove("NIO_AMAP_WEB_SERVICE_KEY")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    match key {
        Some(key) => ("amap", ask_gaode(&key, lat, lng).await),
        None => ("osm", ask_openstreetmap(lat, lng).await),
    }
}

/// The switch for every place looked up in the background.
pub(crate) fn place_lookups_on(env_file: &Path) -> bool {
    let setting = crate::change::job_env(env_file).remove("NIO_PLACE_NAMES");
    setting.is_none_or(|value| value.trim() != "0")
}

/// Looks up the name of one parking spot that has none yet, of any car; called every few minutes.
/// After a failure the same spot is tried again the next time.
pub(crate) async fn name_next_place(
    store: &Store,
    env_file: &Path,
    profile: &str,
    cars: &[String],
    now: i64,
) {
    let unnamed = cars.iter().find_map(|car| {
        let keeper = store.keeper(profile, car).ok()?;
        let place = store.next_unnamed_place(&keeper, car, now).ok()??;
        Some((keeper, car, place))
    });
    let Some((keeper, car, (lat, lng))) = unnamed else {
        return;
    };
    let (gcj_lat, gcj_lng) = nio_fetch::map_coords_to_gcj02(lat, lng);
    let name = match look_up_address(env_file, gcj_lat, gcj_lng).await.1 {
        Ok(name) => name,
        // Remembered as well, or this spot would be asked for again and again.
        Err(GAODE_NO_NAME | OSM_NO_NAME) => String::new(),
        Err(_) => return,
    };
    let _ = store.save_place_name(&keeper, car, PlaceName { lat, lng, name }, now);
}

const GAODE_NO_NAME: &str = "高德没有这个位置的地名";
const OSM_NO_NAME: &str = "OpenStreetMap 没有这个位置的地名";

async fn get_place_json(url: &str) -> Result<Value, reqwest::Error> {
    // OpenStreetMap requires the real name of the app and refuses made-up browsers.
    let client = reqwest::Client::builder()
        .user_agent("NIO-Mate (+https://github.com/icekale/nio-mate)")
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let response = client.get(url).send().await?.error_for_status()?;
    response.json().await
}

async fn ask_gaode(key: &str, lat: f64, lng: f64) -> Result<String, &'static str> {
    let url = format!(
        "https://restapi.amap.com/v3/geocode/regeo?key={key}&location={lng:.6},{lat:.6}&extensions=base&output=json"
    );
    match get_place_json(&url).await {
        Ok(body) => gaode_address(&body),
        Err(_) => Err("无法连接高德，请稍后重试"),
    }
}

/// Free and without a key, but at most one request per second:
/// https://operations.osmfoundation.org/policies/nominatim/
async fn ask_openstreetmap(lat: f64, lng: f64) -> Result<String, &'static str> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    let (lat, lng) = nio_fetch::map_coords_from_gcj02(lat, lng);
    let url = format!(
        "https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat:.6}&lon={lng:.6}&zoom=18&accept-language=zh-CN"
    );
    let answer = get_place_json(&url).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    match answer {
        Ok(body) => osm_address(&body).ok_or(OSM_NO_NAME),
        Err(err) if err.is_status() => Err("OpenStreetMap 暂时拒绝了查询，请稍后重试"),
        Err(_) => Err("无法连接 OpenStreetMap，请稍后重试"),
    }
}

/// OpenStreetMap lists the smallest place first; Chinese addresses start with the province.
fn osm_address(body: &Value) -> Option<String> {
    let postcode = body.pointer("/address/postcode").and_then(Value::as_str);
    let country = body.pointer("/address/country").and_then(Value::as_str);
    let mut parts: Vec<&str> = body["display_name"]
        .as_str()?
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty() && Some(*part) != postcode)
        .collect();
    if parts.len() > 1 && parts.last().copied() == country {
        parts.pop();
    }
    parts.reverse();
    Some(parts.concat()).filter(|address| !address.is_empty())
}

/// The address in Gaode's answer, or what the user can do about its refusal.
/// Codes: https://lbs.amap.com/api/webservice/guide/tools/info
fn gaode_address(body: &Value) -> Result<String, &'static str> {
    if body["status"] == "1" {
        let address = body.pointer("/regeocode/formatted_address");
        let address = address.and_then(Value::as_str).map(str::trim);
        return match address.filter(|value| !value.is_empty()) {
            Some(address) => Ok(address.to_string()),
            None => Err(GAODE_NO_NAME),
        };
    }
    Err(match body["infocode"].as_str().unwrap_or("") {
        "10001" | "10013" => "高德 Key 不正确或已删除，请检查「地图 API」设置",
        "10009" => "高德 Key 的类型不对，请添加服务平台为「Web 服务」的 Key",
        "10005" => "高德 Key 设置了 IP 白名单，不允许这台设备查询",
        "10007" => "高德 Key 开启了数字签名，请在高德控制台关闭",
        "10003" | "10044" | "10045" => "高德查询额度已用完，请到高德控制台查看",
        "10004" | "10014" | "10019" | "10020" | "10021" => "查询太频繁，请稍后重试",
        _ => "高德拒绝了查询，请稍后重试",
    })
}

/// The id of a car becomes the name of a folder.
fn is_folder_name(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    !id.is_empty() && id.bytes().all(plain)
}

fn remove_folder(folder: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(folder) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("文件夹没有删除：{err}"))
        }
        _ => Ok(()),
    }
}

/// Removes this folder. What another account needs of it stays: the folders of these cars.
fn empty_folder(folder: &Path, cars: &BTreeSet<String>) -> Result<(), String> {
    if !cars
        .iter()
        .any(|car| is_folder_name(car) && folder.join(car).exists())
    {
        return remove_folder(folder);
    }
    let failed = |err: std::io::Error| format!("文件夹没有删除：{err}");
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| cars.contains(name))
        {
            continue;
        }
        match entry.file_type().map_err(failed)?.is_dir() {
            true => remove_folder(&entry.path())?,
            false => std::fs::remove_file(entry.path()).map_err(failed)?,
        }
    }
    Ok(())
}

/// Asks NIO what a station holds right now: one the car has been to, by its name, or any other by
/// its number on the map.
async fn station_live(
    request: &WorkspaceRequest,
    data_dir: &Path,
) -> Result<crate::stations::StationLive, String> {
    let scope = request.scope.clone().unwrap_or_default();
    let (Some(login), Some(vehicle)) = (scope.login, scope.vehicle_id) else {
        return Err("请先登录蔚来账号".to_string());
    };
    let asked = |name: &str| {
        url::form_urlencoded::parse(request.query.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if let Some(number) = asked("number") {
        if !crate::stations::is_swap_number(&number) {
            return Err("没有指明是哪座站".to_string());
        }
        let transport = nio_fetch::ReqwestTransport::new()?;
        return crate::stations::numbered_station_live(
            &transport,
            login,
            &vehicle,
            &number,
            now_ms(),
        )
        .await;
    }
    let station = asked("station").unwrap_or_default();
    let known = Store::open_data_dir(data_dir)
        .and_then(|store| store.swap_archive(&scope.profile, &vehicle))
        .is_ok_and(|archive| archive.stations.iter().any(|known| known.name == station));
    if !known {
        return Err("没有在这座站换过电".to_string());
    }
    let transport = nio_fetch::ReqwestTransport::new()?;
    crate::stations::station_live(&transport, login, &vehicle, &station, now_ms()).await
}

impl WorkspaceHandler for DaemonWorkspace {
    fn is_paused(&self, vehicle_id: &str) -> bool {
        nio_fetch::poll::car_paused(&crate::change::job_env(&self.env_file), vehicle_id)
    }

    fn companions(
        &self,
        profiles: &[String],
        current: &BTreeSet<String>,
    ) -> Vec<nio_store::companions::Companion> {
        self.inner.companions(profiles, current)
    }

    fn earlier_accounts(
        &self,
        listed: &[(String, String)],
        current: &BTreeSet<String>,
    ) -> Result<Vec<EarlierAccount>, String> {
        self.inner.earlier_accounts(listed, current)
    }

    /// The files first: the account stays in the list until everything else is gone.
    fn delete_account(&self, account: &EarlierAccount) -> Result<(), String> {
        let brands = account.shared.then(|| account.brands());
        // An older copy of the records of a car in use is listed and goes.
        let listed = |id: &String| account.cars.iter().any(|car| car.id == *id);
        let spared: BTreeSet<_> = account
            .in_use
            .iter()
            .filter(|id| !listed(id))
            .cloned()
            .collect();
        if crate::accounts::at_work(&account.profile, brands.as_ref(), &spared) {
            return Err("刚才还在读取这个账号的数据，请过几分钟再删除".to_string());
        }
        let root = self.data_dir.parent().unwrap_or(&self.data_dir);
        for profiles in [root.join("profiles"), self.data_dir.join("profiles")] {
            let own = profiles.join(&account.profile);
            if !account.shared {
                empty_folder(&own, &spared)?;
                continue;
            }
            for car in account.cars.iter().filter(|car| is_folder_name(&car.id)) {
                remove_folder(&own.join(&car.id))?;
            }
            let files = [
                ("onvo", crate::welfare::ONVO_FILE),
                ("firefly", crate::welfare::FIREFLY_FILE),
            ];
            for (_, file) in files.iter().filter(|(b, _)| account.brands().contains(*b)) {
                let _ = std::fs::remove_file(own.join(file));
            }
        }
        let queue = std::env::var("NIO_DESKTOP_NOTIFY_FILE").map(PathBuf::from);
        let queue = queue.unwrap_or_else(|_| self.data_dir.join(nio_api::NOTICES_FILE));
        let cars = account.cars.iter();
        let cars: Vec<_> = cars
            .map(|car| nio_auth::vehicle_key(&account.profile, &car.id))
            .collect();
        crate::vehicle_alerts::forget_notices(&queue, &cars)?;
        self.inner.delete_account(account)
    }

    fn answer(
        &self,
        asked: nio_api::mcp::Asked,
    ) -> Pin<Box<dyn Future<Output = nio_api::mcp::Answered> + Send>> {
        self.inner.answer(asked)
    }

    fn home_cars(
        &self,
        scope: nio_api::WorkspaceScope,
        places: bool,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Value>, String>> + Send>> {
        let (db_dir, env_file) = (self.data_dir.clone(), self.env_file.clone());
        let work = move || {
            let env = crate::change::job_env(&env_file);
            crate::home_assistant::cars(&db_dir, &env, &scope, places, now_ms())
        };
        Box::pin(async move {
            let done = tokio::task::spawn_blocking(work).await;
            done.unwrap_or_else(|_| Err("读取车况失败".into()))
        })
    }

    fn has_records(&self) -> bool {
        // Settings can hold passwords and tokens before there is any record.
        let root = self.data_dir.parent().unwrap_or(&self.data_dir);
        let set_up = [
            root.join("profiles"),
            root.join(crate::auto_backup::FILE),
            self.env_file.clone(),
        ];
        set_up.iter().any(|path| path.exists()) || self.inner.has_records()
    }

    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        if let Some(response) = self.handle_vehicle_photos(&request) {
            return Box::pin(async move { response });
        }
        if request.path.starts_with("/api/car-images/") {
            let data_dir = self.data_dir.clone();
            return Box::pin(async move {
                crate::car_images::handle(&request, &data_dir)
                    .await
                    .unwrap_or_else(|| json_response(404, json!({})))
            });
        }
        if request.path == "/api/auth-slots" || request.path == "/api/quick-auth" {
            let ctx = self.quick_auth_context(&request);
            return Box::pin(async move {
                crate::quick_auth::handle(&request, &ctx)
                    .await
                    .unwrap_or_else(|| json_response(404, json!({})))
            });
        }
        if let Some(response) = self.handle_config(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_backup(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_storage_files(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_tray(&request) {
            return Box::pin(async move { response });
        }
        if request.path == "/api/import-progress" {
            let response = self.import_progress(&request);
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_card_layout(&request) {
            return Box::pin(async move { response });
        }
        if request.path == "/api/stock-watch/check" {
            if request.method != "POST" {
                return Box::pin(async {
                    json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                });
            }
            if crate::stock_watch::is_running() {
                return Box::pin(async {
                    json_response(409, json!({"ok": false, "error": "库存检查进行中"}))
                });
            }
            let target_id = url::form_urlencoded::parse(request.query.as_bytes())
                .find(|(key, _)| key == "id")
                .map(|(_, value)| value.into_owned());
            let job = self.stock_watch_job(&request);
            return Box::pin(async move {
                match crate::stock_watch::trigger_stock_watch(job, target_id).await {
                    Ok(state) => {
                        json_response(200, serde_json::to_value(state).unwrap_or(Value::Null))
                    }
                    Err(error) => json_response(500, json!({"ok": false, "error": error})),
                }
            });
        }
        if let Some(response) = self.handle_stock_watch(&request) {
            return Box::pin(async move { response });
        }
        if request.path == "/api/station-live" {
            let data_dir = self.data_dir.clone();
            return Box::pin(async move {
                if request.method != "GET" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                match station_live(&request, &data_dir).await {
                    Ok(live) => json_response(200, json!({"ok": true, "live": live})),
                    Err(error) => json_response(502, json!({"ok": false, "error": error})),
                }
            });
        }
        if crate::station_map::PATHS.contains(&request.path.as_str()) {
            return Box::pin(async move {
                if request.method != "GET" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let transport = match nio_fetch::ReqwestTransport::new() {
                    Ok(transport) => transport,
                    Err(error) => return json_response(500, json!({"ok": false, "error": error})),
                };
                match crate::station_map::answer(&transport, &request.path, &request.query).await {
                    Ok(mut body) => {
                        body["ok"] = json!(true);
                        json_response(200, body)
                    }
                    Err((status, error)) => {
                        json_response(status, json!({"ok": false, "error": error}))
                    }
                }
            });
        }
        if request.path == "/api/monthly-report" {
            let job = self.monthly_report_job(&request);
            return Box::pin(async move {
                if request.method != "POST" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                match crate::monthly_report::send_now(&job, now_ms()).await {
                    Ok(body) => json_response(200, body),
                    Err(error) => json_response(400, json!({"ok": false, "error": error})),
                }
            });
        }
        if request.path == "/api/welfare" || request.path == "/api/welfare/refresh" {
            let is_snapshot = request.path == "/api/welfare";
            let method = request.method.clone();
            let (account_dir, _) = self.account_and_data_dirs(&request);
            let login = request
                .scope
                .as_ref()
                .and_then(|scope| scope.login.as_ref());
            let brand = login.map(|login| login.brand).unwrap_or_default();
            let file_snapshot = crate::welfare::read_welfare_snapshot_of(&account_dir, brand);
            let job = (!is_snapshot && method == "POST").then(|| self.welfare_job(&request));
            return Box::pin(async move {
                if is_snapshot {
                    if method != "GET" {
                        return json_response(
                            405,
                            json!({"ok": false, "error": "method_not_allowed"}),
                        );
                    }
                    return json_response(
                        200,
                        json!({"ok": true, "welfare": file_snapshot.unwrap_or(Value::Null)}),
                    );
                }
                if method != "POST" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let Some(job) = job else {
                    return json_response(500, json!({"ok": false, "error": "福利检查失败"}));
                };
                match crate::welfare::trigger_welfare(job).await {
                    Ok(welfare) => json_response(200, json!({"ok": true, "welfare": welfare})),
                    Err(error) => json_response(
                        400,
                        json!({
                            "ok": false,
                            "error": if error.trim().is_empty() { "福利检查失败".to_string() } else { error },
                        }),
                    ),
                }
            });
        }
        if let Some(target) = self.trigger_target(&request) {
            let job = (target == "all" || target == "change").then(|| self.change_job(&request));
            let checkin = (target == "checkin").then(|| self.checkin_job(&request));
            let car = request
                .scope
                .as_ref()
                .and_then(|scope| scope.vehicle_id.clone());
            return Box::pin(async move { Self::execute_trigger(target, job, checkin, car).await });
        }
        if let Some(response) = self.handle_fetch_log(&request) {
            return Box::pin(async move { response });
        }
        let inner = self.inner.clone();
        let env_file = self.env_file.clone();
        let (account_dir, data_dir) = self.account_and_data_dirs(&request);
        let orders_dir = self.orders_dir(&request);
        let db_dir = self.data_dir.clone();
        Box::pin(async move {
            if let Some(response) = handle_geocode(&request, &env_file, &db_dir).await {
                return response;
            }
            if let Some(mut response) = handle_data(&account_dir, &data_dir, &orders_dir, &request)
            {
                if request.path == "/data/change.json" {
                    if let Some(orders) = orders_of_former(&db_dir, &request, response.status) {
                        response = orders;
                    }
                }
                if request.path == "/data/change.json" && response.status == 200 {
                    if let Some(body) = with_payments(&db_dir, &request, &response.body) {
                        response.body = body;
                    }
                }
                return response;
            }
            inner.serve(request).await
        })
    }
}

#[cfg(test)]
mod checkin_job_tests {
    use super::*;
    use nio_auth::SavedLogin;
    use nio_store::Store;

    #[test]
    fn checkin_job_uses_scope_login_dirs_and_submit_header() {
        let root = std::env::temp_dir().join(format!("nio-ws-checkin-{}", nio_auth::random_uuid()));
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
        let ws = DaemonWorkspace::new_with_data_dir(
            Arc::new(StoreWorkspace::new(store, "p", "v")),
            root.join("config.env"),
            root.join("card-layout.json"),
            data.clone(),
        );
        let login = SavedLogin {
            token: "tok_session_1234567890".into(),
            expires_at: None,
            user_id: "user-1".into(),
            partition: None,
            device_id: "device-1".into(),
            profile: "profile-1".into(),
            cars: Vec::new(),
            vehicle_id: Some("vehicle-1".into()),
            brand: Default::default(),
            last_renewed_at: None,
        };
        let request = WorkspaceRequest {
            method: "POST".into(),
            path: "/api/fetch-checkin".into(),
            query: String::new(),
            headers: vec![("X-NIO-Checkin".into(), "submit".into())],
            body: Vec::new(),
            scope: Some(WorkspaceScope {
                profile: "profile-1".into(),
                vehicle_id: Some("vehicle-1".into()),
                cars: Vec::new(),
                login: Some(login),
                ..Default::default()
            }),
        };
        let job = ws.checkin_job(&request);
        assert!(job.active_session());
        assert!(job.submit);
        assert_eq!(job.profile.as_deref(), Some("profile-1"));
        assert_eq!(
            job.login.as_ref().map(|l| l.token.as_str()),
            Some("tok_session_1234567890")
        );
        assert_eq!(job.data_dir, root.join("profiles/profile-1/vehicle-1"));
        assert_eq!(job.account_dir, root.join("profiles/profile-1"));
        assert_eq!(job.db_dir, data);

        // Without the submit header the same request only queries.
        let mut query = request.clone();
        query.headers.clear();
        assert!(!ws.checkin_job(&query).submit);
        // Unscoped requests use the base data dir for both account and vehicle files.
        let mut unscoped = request.clone();
        unscoped.scope = None;
        let job = ws.checkin_job(&unscoped);
        assert!(!job.active_session());
        assert_eq!(job.account_dir, data);
        assert_eq!(job.data_dir, data);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod place_name_tests {
    use super::*;

    #[test]
    fn gaode_answers_become_an_address_or_a_reason() {
        let found =
            json!({"status": "1", "regeocode": {"formatted_address": " 浙江省杭州市示例区 "}});
        assert_eq!(gaode_address(&found).unwrap(), "浙江省杭州市示例区");
        // Gaode sends an empty list instead of text when it knows no address.
        let nowhere = json!({"status": "1", "regeocode": {"formatted_address": []}});
        assert!(gaode_address(&nowhere)
            .unwrap_err()
            .contains("没有这个位置"));
        let wrong_kind =
            json!({"status": "0", "info": "USERKEY_PLAT_NOMATCH", "infocode": "10009"});
        assert!(gaode_address(&wrong_kind).unwrap_err().contains("Web 服务"));
        assert!(gaode_address(&json!({"status": "0"})).is_err());
    }

    #[test]
    fn openstreetmap_answers_read_like_chinese_addresses() {
        let found = json!({
            "display_name": "示例街道, 示例区, 杭州市, 浙江省, 310000, 中国",
            "address": {"postcode": "310000", "country": "中国"}
        });
        assert_eq!(osm_address(&found).unwrap(), "浙江省杭州市示例区示例街道");
        assert_eq!(osm_address(&json!({"error": "Unable to geocode"})), None);
    }

    #[tokio::test]
    async fn a_place_without_coordinates_is_not_asked_about() {
        let dir = std::env::temp_dir().join(format!("nio-geocode-{}", nio_auth::random_uuid()));
        let ask = |query: &str| WorkspaceRequest {
            method: "GET".into(),
            path: "/api/geocode/reverse".into(),
            query: query.into(),
            headers: Vec::new(),
            body: Vec::new(),
            scope: None,
        };
        for query in ["", "lat=31.2", "lat=NaN&lng=121"] {
            let answer = handle_geocode(&ask(query), &dir.join("config.env"), &dir).await;
            assert_eq!(answer.unwrap().status, 400, "{query}");
        }
        assert!(!dir.exists(), "nothing is written");
    }

    #[test]
    fn a_name_that_was_asked_for_stays_with_the_car_that_stood_there() {
        let dir = std::env::temp_dir().join(format!("nio-keep-name-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        for (ts, state) in [(1, 2), (2, 2), (3, 1)] {
            let position = json!({
                "profile": "p", "vehicleId": "a", "ts": 1_790_000_000_000_i64 + ts * 3_600_000,
                "lat": 36.6, "lng": 117.0, "soc": 60, "mileage": 1000, "vehicleState": state,
            });
            let position = serde_json::from_value(position).unwrap();
            store.record_vehicle_log(&position).unwrap();
        }
        let scope = |car: &str| nio_api::server::WorkspaceScope {
            profile: "p".into(),
            vehicle_id: Some(car.into()),
            ..Default::default()
        };
        // The page asks with the coordinates of Chinese maps.
        let here = nio_fetch::map_coords_to_gcj02(36.6, 117.0);
        keep_name(&scope("a"), &dir, here, "山东省济南市示例区").unwrap();
        keep_name(&scope("b"), &dir, here, "山东省济南市示例区").unwrap();
        let elsewhere = (here.0 + 0.1, here.1);
        keep_name(&scope("a"), &dir, elsewhere, "山东省德州市示例县").unwrap();
        let places = store.place_history("p", "a", now_ms()).unwrap().places;
        assert_eq!(places[0].address.as_deref(), Some("山东省济南市示例区"));
        let kept = |car| store.read_document("p", car, "place_names").unwrap();
        assert_eq!(kept("a").unwrap().as_array().unwrap().len(), 1);
        assert_eq!(kept("b"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
