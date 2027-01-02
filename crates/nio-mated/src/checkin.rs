//! Daily checkin (签到) fetch, scheduling, persistence and HTTP triggers, ported from
//! `scripts/fetch-checkin.ts`, `scripts/checkin-schedule.ts`, `scripts/nio-checkin.ts`
//! and `src/lib/checkin.ts`.

use nio_auth::{SavedLogin, SessionMachine};
use nio_fetch::headers::normalize_bearer_token;
use nio_fetch::{allowed_route, classify_session_response, HttpRequest, NioErrorKind, Transport};
use nio_store::Store;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

pub const CHECKIN_HOUR: i64 = 9;
pub const CHECKIN_RANDOM_START_HOUR: i64 = 9;
pub const CHECKIN_RANDOM_END_HOUR: i64 = 22;
pub const CHECKIN_RETRY_COOLDOWN_MS: i64 = 5 * 60_000;
/// How often NIO is asked again on its own after it answered and the check-in did not work.
pub const MAX_CHECKIN_ATTEMPTS: i64 = 4;
/// Without an answer nothing is used up, so this goes on until the day ends.
pub const OFFLINE_RETRY_MS: i64 = 30 * 60_000;
pub const HISTORY_LIMIT: usize = 400;
const RADIO_META_FILE: &str = "last-fetch-radio.json";
const CARD_META_FILE: &str = "last-fetch-sign-card.json";

pub const DEFAULT_CHECKIN_URL: &str = "https://gateway-front-external.nio.com/moat/10086//n/c/award/square?event=checkin&collection_id=1843940587332317185";
pub const SUBMIT_URL: &str = "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin";
pub const DEFAULT_USER_AGENT: &str =
    "VehicleWidgetExtension/6.5.3 (com.do1.WeiLaiApp.NIOVehicleWidget; build:2612; iOS 26.5.0) Alamofire/5.9.1";
pub const SUBMIT_USER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 NIOAppCN/6.10.0 (com.do1.WeiLaiApp; build:2682; OS:iOS) webview/lg _dsbridge";

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn local_day_key(now_ms: i64) -> String {
    nio_core::local_day_key(now_ms, nio_core::SHANGHAI_OFFSET_MS)
}

// ---------------------------------------------------------------- config / env

#[derive(Debug, Clone, PartialEq)]
pub struct CheckinFetchConfig {
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

fn env_trim<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(|v| v.trim())
}

pub fn manual_token(env: &BTreeMap<String, String>) -> Option<String> {
    [
        "NIO_CHECKIN_ACCESS_TOKEN",
        "NIO_VEHICLE_ACCESS_TOKEN",
        "NIO_ACCESS_TOKEN",
    ]
    .iter()
    .find_map(|key| {
        env_trim(env, key)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    })
}

pub fn has_checkin_login(env: &BTreeMap<String, String>, active_session: bool) -> bool {
    active_session || manual_token(env).is_some()
}

fn js_header_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Mirrors `loadCheckinFetchConfig` in `scripts/nio-checkin.ts`.
pub fn load_checkin_fetch_config(
    env: &BTreeMap<String, String>,
    active_session: bool,
) -> Result<Option<CheckinFetchConfig>, String> {
    if active_session {
        let mut headers = BTreeMap::new();
        headers.insert("Accept".to_string(), "application/json".to_string());
        headers.insert("User-Agent".to_string(), DEFAULT_USER_AGENT.to_string());
        return Ok(Some(CheckinFetchConfig {
            url: DEFAULT_CHECKIN_URL.to_string(),
            headers,
        }));
    }
    let custom = env_trim(env, "NIO_CHECKIN_API_URL").unwrap_or("");
    let url = if !custom.is_empty() && !custom.contains("/award_cn/checkin") {
        custom.to_string()
    } else {
        DEFAULT_CHECKIN_URL.to_string()
    };
    let Some(token) = manual_token(env) else {
        return Ok(None);
    };
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    headers.insert("Accept".to_string(), "application/json".to_string());
    let ua = env
        .get("NIO_CHECKIN_USER_AGENT")
        .or_else(|| env.get("NIO_VEHICLE_USER_AGENT"))
        .cloned()
        .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
    headers.insert("User-Agent".to_string(), ua);
    if let Some(raw) = env_trim(env, "NIO_CHECKIN_API_HEADERS").filter(|v| !v.is_empty()) {
        let parsed: Value = serde_json::from_str(raw)
            .map_err(|_| "NIO_CHECKIN_API_HEADERS 不是合法 JSON".to_string())?;
        if let Some(map) = parsed.as_object() {
            for (key, value) in map {
                if value.is_null() {
                    continue;
                }
                headers.insert(key.clone(), js_header_string(value));
            }
        }
    }
    let auth = normalize_bearer_token(Some(&token), "NIO_CHECKIN_ACCESS_TOKEN")?;
    if let Some(auth) = auth {
        if !headers.contains_key("Authorization") && !headers.contains_key("authorization") {
            headers.insert("Authorization".to_string(), auth);
        }
    }
    Ok(Some(CheckinFetchConfig {
        url,
        headers: nio_fetch::sanitize_headers(&headers)?,
    }))
}

// ---------------------------------------------------------------- payload parsing

fn parse_checked_in(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_i64() {
            Some(1) => Some(true),
            Some(0) => Some(false),
            _ => None,
        },
        Value::String(s) if s == "1" || s == "true" => Some(true),
        Value::String(s) if s == "0" || s == "false" => Some(false),
        _ => None,
    }
}

fn parse_days(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite()).map(|v| v as i64),
        Value::String(s) if !s.trim().is_empty() => {
            let n: f64 = s.trim().parse().ok()?;
            n.is_finite().then_some(n as i64)
        }
        _ => None,
    }
}

fn visit_checkin(obj: &Value, depth: usize, checked_in: &mut Option<bool>, days: &mut Option<i64>) {
    let Some(map) = obj.as_object() else {
        return;
    };
    if depth > 8 {
        return;
    }
    if checked_in.is_none() {
        if let Some(value) = map.get("checked_in").or_else(|| map.get("checkedIn")) {
            if let Some(parsed) = parse_checked_in(value) {
                *checked_in = Some(parsed);
            }
            if let Some(legacy) = value.as_object() {
                if let Some(parsed) = legacy.get("checked").and_then(parse_checked_in) {
                    *checked_in = Some(parsed);
                }
                if let Some(parsed) = legacy.get("days").and_then(parse_days) {
                    *days = Some(parsed);
                }
            }
        }
    }
    if days.is_none() {
        for key in [
            "continuous_days",
            "continuous_checkin_days",
            "continuousDays",
            "days",
        ] {
            if let Some(value) = map.get(key) {
                if let Some(parsed) = parse_days(value) {
                    *days = Some(parsed);
                    break;
                }
            }
        }
    }
    if checked_in.is_some() && days.is_some() {
        return;
    }
    for value in map.values() {
        visit_checkin(value, depth + 1, checked_in, days);
        if checked_in.is_some() && days.is_some() {
            return;
        }
    }
}

/// Mirrors `extractCheckinFields` (compat with nested/legacy response shapes).
pub fn extract_checkin_fields(raw: &Value) -> Option<(bool, i64)> {
    if !raw.is_object() {
        return None;
    }
    let mut checked_in = None;
    let mut days = None;
    visit_checkin(raw, 0, &mut checked_in, &mut days);
    checked_in.map(|checked| (checked, days.unwrap_or(0)))
}

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(_) | Value::Object(_) => "[object Object]".to_string(),
    }
}

/// Mirrors `assertCheckinPayload`; errors are returned as plain messages (Node throws Error).
pub fn assert_checkin_payload(payload: &Value) -> Result<(), String> {
    let map = payload.as_object();
    let field = |key: &str| map.and_then(|m| m.get(key));
    let code = field("result_code")
        .filter(|v| !v.is_null())
        .or_else(|| field("resultCode").filter(|v| !v.is_null()));
    if let Some(code) = code {
        if matches!(code.as_str(), Some("success") | Some("0000")) {
            return Ok(());
        }
    }
    let desc_value = ["display_msg", "message", "debug_msg", "result_desc"]
        .iter()
        .find_map(|key| field(key).filter(|v| !v.is_null()));
    let desc = match desc_value {
        Some(value) => js_string(value),
        None => code.map(js_string).unwrap_or_else(|| "unknown".to_string()),
    };
    Err(format!("签到接口失败: {desc}"))
}

/// Mirrors `normalizeCheckinPayload`.
pub fn normalize_checkin_payload(raw: &Value, now: i64) -> Result<Value, String> {
    let Some((checked_in, days)) = extract_checkin_fields(raw) else {
        return Err("签到状态未确认，响应缺少 checked_in".to_string());
    };
    let server_time = raw
        .get("server_time")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map(|v| v as i64)
        .unwrap_or(now);
    let request_id = raw.get("request_id").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "checked_in": checked_in,
        "continuous_days": days,
        "server_time": server_time,
        "request_id": request_id,
    }))
}

// ---------------------------------------------------------------- schedule

pub fn random_checkin_enabled(env: &BTreeMap<String, String>) -> bool {
    env.get("NIO_CHECKIN_RANDOM").map(String::as_str) == Some("1")
}

pub fn checkin_auto_enabled(env: &BTreeMap<String, String>) -> bool {
    env.get("NIO_CHECKIN_AUTO").map(String::as_str) == Some("1")
}

fn day_seed(day: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for ch in day.chars() {
        hash ^= ch as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

/// `checkinSlotFor`: 09:00 fixed, or a stable per-day time within 09:00–22:00 when random.
pub fn checkin_slot_for(now_ms: i64, env: &BTreeMap<String, String>) -> i64 {
    let day_start = nio_core::start_of_local_day(now_ms, nio_core::SHANGHAI_OFFSET_MS);
    let hour_ms = 60 * 60 * 1000;
    if !random_checkin_enabled(env) {
        return day_start + CHECKIN_HOUR * hour_ms;
    }
    let span = (CHECKIN_RANDOM_END_HOUR - CHECKIN_RANDOM_START_HOUR) * 60;
    let seed = day_seed(&local_day_key(now_ms)) as i64;
    let minutes = seed % span;
    let seconds = (seed / span) % 60;
    day_start + CHECKIN_RANDOM_START_HOUR * hour_ms + minutes * 60_000 + seconds * 1000
}

pub fn read_json_file(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    nio_auth::write_private_atomic(path, &bytes).map_err(|e| e.to_string())
}

pub fn read_checkin_meta(account_dir: &Path) -> Value {
    read_json_file(&account_dir.join("last-fetch-checkin.json"))
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

pub fn confirmed_today(account_dir: &Path, now_ms: i64) -> bool {
    let day = local_day_key(now_ms);
    let Some(data) = read_json_file(&account_dir.join("checkin.json")) else {
        return false;
    };
    if data.get("checked_in").and_then(Value::as_bool) != Some(true) {
        return false;
    }
    if let Some(run_day) = data
        .get("run_day")
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
    {
        return run_day == day;
    }
    let meta = read_checkin_meta(account_dir);
    meta.get("ok").and_then(Value::as_bool) == Some(true)
        && meta.get("run_day").and_then(Value::as_str) == Some(day.as_str())
}

/// Today's check-in as last seen by either job. The daily query may have run before the owner
/// checked in on the phone or another device; the welfare check, which runs more often, then
/// knows better. A day never goes back to not checked in.
pub fn todays_checkin(account_dir: &Path, now_ms: i64) -> Option<Value> {
    let day = local_day_key(now_ms);
    let queried = read_json_file(&account_dir.join("checkin.json"))
        .filter(|data| data.get("run_day").and_then(Value::as_str) == Some(day.as_str()));
    if queried
        .as_ref()
        .is_some_and(|data| data["checked_in"] == true)
    {
        return queried;
    }
    let welfare = crate::welfare::read_welfare_snapshot_value(account_dir)?;
    let at = welfare["at"].as_f64().unwrap_or(0.0) as i64;
    let seen = welfare["checkin"]["checkedIn"] == true && local_day_key(at) == day;
    if !seen {
        return queried;
    }
    Some(json!({
        "checked_in": true,
        "continuous_days": welfare["checkin"]["continuousDays"],
        "run_day": day,
        "source": "welfare",
        "server_time": at,
        "request_id": null,
    }))
}

pub fn next_checkin_slot(account_dir: &Path, now_ms: i64, env: &BTreeMap<String, String>) -> i64 {
    let meta = read_checkin_meta(account_dir);
    let day = local_day_key(now_ms);
    let today = meta.get("run_day").and_then(Value::as_str) == Some(day.as_str());
    let queried = today
        && meta.get("ok").and_then(Value::as_bool) == Some(true)
        && !checkin_auto_enabled(env);
    let attempts = meta.get("attempts").and_then(Value::as_i64).unwrap_or(0);
    let done = confirmed_today(account_dir, now_ms)
        || queried
        || (today && attempts >= MAX_CHECKIN_ATTEMPTS);
    let slot = checkin_slot_for(now_ms, env);
    if done {
        checkin_slot_for(slot + nio_core::DAY_MS, env)
    } else {
        slot
    }
}

pub fn ms_until_next_checkin_wake(
    account_dir: &Path,
    now_ms: i64,
    env: &BTreeMap<String, String>,
) -> i64 {
    let meta = read_checkin_meta(account_dir);
    let today = meta.get("run_day").and_then(Value::as_str) == Some(local_day_key(now_ms).as_str());
    let slot = next_checkin_slot(account_dir, now_ms, env);
    let retry_at = if today {
        meta.get("nextRetryAt").and_then(Value::as_i64).unwrap_or(0)
    } else {
        0
    };
    (slot.max(retry_at) - now_ms).max(0)
}

/// The Radio check-in keeps its own record of the day: the App check-in being done says nothing
/// about it. A failure is tried again until the day ends, as a missed day ends the streak. `None`
/// while it is switched off.
fn ms_until_next_radio_wake(
    account_dir: &Path,
    now_ms: i64,
    env: &BTreeMap<String, String>,
) -> Option<i64> {
    if !radio_checkin_auto_enabled(env) {
        return None;
    }
    let slot = checkin_slot_for(now_ms, env);
    let last = read_day_meta(account_dir, RADIO_META_FILE, &local_day_key(now_ms));
    let wake = if last.get("ok").and_then(Value::as_bool) == Some(true) {
        checkin_slot_for(slot + nio_core::DAY_MS, env)
    } else {
        slot.max(last.get("nextRetryAt").and_then(Value::as_i64).unwrap_or(0))
    };
    Some((wake - now_ms).max(0))
}

/// Today's card comes with the automatic check-in, once that is confirmed. A card that cannot be
/// fetched after a few tries is still there tomorrow, when it is asked for again.
fn ms_until_next_card_wake(
    account_dir: &Path,
    now_ms: i64,
    env: &BTreeMap<String, String>,
) -> Option<i64> {
    let daily = env.get("NIO_WELFARE_AUTO_DAILY").map(String::as_str) == Some("1");
    if !(checkin_auto_enabled(env) || daily) || !card_missing(account_dir, now_ms) {
        return None;
    }
    let last = read_day_meta(account_dir, CARD_META_FILE, &local_day_key(now_ms));
    if last["attempts"].as_i64().unwrap_or(0) >= MAX_CHECKIN_ATTEMPTS {
        return None;
    }
    let slot = checkin_slot_for(now_ms, env);
    let wake = slot.max(last["nextRetryAt"].as_i64().unwrap_or(0));
    Some((wake - now_ms).max(0))
}

/// How the Radio check-in or the card went on `day`; null when it has not run yet.
fn read_day_meta(account_dir: &Path, file: &str, day: &str) -> Value {
    read_json_file(&account_dir.join(file))
        .filter(|meta| meta.get("run_day").and_then(Value::as_str) == Some(day))
        .unwrap_or(Value::Null)
}

fn record_radio_run(account_dir: &Path, now: i64, error: Option<&str>) {
    record_day_run(account_dir, RADIO_META_FILE, "radio", now, error);
}

fn record_day_run(account_dir: &Path, file: &str, source: &str, now: i64, error: Option<&str>) {
    let day = local_day_key(now);
    let meta = match error {
        None => json!({"ok": true, "run_day": day, "at": now, "error": null}),
        Some(_) => {
            let last = read_day_meta(account_dir, file, &day);
            let attempts = last.get("attempts").and_then(Value::as_i64).unwrap_or(0);
            // The Radio check-in has no limit, so for it every failure counts to slow it down.
            if file == CARD_META_FILE && error.is_some_and(nio_fetch::is_unreached) {
                failure_meta(&day, now, attempts, OFFLINE_RETRY_MS, false, source, error)
            } else {
                failure_meta(
                    &day,
                    now,
                    attempts + 1,
                    backoff(attempts),
                    false,
                    source,
                    error,
                )
            }
        }
    };
    let _ = write_json_atomic(&account_dir.join(file), &meta);
}

/// Until the App check-in, its card or the Radio check-in is due, whichever comes first.
fn ms_until_next_wake(account_dir: &Path, now_ms: i64, env: &BTreeMap<String, String>) -> i64 {
    let app = ms_until_next_checkin_wake(account_dir, now_ms, env);
    let radio = ms_until_next_radio_wake(account_dir, now_ms, env);
    let card = ms_until_next_card_wake(account_dir, now_ms, env);
    radio.into_iter().chain(card).fold(app, i64::min)
}

pub fn should_run_checkin_now(
    account_dir: &Path,
    now_ms: i64,
    env: &BTreeMap<String, String>,
) -> bool {
    ms_until_next_wake(account_dir, now_ms, env) == 0
}

/// Next daily run for `/api/fetch-log` and the tray (Node `startCheckinScheduler`).
pub fn checkin_schedule(
    account_dir: &Path,
    now_ms: i64,
    last_run_at: Option<i64>,
    env: &BTreeMap<String, String>,
) -> crate::workspace::SlotSchedule {
    let wake = now_ms + ms_until_next_wake(account_dir, now_ms, env);
    let next_at = last_run_at.map_or(wake, |at| wake.max(at + CHECKIN_RETRY_COOLDOWN_MS));
    let action = if checkin_auto_enabled(env) {
        "自动签到"
    } else {
        "查询签到状态"
    };
    let detail = if random_checkin_enabled(env) {
        let slot = next_checkin_slot(account_dir, now_ms, env);
        let minutes = (slot + nio_core::SHANGHAI_OFFSET_MS).rem_euclid(nio_core::DAY_MS) / 60_000;
        let day = if local_day_key(slot) == local_day_key(now_ms) {
            "今日"
        } else {
            "明日"
        };
        format!(
            "每天 09:00–22:00 随机时间{action}（{day} {:02}:{:02}）",
            minutes / 60,
            minutes % 60
        )
    } else {
        format!("每天 9:00 {action}")
    };
    crate::workspace::SlotSchedule {
        next_at: Some(next_at),
        interval_sec: None,
        detail: Some(detail),
    }
}

// ---------------------------------------------------------------- persistence

pub fn extract_checkin_history(history_path: &Path) -> Vec<Value> {
    read_json_file(history_path)
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

/// Mirrors `persistCheckinFromPayload` (checkin.json / meta / history / DB).
pub fn persist_checkin_from_payload(
    account_dir: &Path,
    db_dir: &Path,
    profile: Option<&str>,
    raw: &Value,
    source: &str,
    run_day: &str,
    now: i64,
) -> bool {
    let Some((checked_in, continuous_days)) = extract_checkin_fields(raw) else {
        return false;
    };
    if source == "vehicle_widget" && (checkin_running() || confirmed_today(account_dir, now)) {
        return false;
    }
    let server_time = raw
        .get("server_time")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .or_else(|| {
            raw.get("data")
                .and_then(|d| d.get("server_time"))
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        })
        .map(|v| v as i64)
        .unwrap_or(now);
    let request_id = raw
        .get("request_id")
        .and_then(Value::as_str)
        .map(|s| Value::String(s.to_string()))
        .unwrap_or(Value::Null);
    let payload = json!({
        "checked_in": checked_in,
        "continuous_days": continuous_days,
        "run_day": run_day,
        "source": source,
        "server_time": server_time,
        "request_id": request_id,
    });
    let _ = write_json_atomic(&account_dir.join("checkin.json"), &payload);
    // Vehicle-widget snapshots only refresh meta/history once they confirm a check-in.
    if source == "vehicle_widget" && !checked_in {
        return true;
    }
    let _ = write_json_atomic(
        &account_dir.join("last-fetch-checkin.json"),
        &json!({"ok": true, "run_day": run_day, "at": now, "source": source, "error": null}),
    );
    let history_path = account_dir.join("checkin-history.json");
    let mut history: Vec<Value> = extract_checkin_history(&history_path)
        .into_iter()
        .filter(|item| item.get("day").and_then(Value::as_str) != Some(run_day))
        .collect();
    history.push(json!({
        "day": run_day,
        "checked_in": checked_in,
        "continuous_days": continuous_days,
        "source": source,
        "at": now,
    }));
    history.sort_by(|a, b| {
        let left = a.get("day").and_then(Value::as_str).unwrap_or("");
        let right = b.get("day").and_then(Value::as_str).unwrap_or("");
        left.cmp(right)
    });
    if history.len() > HISTORY_LIMIT {
        let keep = history.len() - HISTORY_LIMIT;
        history.drain(0..keep);
    }
    let _ = write_json_atomic(&history_path, &Value::Array(history));

    if let Ok(store) = Store::open_data_dir(db_dir) {
        if let Err(err) =
            store.record_checkin_history(profile, run_day, checked_in, continuous_days, source, now)
        {
            eprintln!("[checkin] 写入签到数据库失败: {err}");
        }
    }
    true
}

fn checkin_running() -> bool {
    flight_slot()
        .try_lock()
        .map(|guard| guard.is_some())
        .unwrap_or(true)
}

// ---------------------------------------------------------------- job / errors

#[derive(Debug, Clone, PartialEq)]
pub struct CheckinError {
    pub kind: &'static str,
    pub message: String,
}

impl CheckinError {
    pub fn generic(message: impl Into<String>) -> Self {
        Self {
            kind: "generic",
            message: message.into(),
        }
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self {
            kind: "auth",
            message: message.into(),
        }
    }

    pub fn sign(message: impl Into<String>) -> Self {
        Self {
            kind: "sign",
            message: message.into(),
        }
    }

    /// `kindOf` in `scripts/auth-slots.ts`.
    pub fn slot_kind(&self) -> &'static str {
        if self.kind != "generic" {
            return self.kind;
        }
        let lower = self.message.to_lowercase();
        if lower.contains("sign") {
            "sign"
        } else if lower.contains("auth")
            || lower.contains("token")
            || lower.contains("login")
            || lower.contains("unauthor")
            || self.message.contains("未登录")
        {
            "auth"
        } else {
            "generic"
        }
    }
}

pub fn record_auth_slot(data_dir: &Path, ok: bool, error: Option<&CheckinError>, now: i64) {
    let path = data_dir.join("auth-slots.json");
    let mut map = read_json_file(&path)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let kind = if ok {
        Value::Null
    } else {
        error
            .map(|err| Value::String(err.slot_kind().to_string()))
            .unwrap_or(Value::Null)
    };
    map.insert(
        "checkin".to_string(),
        json!({"ok": ok, "kind": kind, "at": now}),
    );
    let _ = write_json_atomic(&path, &Value::Object(map));
}

pub fn post_checkin_fetch_log(data_dir: &Path, level: &str, message: &str) {
    crate::fetch_log::append(data_dir, "checkin", level, message, None);
}

pub type RenewHook = crate::change::RenewHook;

#[derive(Debug, Clone)]
pub struct CheckinJob {
    /// `getAccountDir`: parent of the vehicle data dir when logged in, else the data dir.
    pub account_dir: PathBuf,
    /// `getDataDir`: vehicle scope dir, home of `auth-slots.json`.
    pub data_dir: PathBuf,
    /// Root data dir holding `nio-mate.db`.
    pub db_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub profile: Option<String>,
    /// Active-session login token; required when `active_session` is true.
    pub login: Option<SavedLogin>,
    pub renew: Option<RenewHook>,
    pub now: i64,
    pub submit: bool,
    /// The owner asked for this run. It does not use up the tries of the automatic check-in.
    pub by_hand: bool,
    /// Named in notifications when several accounts check in.
    pub account: Option<String>,
}

impl CheckinJob {
    pub fn new(
        account_dir: PathBuf,
        data_dir: PathBuf,
        db_dir: PathBuf,
        env: BTreeMap<String, String>,
        profile: Option<String>,
        now: i64,
    ) -> Self {
        Self {
            account_dir,
            data_dir,
            db_dir,
            env,
            profile,
            login: None,
            renew: None,
            now,
            submit: false,
            by_hand: false,
            account: None,
        }
    }

    pub fn active_session(&self) -> bool {
        self.profile.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckinOutcome {
    pub checked_in: bool,
    pub continuous_days: i64,
    pub source: String,
}

// ---------------------------------------------------------------- HTTP

fn session_headers(
    headers: &BTreeMap<String, String>,
    token: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = headers.clone();
    out.retain(|key, _| {
        let lower = key.to_lowercase();
        lower != "cookie" && lower != "host" && lower != "authorization"
    });
    out.insert("Authorization".to_string(), format!("Bearer {token}"));
    nio_fetch::sanitize_headers(&out)
}

async fn refresh_session(machine: &mut SessionMachine, job: &CheckinJob) -> bool {
    let Some(hook) = job.renew.as_ref() else {
        return false;
    };
    if machine.pending() {
        return false;
    }
    let Some(prior) = machine.begin_refresh(false, job.now) else {
        return false;
    };
    let web = (hook.0)(prior.clone()).await;
    let prior_token = prior.token.clone();
    machine
        .complete_refresh(&prior, web, job.now)
        .is_some_and(|next| next.token != prior_token)
}

/// Sends one request (with active-session renewal/retry) and returns `(status, json, text)`.
pub(crate) async fn send_checkin_request<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    url: &str,
    method: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&str>,
) -> Result<(u16, Option<Value>, String), CheckinError> {
    let active = job.active_session();
    let parsed = Url::parse(url).map_err(|e| CheckinError::generic(e.to_string()))?;
    let upper = method.to_uppercase();
    if active && allowed_route(&parsed, &upper).is_none() {
        return Err(CheckinError::generic("该地址不支持蔚来账号授权"));
    }
    let request_body = if upper == "GET" || upper == "HEAD" {
        None
    } else {
        body.map(str::to_string)
    };
    if !active {
        let response = transport
            .send(HttpRequest {
                url: parsed,
                method: upper,
                headers: headers.clone(),
                body: request_body,
            })
            .await
            .map_err(CheckinError::generic)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = serde_json::from_str::<Value>(text.trim()).ok();
        return Ok((response.status, payload, text));
    }
    let login = job
        .login
        .clone()
        .ok_or_else(|| CheckinError::auth("请先登录蔚来账号"))?;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), job.now);
    refresh_session(&mut machine, job).await;
    let mut retried = false;
    loop {
        let current = machine.current().cloned().unwrap_or_else(|| login.clone());
        let out_headers =
            session_headers(headers, &current.token).map_err(CheckinError::generic)?;
        let response = transport
            .send(HttpRequest {
                url: parsed.clone(),
                method: upper.clone(),
                headers: out_headers,
                body: request_body.clone(),
            })
            .await
            .map_err(CheckinError::generic)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = serde_json::from_str::<Value>(text.trim()).ok();
        let session_error =
            classify_session_response(false, false, response.status, payload.as_ref())
                .filter(|err| matches!(err.kind, NioErrorKind::Auth | NioErrorKind::Sign));
        if let Some(err) = session_error {
            if !retried {
                retried = true;
                machine.reject_current(&current.token);
                if refresh_session(&mut machine, job).await {
                    continue;
                }
            }
            return Err(match err.kind {
                NioErrorKind::Sign => CheckinError::sign(err.message),
                _ => CheckinError::auth(err.message),
            });
        }
        return Ok((response.status, payload, text));
    }
}

async fn fetch_checkin_from_api<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    config: &CheckinFetchConfig,
) -> Result<Value, CheckinError> {
    let (status, payload, _text) =
        send_checkin_request(transport, job, &config.url, "GET", &config.headers, None).await?;
    if status >= 400 {
        return Err(CheckinError::generic(format!("签到 API HTTP {status}")));
    }
    let Some(raw) = payload else {
        return Err(CheckinError::generic("签到 API 不是合法 JSON"));
    };
    assert_checkin_payload(&raw).map_err(CheckinError::generic)?;
    normalize_checkin_payload(&raw, job.now).map_err(CheckinError::generic)
}

pub fn submit_url_with(timestamp_sec: i64) -> String {
    let mut url = Url::parse(SUBMIT_URL).expect("valid submit url");
    url.query_pairs_mut()
        .append_pair("app_id", "10086")
        .append_pair("timestamp", &timestamp_sec.to_string());
    url.to_string()
}

fn submit_headers(
    env: &BTreeMap<String, String>,
    config: &CheckinFetchConfig,
) -> BTreeMap<String, String> {
    let ua = env
        .get("NIO_CHECKIN_USER_AGENT")
        .filter(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| SUBMIT_USER_AGENT.to_string());
    let mut headers = BTreeMap::new();
    headers.insert("Accept".to_string(), "application/json".to_string());
    headers.insert(
        "Content-Type".to_string(),
        "application/x-www-form-urlencoded".to_string(),
    );
    headers.insert("User-Agent".to_string(), ua);
    if let Some(auth) = config
        .headers
        .get("Authorization")
        .or_else(|| config.headers.get("authorization"))
    {
        headers.insert("Authorization".to_string(), auth.clone());
    }
    headers
}

async fn submit_daily_checkin<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    config: &CheckinFetchConfig,
) -> Result<Value, CheckinError> {
    let url = submit_url_with(job.now / 1000);
    let headers = submit_headers(&job.env, config);
    let (status, payload, _text) = send_checkin_request(
        transport,
        job,
        &url,
        "POST",
        &headers,
        Some("event=checkin"),
    )
    .await?;
    if status >= 400 {
        return Err(CheckinError::generic(format!("签到提交 HTTP {status}")));
    }
    let Some(raw) = payload else {
        return Err(CheckinError::generic("签到 API 不是合法 JSON"));
    };
    let code = raw
        .get("result_code")
        .filter(|v| !v.is_null())
        .or_else(|| raw.get("resultCode").filter(|v| !v.is_null()))
        .and_then(Value::as_str);
    if code == Some("credit_limit_reached") {
        return Ok(raw);
    }
    if code == Some("already_checked_in") || code == Some("repeat_checkin") {
        let mut map = raw.as_object().cloned().unwrap_or_else(Map::new);
        map.insert("checked_in".to_string(), Value::Bool(true));
        return Ok(Value::Object(map));
    }
    assert_checkin_payload(&raw).map_err(CheckinError::generic)?;
    Ok(raw)
}

// ---------------------------------------------------------------- run

/// 5, 10, 20 and then 40 minutes.
fn backoff(attempts: i64) -> i64 {
    CHECKIN_RETRY_COOLDOWN_MS << attempts.clamp(0, 3)
}

fn failure_meta(
    day: &str,
    now: i64,
    attempts: i64,
    pause: i64,
    pending: bool,
    source: &str,
    error: Option<&str>,
) -> Value {
    json!({
        "ok": false,
        "run_day": day,
        "at": now,
        "attempts": attempts,
        "pending": pending,
        "source": source,
        "nextRetryAt": now + pause,
        "error": error,
    })
}

/// What to remember of a failed run. Only an answer of NIO to an automatic run uses up a try: the
/// owner may click as often as they like, and an outage must not cost the check-in of the day.
fn failed_run(
    job: &CheckinJob,
    earlier: &Earlier,
    pending: bool,
    source: &str,
    error: &str,
) -> Value {
    let Earlier { day, attempts, .. } = earlier;
    let unreached = nio_fetch::is_unreached(error);
    let counted = !job.by_hand && !unreached;
    let pause = if unreached && !job.by_hand {
        OFFLINE_RETRY_MS
    } else if pending || !job.by_hand {
        // When pending, the check-in may have arrived: it is not sent again until this has passed.
        backoff(*attempts)
    } else {
        // The automatic check-in keeps its time.
        (earlier.next_retry_at - job.now).max(CHECKIN_RETRY_COOLDOWN_MS)
    };
    let attempts = attempts + i64::from(counted);
    failure_meta(day, job.now, attempts, pause, pending, source, Some(error))
}

/// How the runs before went on the same day.
struct Earlier {
    day: String,
    attempts: i64,
    next_retry_at: i64,
}

async fn perform_checkin<T: Transport>(
    transport: &T,
    job: &CheckinJob,
) -> Result<CheckinOutcome, CheckinError> {
    if confirmed_today(&job.account_dir, job.now) {
        return Ok(CheckinOutcome::default());
    }
    let day = local_day_key(job.now);
    let prev = read_checkin_meta(&job.account_dir);
    let same_day = prev.get("run_day").and_then(Value::as_str) == Some(day.as_str());
    let number = |key: &str| prev[key].as_i64().filter(|_| same_day).unwrap_or(0);
    let earlier = Earlier {
        day,
        attempts: number("attempts"),
        next_retry_at: number("nextRetryAt"),
    };
    let mut pending = same_day && prev.get("pending").and_then(Value::as_bool) == Some(true);
    let cooling_down = pending && job.now < earlier.next_retry_at;
    let mut source: &'static str = "checkin_api";

    let result = run_checkin_attempt(
        transport,
        job,
        &earlier,
        cooling_down,
        &mut pending,
        &mut source,
    )
    .await;
    match result {
        Ok((checked_in, days)) => {
            let message = format!(
                "今日{}签到 · 连续 {} 天",
                if checked_in { "已" } else { "未" },
                days
            );
            post_checkin_fetch_log(&job.data_dir, "success", &message);
            Ok(CheckinOutcome {
                checked_in,
                continuous_days: days,
                source: source.to_string(),
            })
        }
        Err(err) => {
            record_auth_slot(&job.data_dir, false, Some(&err), job.now);
            post_checkin_fetch_log(&job.data_dir, "error", &err.message);
            if !cooling_down {
                let meta = failed_run(job, &earlier, pending, source, &err.message);
                let _ = write_json_atomic(&job.account_dir.join("last-fetch-checkin.json"), &meta);
            }
            Err(err)
        }
    }
}

async fn run_checkin_attempt<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    earlier: &Earlier,
    cooling_down: bool,
    pending: &mut bool,
    source: &mut &'static str,
) -> Result<(bool, i64), CheckinError> {
    let active = job.active_session();
    let config = load_checkin_fetch_config(&job.env, active)
        .map_err(CheckinError::generic)?
        .ok_or_else(|| CheckinError::generic("请先登录蔚来账号或配置签到 Token"))?;
    let mut payload = fetch_checkin_from_api(transport, job, &config).await?;
    if cooling_down && !extract_checkin_fields(&payload).is_some_and(|f| f.0) {
        return Err(CheckinError::generic("上次提交待确认，请稍后再试"));
    }
    if job.submit
        && extract_checkin_fields(&payload)
            .map(|f| !f.0)
            .unwrap_or(false)
    {
        // 上次结果不明时必须先取得明确的未签到状态，避免网络中断后直接重放 POST。
        *source = "checkin_submit";
        *pending = true;
        let meta = failed_run(job, earlier, *pending, source, "签到提交待确认");
        let _ = write_json_atomic(&job.account_dir.join("last-fetch-checkin.json"), &meta);
        let submitted = submit_daily_checkin(transport, job, &config).await?;
        payload = if extract_checkin_fields(&submitted).is_some_and(|f| f.0) {
            submitted
        } else {
            fetch_checkin_from_api(transport, job, &config).await?
        };
        if !extract_checkin_fields(&payload).is_some_and(|f| f.0) {
            return Err(CheckinError::generic("签到已提交，服务端尚未确认"));
        }
    }
    let Some((checked_in, days)) = extract_checkin_fields(&payload) else {
        return Err(CheckinError::generic("未能确认签到结果"));
    };
    persist_checkin_from_payload(
        &job.account_dir,
        &job.db_dir,
        job.profile.as_deref(),
        &payload,
        source,
        &earlier.day,
        job.now,
    );
    record_auth_slot(&job.data_dir, true, None, job.now);
    Ok((checked_in, days))
}

pub async fn run_checkin_job(job: CheckinJob) -> Result<CheckinOutcome, CheckinError> {
    let transport = nio_fetch::ReqwestTransport::new().map_err(CheckinError::generic)?;
    run_checkin_job_with(&job, &transport).await
}

pub async fn run_checkin_job_with<T: Transport>(
    job: &CheckinJob,
    transport: &T,
) -> Result<CheckinOutcome, CheckinError> {
    perform_checkin(transport, job).await
}

pub fn radio_checkin_auto_enabled(env: &BTreeMap<String, String>) -> bool {
    env.get("NIO_RADIO_CHECKIN_AUTO").map(String::as_str) == Some("1")
}

/// The title of a notification, with the account in front when there are several.
pub(crate) fn titled(account: &Option<String>, title: &str) -> String {
    match account {
        Some(account) => format!("{account} · {title}"),
        None => title.to_string(),
    }
}

/// Push channels only, in the background; the notification is recorded in SQLite once one of them
/// took it.
pub fn notify_webhook(
    env: &BTreeMap<String, String>,
    db_dir: &Path,
    log_dir: &Path,
    title: &str,
    body: &str,
    tag: &str,
    now: i64,
) {
    // Without a login nothing is recorded any more, so that is always told, and at once.
    let mut rules = crate::alert_rules::AlertRules::from_lookup(|key| env.get(key).cloned());
    if tag == "session" {
        rules = rules.at_any_time();
    } else if !rules.wants("rewards") {
        return;
    }
    let channels = crate::push::channels(|key| env.get(key).cloned());
    let db_dir = db_dir.to_path_buf();
    let record = [tag, title, body].map(str::to_string);
    let message = (title, body, tag);
    crate::push::post(&channels, &rules, Some(log_dir), message, now, move || {
        if let Ok(store) = Store::open_data_dir(&db_dir) {
            let [tag, title, body] = &record;
            let _ = store.record_notification_to_db(tag, title, body, now);
        }
    });
}

/// Once a day for each account.
fn mark_radio_notified(profile: Option<&str>, day: &str) -> bool {
    static DAYS: std::sync::Mutex<BTreeMap<String, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let Ok(mut notified) = DAYS.lock() else {
        return false;
    };
    let account = profile.unwrap_or_default().to_string();
    notified.insert(account, day.to_string()).as_deref() != Some(day)
}

/// Mirrors `runRadioStep` in `scripts/fetch-checkin.ts`. Never fails the caller.
pub async fn run_radio_step_with<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    now: i64,
) -> Option<crate::radio::RadioRunResult> {
    let day = local_day_key(now);
    let tell = |title: &str, body: &str| {
        let title = titled(&job.account, title);
        let (env, db, log) = (&job.env, &job.db_dir, &job.data_dir);
        notify_webhook(env, db, log, &title, body, "checkin", now);
    };
    match crate::radio::run_radio_checkin_with(transport, job, true).await {
        Ok(result) => {
            // Rewards that could not be claimed stay claimable and wait for tomorrow.
            let error = (!result.checked_in).then_some("未签到");
            record_radio_run(&job.account_dir, now, error);
            let mut parts = vec![
                if result.checked_in {
                    if result.already_checked_in {
                        "今日已签".to_string()
                    } else {
                        "签到成功".to_string()
                    }
                } else {
                    "未签到".to_string()
                },
                format!("连续 {} 天", result.continuous_days),
            ];
            if !result.claimed.is_empty() {
                parts.push(format!("领取 {}", result.claimed.join("、")));
            }
            if !result.errors.is_empty() {
                parts.push(result.errors.join("；"));
            }
            let level = if result.errors.is_empty() {
                "success"
            } else {
                "error"
            };
            post_checkin_fetch_log(
                &job.data_dir,
                level,
                &format!("NIO Radio 收听签到 · {}", parts.join(" · ")),
            );
            if result.checked_in && !result.already_checked_in {
                tell(
                    "NIO Radio 收听签到成功",
                    &format!("连续 {} 天", result.continuous_days),
                );
            }
            for name in &result.claimed {
                tell("NIO Radio 奖励已领取", name);
            }
            if !result.errors.is_empty() && mark_radio_notified(job.profile.as_deref(), &day) {
                tell("NIO Radio 自动签到失败", &result.errors.join("；"));
            }
            Some(result)
        }
        Err(err) => {
            let message = if err.message.is_empty() {
                "收听签到失败".to_string()
            } else {
                err.message
            };
            record_radio_run(&job.account_dir, now, Some(&message));
            post_checkin_fetch_log(
                &job.data_dir,
                "error",
                &format!("NIO Radio 收听签到失败：{message}"),
            );
            if mark_radio_notified(job.profile.as_deref(), &day) {
                tell("NIO Radio 自动签到失败", &message);
            }
            None
        }
    }
}

async fn run_radio_step_from_env(job: &CheckinJob, now: i64) {
    match nio_fetch::ReqwestTransport::new() {
        Ok(transport) => {
            run_radio_step_with(&transport, job, now).await;
        }
        Err(err) => {
            post_checkin_fetch_log(
                &job.data_dir,
                "error",
                &format!(
                    "NIO Radio 收听签到失败：{}",
                    CheckinError::generic(err).message
                ),
            );
        }
    }
}

/// Whether today is checked in, be it by hand in NIO's app, and its card has not been fetched yet.
fn card_missing(account_dir: &Path, now: i64) -> bool {
    todays_checkin(account_dir, now).is_some_and(|today| today["checked_in"] == true)
        && read_day_meta(account_dir, CARD_META_FILE, &local_day_key(now))["ok"] != true
}

/// Looks after the card that comes with today's check-in, once a day. Never fails the caller: the
/// check-in itself is done by then.
pub async fn run_card_step_with<T: Transport>(transport: &T, job: &CheckinJob, now: i64) {
    use crate::sign_card::{claim_sign_cards_with, Popup};
    if !card_missing(&job.account_dir, now) {
        return;
    }
    let day = local_day_key(now);
    let (claimed, popup, error) = match claim_sign_cards_with(transport, job, &day).await {
        Ok(cards) => {
            let missing = || "今天的日签卡还没有发放".to_string();
            let error = match cards.errors.is_empty() {
                true => (!cards.today).then(missing),
                false => Some(cards.errors.join("；")),
            };
            (cards.claimed, cards.popup, error)
        }
        Err(err) => (Vec::new(), None, Some(err.message)),
    };
    let file = CARD_META_FILE;
    record_day_run(&job.account_dir, file, "sign_card", now, error.as_deref());
    if !claimed.is_empty() {
        let message = format!("日签卡已领取 · {}", claimed.join("、"));
        post_checkin_fetch_log(&job.data_dir, "success", &message);
    }
    let told = match popup {
        Some(Popup::Marked) => Some(("success", "已告诉蔚来今天的日签卡看过了".to_string())),
        Some(Popup::NotMarked(why)) => {
            let text = format!("没能告诉蔚来今天的日签卡看过了，APP 里可能还会弹出：{why}");
            Some(("error", text))
        }
        // Said once, not again each time a card of an earlier day is tried.
        Some(Popup::Seen) if error.is_none() => {
            Some(("success", "今天的日签卡已送达，不用再收下".to_string()))
        }
        _ => None,
    };
    if let Some((level, message)) = told {
        post_checkin_fetch_log(&job.data_dir, level, &message);
    }
    if let Some(error) = error {
        post_checkin_fetch_log(&job.data_dir, "error", &format!("日签卡没有领到：{error}"));
    }
}

async fn run_card_step(job: &CheckinJob, now: i64) {
    if !card_missing(&job.account_dir, now) {
        return;
    }
    if let Ok(transport) = nio_fetch::ReqwestTransport::new() {
        // NIO needs a moment to hand out the card; its app waits about as long.
        tokio::time::sleep(Duration::from_secs(1)).await;
        run_card_step_with(&transport, job, now).await;
    }
}

// ---------------------------------------------------------------- single-flight / triggers

type FlightResult = Result<CheckinOutcome, CheckinError>;
type FlightRx = tokio::sync::watch::Receiver<Option<FlightResult>>;

fn flight_slot() -> &'static tokio::sync::Mutex<Option<FlightRx>> {
    static FLIGHT: OnceLock<tokio::sync::Mutex<Option<FlightRx>>> = OnceLock::new();
    FLIGHT.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn await_flight(mut rx: FlightRx) -> Option<FlightResult> {
    loop {
        if let Some(result) = rx.borrow_and_update().clone() {
            return Some(result);
        }
        if rx.changed().await.is_err() {
            return None;
        }
    }
}

/// Coalesces concurrent checkin runs (Node's `runningCheckin` promise).
pub async fn run_checkin_once(job: CheckinJob) -> FlightResult {
    let mut guard = flight_slot().lock().await;
    if let Some(rx) = guard.clone() {
        drop(guard);
        return await_flight(rx)
            .await
            .unwrap_or_else(|| Err(CheckinError::generic("签到已取消")));
    }
    let (tx, rx) = tokio::sync::watch::channel(None);
    *guard = Some(rx);
    drop(guard);
    let result = run_checkin_job(job).await;
    let _ = tx.send(Some(result.clone()));
    let mut guard = flight_slot().lock().await;
    *guard = None;
    result
}

/// Mirrors `runCheckinForce`: submit waits for any in-flight run, then runs once if still
/// unconfirmed; non-submit behaves like `runCheckinOnce`.
pub async fn run_checkin_force(mut job: CheckinJob, submit: bool) -> FlightResult {
    job.by_hand = true;
    if !submit {
        job.submit = false;
        return run_checkin_once(job).await;
    }
    {
        let guard = flight_slot().lock().await;
        if let Some(rx) = guard.clone() {
            drop(guard);
            let _ = await_flight(rx).await;
        }
    }
    let now = now_ms();
    let result = if confirmed_today(&job.account_dir, now) {
        Ok(CheckinOutcome::default())
    } else {
        let mut run_job = job.clone();
        run_job.now = now;
        run_job.submit = true;
        run_checkin_once(run_job).await
    };
    if result.is_ok() && (job.active_session() || checkin_auto_enabled(&job.env)) {
        run_card_step(&job, now).await;
    }
    if result.is_ok() && radio_checkin_auto_enabled(&job.env) {
        run_radio_step_from_env(&job, now).await;
    }
    result
}

/// Mirrors `runCheckinIfDue` (scheduler tick). Errors are already logged to fetch-log/meta.
pub async fn run_checkin_if_due(job: CheckinJob) -> bool {
    let app_due = ms_until_next_checkin_wake(&job.account_dir, job.now, &job.env) == 0;
    let radio_due = ms_until_next_radio_wake(&job.account_dir, job.now, &job.env) == Some(0);
    let card_due = || ms_until_next_card_wake(&job.account_dir, job.now, &job.env) == Some(0);
    if !app_due && !radio_due && !card_due() {
        return false;
    }
    if !has_checkin_login(&job.env, job.active_session()) {
        return false;
    }
    let ran = app_due && run_checkin_once(job.clone()).await.is_ok();
    // Asked again, as the check-in above is what makes the card available.
    if card_due() {
        run_card_step(&job, job.now).await;
    }
    if radio_due {
        run_radio_step_from_env(&job, job.now).await;
        return true;
    }
    ran
}

/// Trigger the Rust checkin poller: with an active scheduler wake it and await the outcome;
/// otherwise (tests / no scheduler) run inline.
pub async fn trigger_checkin(job: CheckinJob) -> FlightResult {
    let flags = crate::workspace::triggers();
    if flags.scheduler_active.load(Ordering::SeqCst) {
        let submit = job.submit;
        let seq = flags.checkin_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut pending) = flags.checkin_pending.lock() {
            pending.push_back(crate::workspace::PendingCheckin {
                seq,
                submit,
                account: job.profile.clone(),
            });
        }
        flags.checkin.store(true, Ordering::SeqCst);
        flags.wake();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
        loop {
            if flags.checkin_done_seq.load(Ordering::SeqCst) >= seq {
                let error = flags.checkin_error.lock().ok().and_then(|err| err.clone());
                return match error {
                    None => Ok(CheckinOutcome::default()),
                    Some(message) => Err(CheckinError::generic(message)),
                };
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(CheckinError::generic("签到超时"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    flags.checkin.store(false, Ordering::SeqCst);
    let submit = job.submit;
    run_checkin_force(job, submit).await
}
