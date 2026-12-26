use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceResponse};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCheckin {
    pub seq: u64,
    pub submit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingWelfare {
    pub seq: u64,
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
    pub vehicle_running: AtomicBool,
    pub vehicle_schedule: Mutex<SlotSchedule>,
    pub change_schedule: Mutex<SlotSchedule>,
    pub checkin_schedule: Mutex<SlotSchedule>,
    pub change: AtomicBool,
    pub change_running: AtomicBool,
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
}

impl Default for Triggers {
    fn default() -> Self {
        Self {
            vehicle: AtomicBool::new(false),
            vehicle_running: AtomicBool::new(false),
            vehicle_schedule: Mutex::default(),
            change_schedule: Mutex::default(),
            checkin_schedule: Mutex::default(),
            change: AtomicBool::new(false),
            change_running: AtomicBool::new(false),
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
    "NIO_CHECKIN_AUTO",
    "NIO_CHECKIN_RANDOM",
    "NIO_RADIO_CHECKIN_AUTO",
    "NIO_WELFARE_AUTO_COMPENSATE",
    "NIO_WELFARE_AUTO_CLAIM",
    "NIO_WELFARE_AUTO_CLAIM_CENTER",
    "NIO_WELFARE_AUTO_BROWSE",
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
    "NIO_NOTIFY_WEBHOOK",
    "NIO_CHECKIN_API_URL",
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
const MAP_ENV_KEYS: &[&str] = &[
    "NIO_AMAP_WEB_SERVICE_KEY",
    "NIO_AMAP_JS_KEY",
    "NIO_AMAP_JS_SECURITY_CODE",
];
const MASKED: &str = "••••••••";

fn masked_key(key: &str) -> bool {
    [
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
        let value = if raw.len() >= 2
            && ((raw.starts_with('"') && raw.ends_with('"'))
                || (raw.starts_with('\'') && raw.ends_with('\'')))
        {
            raw[1..raw.len() - 1].to_string()
        } else {
            raw.to_string()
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

pub(crate) fn apply_env_updates(content: &str, updates: &Map<String, Value>) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut lines: Vec<String> = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return line.to_string();
            }
            let Some(eq) = trimmed.find('=') else {
                return line.to_string();
            };
            if eq == 0 {
                return line.to_string();
            }
            let key = trimmed[..eq].trim();
            let Some(value) = updates.get(key).and_then(Value::as_str) else {
                return line.to_string();
            };
            seen.insert(key.to_string());
            let indent = &line[..line.len() - line.trim_start().len()];
            format!("{indent}{key}={}", format_env_value(value))
        })
        .collect();
    let mut appended = Vec::new();
    for (key, value) in updates {
        if !seen.contains(key) {
            if let Some(text) = value.as_str() {
                appended.push(format!("{key}={}", format_env_value(text)));
            }
        }
    }
    if !appended.is_empty() {
        let joined = lines.join("\n");
        let suffix = appended.join("\n");
        lines = vec![if joined.is_empty() {
            format!("{suffix}\n")
        } else {
            format!("{joined}\n{suffix}\n")
        }];
    }
    lines.join("\n")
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

/// Factory for active-session renewal hooks used by route-triggered jobs when the
/// scheduler is not running (`NIO_FETCH_ENABLED=0`). Wired in `build_daemon_state`.
pub type RenewHookFactory = Arc<dyn Fn(&str) -> crate::change::RenewHook + Send + Sync>;

#[derive(Clone)]
pub struct RenewProvider {
    factory: RenewHookFactory,
}

impl RenewProvider {
    pub fn new<F>(factory: F) -> Self
    where
        F: Fn(&str) -> crate::change::RenewHook + Send + Sync + 'static,
    {
        Self {
            factory: Arc::new(factory),
        }
    }

    pub fn hook(&self, profile: &str) -> crate::change::RenewHook {
        (self.factory)(profile)
    }
}

pub struct DaemonWorkspace {
    pub inner: Arc<StoreWorkspace>,
    pub env_file: PathBuf,
    /// Set when `config.env` lives in each profile's directory rather than at a fixed path.
    pub profiles_dir: Option<PathBuf>,
    pub card_layout_file: PathBuf,
    pub data_dir: PathBuf,
    pub sidecar_url: Option<String>,
    pub renew_provider: Arc<Mutex<Option<RenewProvider>>>,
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
    let content = std::fs::read_to_string(env_file).unwrap_or_default();
    for (key, value) in parse_env_file(&content) {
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

    /// Desktop layout keeps `config.env` at the user-data root instead of `profiles/<profile>/`.
    pub fn new_with_data_dir(
        inner: Arc<StoreWorkspace>,
        env_file: PathBuf,
        card_layout_file: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            inner,
            env_file,
            profiles_dir: None,
            card_layout_file,
            data_dir,
            sidecar_url: std::env::var("NIO_SIDECAR_HTTP_URL")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            renew_provider: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_profiles_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.profiles_dir = dir;
        self
    }

    /// `config.env` of the signed-in account, the same file the pollers read.
    fn env_file_for(&self, request: &WorkspaceRequest) -> PathBuf {
        match (&self.profiles_dir, request.scope.as_ref()) {
            (Some(dir), Some(scope)) => dir.join(&scope.profile).join("config.env"),
            _ => self.env_file.clone(),
        }
    }

    /// Shares the renewal slot with `build_daemon_state`, which fills it once the
    /// `AppState` (active session) exists.
    pub fn with_renew_slot(mut self, slot: Arc<Mutex<Option<RenewProvider>>>) -> Self {
        self.renew_provider = slot;
        self
    }

    fn attach_renew(
        &self,
        login: Option<&nio_auth::SavedLogin>,
        profile: Option<&str>,
        renew: &mut Option<crate::change::RenewHook>,
    ) {
        let Some(login) = login else {
            return;
        };
        let provider = self
            .renew_provider
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        let Some(provider) = provider else {
            return;
        };
        let profile = profile
            .filter(|value| !value.is_empty())
            .unwrap_or(login.profile.as_str());
        *renew = Some(provider.hook(profile));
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
            env_file: self.env_file_for(request),
            sidecar_url: self.sidecar_url.clone(),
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
        let env_file = self.env_file_for(request);
        let content = std::fs::read_to_string(&env_file).unwrap_or_default();
        let all = parse_env_file(&content);
        if path == "/config" && request.method == "GET" {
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
            return Some(json_response(200, Value::Object(body)));
        }
        let keys = match path {
            "/config/vehicle" => VEHICLE_ENV_KEYS,
            "/config/change" => CHANGE_ENV_KEYS,
            "/config/map" => MAP_ENV_KEYS,
            "/config/tray" => GENERAL_ENV_KEYS,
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
        let next = apply_env_updates(&content, &updates);
        if let Some(parent) = env_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if nio_auth::write_private_atomic(&env_file, next.as_bytes()).is_err() {
            return Some(json_response(
                500,
                json!({"ok": false, "error": "保存配置失败"}),
            ));
        }
        if path == "/config/change" {
            triggers().change.store(true, Ordering::SeqCst);
        }
        if path == "/config/vehicle" {
            crate::welfare::wake_welfare();
        }
        Some(json_response(
            200,
            json!({"ok": true, "updated": updates.keys().cloned().collect::<Vec<_>>()}),
        ))
    }

    fn backup_targets(&self, request: &WorkspaceRequest) -> Vec<(&'static str, PathBuf)> {
        let (account, data) = self.account_and_data_dirs(request);
        vec![
            ("vehicle.json", data.join("vehicle.json")),
            ("history.json", data.join("history.json")),
            ("last-fetch.json", data.join("last-fetch.json")),
            ("change.json", data.join("change.json")),
            (
                "last-fetch-change.json",
                data.join("last-fetch-change.json"),
            ),
            ("change-ledger.json", data.join("change-ledger.json")),
            (
                "change-ledger-state.json",
                data.join("change-ledger-state.json"),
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
            ("card-layout.json", self.card_layout_file.clone()),
            ("fetch-log.json", data.join("fetch-log.json")),
        ]
    }

    fn handle_backup(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/backup" {
            return None;
        }
        if request.method == "GET" {
            let mut files = Map::new();
            for (name, path) in self.backup_targets(request) {
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if meta.len() > 20_000_000 {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    files.insert(name.to_string(), value);
                }
            }
            return Some(json_response(
                200,
                json!({
                    "ok": true,
                    "format": "nio-mate-backup",
                    "version": 1,
                    "exportedAt": now_ms(),
                    "files": Value::Object(files)
                }),
            ));
        }
        if request.method == "POST" {
            if request.body.len() > 20_000_000 {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "备份文件过大"}),
                ));
            }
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
            let targets = self.backup_targets(request);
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
            if imported.is_empty() {
                return Some(json_response(
                    400,
                    json!({"ok": false, "error": "备份中没有可恢复的数据"}),
                ));
            }
            return Some(json_response(
                200,
                json!({"ok": true, "imported": imported}),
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
        push(
            "config.env",
            "主配置",
            &self.env_file_for(request),
            "config",
        );
        push(
            "card-layout.json",
            "卡片布局",
            &self.card_layout_file,
            "config",
        );
        for (name, path) in self.backup_targets(request) {
            if name == "card-layout.json" {
                continue;
            }
            push(name, "数据文件", &path, "data");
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
                "dataDir": self.data_dir.to_string_lossy(),
                "userDataDir": self.data_dir.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                "envFile": self.env_file_for(request).to_string_lossy(),
                "files": files
            }),
        ))
    }

    fn handle_tray(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/tray" || request.method != "GET" {
            return None;
        }
        let now = now_ms();
        let offset = nio_fetch::poll::shanghai_offset();
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        // Node `getAccountDir()`: parent of the scoped vehicle dir while a session is active.
        let account_dir = if request.scope.is_some() {
            data_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| data_dir.clone())
        } else {
            data_dir.clone()
        };
        let env = tray_env(&self.env_file_for(request));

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
                .and_then(Value::as_i64),
            status
                .and_then(|s| s.get("fota_status"))
                .and_then(|f| f.get("fota_status"))
                .and_then(Value::as_i64),
            now,
            offset,
        );

        let today = nio_core::local_day_key(now, offset);
        let raw_checkin = read_json_file(&account_dir.join("checkin.json")).unwrap_or(Value::Null);
        let checkin_today = raw_checkin
            .get("run_day")
            .and_then(Value::as_str)
            .filter(|day| *day == today)
            .map(|_| &raw_checkin);
        let welfare = read_welfare_snapshot(&account_dir);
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
        let welfare_at_raw = welfare
            .as_ref()
            .and_then(|w| w.get("at"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let welfare_checked_in_today = js_truthy(w_checkin.and_then(|c| c.get("checkedIn")))
            && welfare_at_raw
                .is_some_and(|at| at != 0.0 && nio_core::local_day_key(at as i64, offset) == today);
        let checked_in = match checkin_today.and_then(|c| c.get("checked_in")) {
            Some(v) if !v.is_null() => js_truthy(Some(v)),
            _ => welfare_checked_in_today,
        };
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
            .map(|s| serde_json::to_value(&s.cars).unwrap_or_else(|_| json!([])))
            .unwrap_or_else(|| json!([]));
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
                },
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
                "checkin": {
                    "checkedIn": checked_in,
                    "continuousDays": continuous_days,
                    "credit": credit,
                    "claimable": claimable_welfare + claimable_center,
                    "boxes": boxes,
                    "welfareAt": welfare_at,
                    "welfareError": welfare_error,
                },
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
            }),
        ))
    }

    fn handle_card_layout(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/card-layout" {
            return None;
        }
        if request.method == "GET" {
            let body = std::fs::read_to_string(&self.card_layout_file)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(text.trim()).ok())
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
            if let Some(parent) = self.card_layout_file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let bytes = serde_json::to_vec(&value).unwrap_or_default();
            if nio_auth::write_private_atomic(&self.card_layout_file, &bytes).is_err() {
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
        let files_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        let account = request
            .scope
            .as_ref()
            .map(|scope| crate::change::ChangeAccount {
                profile: nio_core::canonical_profile(Some(scope.profile.as_str())).to_string(),
                vehicle_id: scope
                    .vehicle_id
                    .clone()
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| nio_core::DEFAULT_VEHICLE.to_string()),
            });
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let profile = account.as_ref().map(|account| account.profile.clone());
        let mut job = crate::change::ChangeJob::new(
            self.data_dir.clone(),
            files_dir,
            crate::change::job_env(&self.env_file_for(request)),
            account,
            self.sidecar_url.clone(),
            now_ms(),
        );
        job.login = login;
        self.attach_renew(job.login.as_ref(), profile.as_deref(), &mut job.renew);
        job
    }

    fn checkin_job(&self, request: &WorkspaceRequest) -> crate::checkin::CheckinJob {
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        // Node `getAccountDir()`: parent of the vehicle data dir when a session is active.
        let account_dir = if request.scope.is_some() {
            data_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| data_dir.clone())
        } else {
            data_dir.clone()
        };
        let profile = request
            .scope
            .as_ref()
            .map(|scope| nio_core::canonical_profile(Some(scope.profile.as_str())).to_string());
        let submit = request.headers.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("x-nio-checkin") && value.trim() == "submit"
        });
        let mut job = crate::checkin::CheckinJob::new(
            account_dir,
            data_dir,
            self.data_dir.clone(),
            crate::change::job_env(&self.env_file_for(request)),
            profile,
            self.sidecar_url.clone(),
            now_ms(),
        );
        job.login = login;
        self.attach_renew(job.login.as_ref(), job.profile.as_deref(), &mut job.renew);
        job.submit = submit;
        job
    }

    fn account_and_data_dirs(&self, request: &WorkspaceRequest) -> (PathBuf, PathBuf) {
        let data_dir =
            crate::vehicle_photos::resolve_photo_data_dir(&self.data_dir, request.scope.as_ref());
        // Node `getAccountDir()`: parent of the vehicle data dir when a session is active.
        let account_dir = if request.scope.is_some() {
            data_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| data_dir.clone())
        } else {
            data_dir.clone()
        };
        (account_dir, data_dir)
    }

    fn welfare_job(&self, request: &WorkspaceRequest) -> crate::welfare::WelfareJob {
        let login = request.scope.as_ref().and_then(|scope| scope.login.clone());
        let (account_dir, data_dir) = self.account_and_data_dirs(request);
        let profile = request
            .scope
            .as_ref()
            .map(|scope| nio_core::canonical_profile(Some(scope.profile.as_str())).to_string());
        let mut job = crate::welfare::WelfareJob::new(
            account_dir,
            data_dir,
            self.data_dir.clone(),
            crate::change::job_env(&self.env_file_for(request)),
            profile,
            self.sidecar_url.clone(),
            now_ms(),
        );
        job.login = login;
        self.attach_renew(job.login.as_ref(), job.profile.as_deref(), &mut job.renew);
        job
    }

    fn stock_watch_job(&self, request: &WorkspaceRequest) -> crate::stock_watch::StockWatchJob {
        let (_, data_dir) = self.account_and_data_dirs(request);
        crate::stock_watch::StockWatchJob::new(
            data_dir,
            self.env_file_for(request),
            crate::change::job_env(&self.env_file_for(request)),
            self.sidecar_url.clone(),
        )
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
    ) -> WorkspaceResponse {
        let flags = triggers();
        if target == "all" || target == "vehicle" {
            flags.vehicle.store(true, Ordering::SeqCst);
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
        Some(json_response(
            200,
            crate::fetch_log::snapshot(&data_dir, schedule, running),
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

fn handle_data(
    account_dir: &std::path::Path,
    data_dir: &std::path::Path,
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
        } else {
            data_dir
        };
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

async fn handle_geocode(request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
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
    let key = std::env::var("NIO_AMAP_WEB_SERVICE_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let Some(key) = key else {
        return Some(json_response(
            404,
            json!({"ok": false, "error": "amap_not_configured"}),
        ));
    };
    let url = format!(
        "https://restapi.amap.com/v3/geocode/regeo?key={}&location={:.6},{:.6}&extensions=base&output=json",
        key, lng, lat
    );
    let Ok(response) = reqwest::get(&url).await else {
        return Some(json_response(
            500,
            json!({"ok": false, "error": "amap request failed"}),
        ));
    };
    if !response.status().is_success() {
        return Some(json_response(
            502,
            json!({"ok": false, "error": "amap_geocode_failed"}),
        ));
    }
    let Ok(body) = response.json::<Value>().await else {
        return Some(json_response(
            502,
            json!({"ok": false, "error": "amap_geocode_failed"}),
        ));
    };
    let address = body
        .pointer("/regeocode/formatted_address")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty());
    if body.get("status").and_then(Value::as_str) != Some("1") || address.is_none() {
        return Some(json_response(
            502,
            json!({"ok": false, "error": "amap_geocode_failed"}),
        ));
    }
    Some(json_response(
        200,
        json!({"ok": true, "provider": "amap", "address": address.unwrap()}),
    ))
}

impl WorkspaceHandler for DaemonWorkspace {
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        if self.sidecar_url.is_some() && is_sidecar_preferred(&request.path) {
            let base = self.sidecar_url.clone();
            let is_change_config_save = request.method == "PUT"
                && (request.path == "/api/config/change" || request.path == "/config/change");
            let is_vehicle_config_save = request.method == "PUT"
                && (request.path == "/api/config/vehicle" || request.path == "/config/vehicle");
            return Box::pin(async move {
                let response = proxy_sidecar(base.as_deref(), &request)
                    .await
                    .unwrap_or_else(|| json_response(404, json!({})));
                // The sidecar owns config.env writes; its own schedulers are disabled, so wake
                // the Rust pollers after a successful save (Node rescheduleChange / welfare).
                if is_change_config_save && response.status == 200 {
                    triggers().change.store(true, Ordering::SeqCst);
                }
                if is_vehicle_config_save && response.status == 200 {
                    crate::welfare::wake_welfare();
                }
                response
            });
        }
        if let Some(response) = self.handle_vehicle_photos(&request) {
            return Box::pin(async move { response });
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
        if request.path == "/api/welfare" || request.path == "/api/welfare/refresh" {
            let is_snapshot = request.path == "/api/welfare";
            let method = request.method.clone();
            let (account_dir, _) = self.account_and_data_dirs(&request);
            let file_snapshot = crate::welfare::read_welfare_snapshot_value(&account_dir);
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
            return Box::pin(async move { Self::execute_trigger(target, job, checkin).await });
        }
        if let Some(response) = self.handle_fetch_log(&request) {
            return Box::pin(async move { response });
        }
        let inner = self.inner.clone();
        let sidecar_url = self.sidecar_url.clone();
        let (account_dir, data_dir) = self.account_and_data_dirs(&request);
        Box::pin(async move {
            if let Some(response) = proxy_sidecar(sidecar_url.as_deref(), &request).await {
                return response;
            }
            if let Some(response) = handle_geocode(&request).await {
                return response;
            }
            if let Some(response) = handle_data(&account_dir, &data_dir, &request) {
                return response;
            }
            inner.serve(request).await
        })
    }
}

/// Routes that prefer the Node sidecar when it is configured (fetch tasks, logs, settings panels).
fn is_sidecar_preferred(path: &str) -> bool {
    path == "/api/config"
        || path.starts_with("/api/config/")
        || matches!(
            path,
            "/api/storage-files" | "/api/backup" | "/api/card-layout"
        )
}

/// Same-origin proxy for remaining sidecar routes (config / logs / settings panels).
async fn proxy_sidecar(
    base: Option<&str>,
    request: &WorkspaceRequest,
) -> Option<WorkspaceResponse> {
    if !is_sidecar_preferred(&request.path) {
        return None;
    }
    let Some(base) = base.filter(|v| !v.trim().is_empty()) else {
        return Some(json_response(
            503,
            json!({"ok": false, "error": "sidecar_unavailable"}),
        ));
    };
    let mut target = format!("{}{}", base.trim_end_matches('/'), request.path);
    if !request.query.is_empty() {
        target.push('?');
        target.push_str(&request.query);
    }
    let method = reqwest::Method::from_bytes(request.method.as_bytes()).ok()?;
    let client = reqwest::Client::new();
    let mut builder = client.request(method, target);
    for (key, value) in &request.headers {
        let lower = key.to_lowercase();
        if matches!(lower.as_str(), "host" | "content-length" | "connection") {
            continue;
        }
        builder = builder.header(key.as_str(), value.as_str());
    }
    if !request.body.is_empty() {
        builder = builder.body(request.body.clone());
    }
    match builder.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json; charset=utf-8")
                .to_string();
            let body = response
                .bytes()
                .await
                .map(|b| b.to_vec())
                .unwrap_or_default();
            Some(WorkspaceResponse {
                status,
                content_type,
                body,
            })
        }
        Err(err) => Some(json_response(
            502,
            json!({"ok": false, "error": format!("sidecar_unreachable: {err}")}),
        )),
    }
}

#[cfg(test)]
mod checkin_job_tests {
    use super::*;
    use nio_api::WorkspaceScope;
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
