//! Extra vehicle enrichment ported from `scripts/vehicle-extra.ts`: status pack merge,
//! recent journey, daily mileage, their history files and `auth-slots.json` status.

use nio_api::WorkspaceScope;
use nio_fetch::{
    classify_vehicle_api_failure, NioError, NioErrorKind, Renewer, SessionClient, Transport,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard as AsyncMutexGuard};
use url::Url;

/// Sidecar refreshed extras every 10 minutes regardless of the vehicle poll cadence.
pub const EXTRA_INTERVAL_MS: i64 = 10 * 60 * 1000;
const JOURNEY_HISTORY_MAX: usize = 1000;

static EXTRA_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

/// Serialises extra-API refreshes between the vehicle poll and the 10-minute timer.
pub async fn lock_extra() -> AsyncMutexGuard<'static, ()> {
    EXTRA_LOCK.lock().await
}

fn file_lock() -> MutexGuard<'static, ()> {
    static FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    FILE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtraUrls {
    pub status: Option<String>,
    pub journey: Option<String>,
    pub daily: Option<String>,
}

impl ExtraUrls {
    pub fn any(&self) -> bool {
        self.status.is_some() || self.journey.is_some() || self.daily.is_some()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExtraContext<'a> {
    pub data_dir: &'a Path,
    pub vehicle_id: &'a str,
    pub now: i64,
    pub offset_ms: i64,
}

/// Same scope rules as `scripts/scope.ts` `resolveVehicleDataDir`.
pub fn resolve_vehicle_data_dir(base: &Path, scope: Option<&WorkspaceScope>) -> PathBuf {
    let Some(scope) = scope else {
        return base.to_path_buf();
    };
    let profile = nio_core::canonical_profile(Some(scope.profile.as_str()));
    let dir = base
        .parent()
        .unwrap_or(Path::new("/"))
        .join("profiles")
        .join(profile);
    if let Some(vehicle) = scope.vehicle_id.as_deref().filter(|v| !v.is_empty()) {
        return dir.join(vehicle);
    }
    let canonical = dir.join(nio_core::DEFAULT_VEHICLE);
    let legacy = dir.join(nio_core::scope::LEGACY_VEHICLE_DIR);
    if !canonical.exists() && legacy.exists() {
        legacy
    } else {
        canonical
    }
}

/// The same for a car that is named.
pub fn resolve_extra_data_dir(base: &Path, profile: &str, vehicle_id: Option<&str>) -> PathBuf {
    let scope = WorkspaceScope {
        profile: profile.to_string(),
        vehicle_id: vehicle_id
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        cars: Vec::new(),
        login: None,
        ..Default::default()
    };
    resolve_vehicle_data_dir(base, Some(&scope))
}

fn status_path_vehicle_id(path: &str) -> Option<&str> {
    const PREFIX: &str = "/rvs/vehicle/";
    let end = path.strip_suffix("/status")?;
    let start = end.rfind(PREFIX)? + PREFIX.len();
    let rest = &end[start..];
    (!rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(rest)
}

/// Mirrors `extraUrl` in `scripts/vehicle-extra.ts`.
pub fn extra_url(raw: Option<&str>, login_vehicle_id: Option<&str>) -> Option<String> {
    let url = raw?.trim();
    if url.is_empty() {
        return None;
    }
    let login_vehicle_id = login_vehicle_id.filter(|value| !value.is_empty())?;
    let parsed = Url::parse(url).ok()?;
    let from_path = status_path_vehicle_id(parsed.path()).map(str::to_string);
    let from_query = parsed
        .query_pairs()
        .find(|(key, _)| key == "vehicle_id")
        .map(|(_, value)| value.into_owned());
    let vehicle_id = from_path.or(from_query)?;
    (vehicle_id == login_vehicle_id).then(|| url.to_string())
}

pub fn extra_urls<F: Fn(&str) -> Option<String>>(
    get: F,
    login_vehicle_id: Option<&str>,
) -> ExtraUrls {
    ExtraUrls {
        status: extra_url(get("NIO_VEHICLE_STATUS_URL").as_deref(), login_vehicle_id),
        journey: extra_url(get("NIO_JOURNEY_API_URL").as_deref(), login_vehicle_id),
        daily: extra_url(get("NIO_DAILY_API_URL").as_deref(), login_vehicle_id),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    nio_auth::write_private_atomic(path, &bytes).map_err(|e| e.to_string())
}

fn js_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn js_string(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn trip_time_ms(value: Option<f64>) -> Option<i64> {
    let value = value?;
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let ms = if value < 10_000_000_000.0 {
        value * 1000.0
    } else {
        value
    };
    Some(ms as i64)
}

fn journey_point(location: Option<&Value>) -> Option<Value> {
    let location = location?.as_object()?;
    let lat = js_number(location.get("poi_latitude"))?;
    let lng = js_number(location.get("poi_longitude"))?;
    if !lat.is_finite() || !lng.is_finite() || (lat.abs() < 0.01 && lng.abs() < 0.01) {
        return None;
    }
    let label = ["poi", "district", "road_name"]
        .iter()
        .filter_map(|key| {
            location
                .get(*key)
                .and_then(Value::as_str)
                .filter(|part| !part.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let mut point = Map::new();
    point.insert("lat".to_string(), json!(lat));
    point.insert("lng".to_string(), json!(lng));
    if !label.is_empty() {
        point.insert("label".to_string(), Value::String(label));
    }
    Some(Value::Object(point))
}

fn write_journey(
    data_dir: &Path,
    ok: bool,
    error: Option<&str>,
    month: Option<&str>,
    journey: Option<&Value>,
    now: i64,
) -> Result<(), String> {
    let mut body = Map::new();
    body.insert("ok".to_string(), Value::Bool(ok));
    body.insert(
        "error".to_string(),
        error
            .map(|message| Value::String(message.to_string()))
            .unwrap_or(Value::Null),
    );
    if let Some(month) = month {
        body.insert("month".to_string(), Value::String(month.to_string()));
    }
    body.insert(
        "journey".to_string(),
        journey.cloned().unwrap_or(Value::Null),
    );
    body.insert("at".to_string(), json!(now));
    write_json(&data_dir.join("journey.json"), &Value::Object(body))
}

#[allow(clippy::too_many_arguments)]
fn write_daily(
    data_dir: &Path,
    ok: bool,
    error: Option<&str>,
    daily_mileage: Option<&Value>,
    mileage: Option<&Value>,
    activate_days: Option<&Value>,
    now: i64,
) -> Result<(), String> {
    let mut body = Map::new();
    body.insert("ok".to_string(), Value::Bool(ok));
    body.insert(
        "error".to_string(),
        error
            .map(|message| Value::String(message.to_string()))
            .unwrap_or(Value::Null),
    );
    if let Some(value) = daily_mileage {
        body.insert("daily_mileage".to_string(), value.clone());
    }
    if let Some(value) = mileage {
        body.insert("mileage".to_string(), value.clone());
    }
    if let Some(value) = activate_days {
        body.insert("activate_days".to_string(), value.clone());
    }
    body.insert("at".to_string(), json!(now));
    write_json(&data_dir.join("daily.json"), &Value::Object(body))
}

/// `appendJourneyHistory`: replace the entry with the same `trip_id`, sort by start time and cap.
fn append_journey_history(data_dir: &Path, journey: &Map<String, Value>) -> Result<bool, String> {
    let trip_id = journey
        .get("trip_id")
        .filter(|value| !value.is_null())
        .or_else(|| journey.get("journey_id").filter(|value| !value.is_null()))
        .and_then(js_string);
    let start = journey_point(journey.get("start_location"));
    let end = journey_point(journey.get("end_location"));
    let start_ms = trip_time_ms(js_number(journey.get("start_time")));
    let end_ms = trip_time_ms(js_number(journey.get("end_time")));
    let (Some(trip_id), Some(start), Some(end), Some(start_ms), Some(end_ms)) =
        (trip_id, start, end, start_ms, end_ms)
    else {
        return Ok(false);
    };

    let path = data_dir.join("journey-history.json");
    let _guard = file_lock();
    let mut list = read_json(&path)
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    list.retain(|item| item.get("trip_id").and_then(Value::as_str) != Some(trip_id.as_str()));

    let mut item = Map::new();
    item.insert("trip_id".to_string(), Value::String(trip_id));
    item.insert("start_time".to_string(), json!(start_ms));
    item.insert("end_time".to_string(), json!(end_ms));
    if let Some(odometer) = journey
        .get("trip_odometer")
        .filter(|value| value.is_number())
    {
        item.insert("trip_odometer".to_string(), odometer.clone());
    }
    item.insert("start".to_string(), start);
    item.insert("end".to_string(), end);
    list.push(Value::Object(item));
    list.sort_by(|a, b| {
        let left = a.get("start_time").and_then(Value::as_f64).unwrap_or(0.0);
        let right = b.get("start_time").and_then(Value::as_f64).unwrap_or(0.0);
        left.partial_cmp(&right)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if list.len() > JOURNEY_HISTORY_MAX {
        let drop = list.len() - JOURNEY_HISTORY_MAX;
        list.drain(0..drop);
    }
    write_json(&path, &Value::Array(list))?;
    Ok(true)
}

/// `appendDailyHistory`: one entry per local day, keyed `YYYY-MM-DD`.
fn append_daily_history(
    data_dir: &Path,
    daily_mileage: &Value,
    mileage: Option<&Value>,
    now: i64,
    offset_ms: i64,
) -> Result<(), String> {
    let path = data_dir.join("daily-history.json");
    let _guard = file_lock();
    let mut days = read_json(&path)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut entry = Map::new();
    entry.insert("daily_mileage".to_string(), daily_mileage.clone());
    if let Some(mileage) = mileage {
        entry.insert("mileage".to_string(), mileage.clone());
    }
    entry.insert("at".to_string(), json!(now));
    days.insert(
        nio_core::local_day_key(now, offset_ms),
        Value::Object(entry),
    );
    write_json(&path, &Value::Object(days))
}

/// Mirrors `mergeStatus`: only non-null object entries from the extra status are merged.
pub fn merge_status(target: &mut Value, extra: &Value) {
    let Some(extra_status) = extra
        .get("data")
        .and_then(|data| data.get("status"))
        .and_then(Value::as_object)
    else {
        return;
    };
    let Some(target) = target.as_object_mut() else {
        return;
    };
    let mut data = target
        .get("data")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut status = data
        .get("status")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (key, value) in extra_status {
        if value.is_object() || value.is_array() {
            status.insert(key.clone(), value.clone());
        }
    }
    data.insert("status".to_string(), Value::Object(status));
    target.insert("data".to_string(), Value::Object(data));
}

/// Mirrors the binding check in `readExtra`.
pub fn check_vehicle_binding(payload: &Value, vehicle_id: &str) -> Result<(), NioError> {
    let data = payload.get("data");
    let ids = [
        data.and_then(|data| data.get("vehicle_id")),
        data.and_then(|data| data.get("status"))
            .and_then(|status| status.get("vehicle_id")),
    ];
    for value in ids.into_iter().flatten() {
        let Some(id) = value.as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if id != vehicle_id {
            return Err(NioError::generic("补充数据与当前选车不匹配"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Sign,
    Auth,
    Generic,
}

impl SlotKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sign => "sign",
            Self::Auth => "auth",
            Self::Generic => "generic",
        }
    }
}

/// Mirrors `kindOf` in `scripts/auth-slots.ts`.
fn slot_kind(err: &NioError) -> SlotKind {
    match err.kind {
        NioErrorKind::Sign => SlotKind::Sign,
        NioErrorKind::Auth => SlotKind::Auth,
        NioErrorKind::Generic => {
            let blob = err.message.to_lowercase();
            if blob.contains("sign") {
                return SlotKind::Sign;
            }
            if blob.contains("auth")
                || blob.contains("token")
                || blob.contains("login")
                || blob.contains("unauthor")
                || err.message.contains("未登录")
            {
                return SlotKind::Auth;
            }
            SlotKind::Generic
        }
    }
}

pub fn record_auth_slot(data_dir: &Path, slot: &str, ok: bool, error: Option<&NioError>, now: i64) {
    let path = data_dir.join("auth-slots.json");
    let _guard = file_lock();
    let mut slots = read_json(&path)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let kind = if ok {
        Value::Null
    } else {
        Value::String(
            error
                .map(slot_kind)
                .unwrap_or(SlotKind::Generic)
                .as_str()
                .to_string(),
        )
    };
    slots.insert(slot.to_string(), json!({"ok": ok, "kind": kind, "at": now}));
    let _ = write_json(&path, &Value::Object(slots));
}

fn result_code(payload: &Value) -> Option<String> {
    let object = payload.as_object()?;
    let pick = |key: &str| object.get(key).filter(|value| !value.is_null());
    let value = pick("result_code").or_else(|| pick("resultCode"))?;
    Some(match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => String::new(),
    })
}

async fn fetch_extra<T: Transport, R: Renewer>(
    client: &mut SessionClient<'_, T>,
    url: &str,
    renewer: &mut R,
) -> Result<Value, NioError> {
    let headers = BTreeMap::new();
    let (response, payload) = client.fetch(url, "GET", &headers, None, renewer).await?;
    let Some(payload) = payload else {
        return Err(if response.status >= 400 {
            classify_vehicle_api_failure(None, response.status)
        } else {
            NioError::generic("蔚来 API 不是合法 JSON")
        });
    };
    if response.status >= 400 {
        return Err(classify_vehicle_api_failure(
            Some(&payload),
            response.status,
        ));
    }
    if let Some(code) = result_code(&payload) {
        if !code.is_empty() && code != "success" && code != "0000" {
            return Err(classify_vehicle_api_failure(
                Some(&payload),
                response.status,
            ));
        }
    }
    // `fetchFromApi` normalises the RVS shape (flat `data.tyre` -> `data.status.tyre_status`).
    Ok(nio_fetch::normalize_rvs_payload(&payload))
}

fn status_failure(ctx: &ExtraContext<'_>, err: &NioError) -> String {
    record_auth_slot(ctx.data_dir, "status", false, Some(err), ctx.now);
    format!("车况整包失败：{}", err.message)
}

/// Fetches the status pack and merges its `data.status` into `payload`; records auth slot.
pub async fn enrich_status<T: Transport, R: Renewer>(
    client: &mut SessionClient<'_, T>,
    renewer: &mut R,
    ctx: &ExtraContext<'_>,
    url: Option<&str>,
    payload: &mut Value,
) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(url) = url else {
        return notes;
    };
    let fetched = match fetch_extra(client, url, renewer).await {
        Ok(raw) => match check_vehicle_binding(&raw, ctx.vehicle_id) {
            Ok(()) => Ok(raw),
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };
    match fetched {
        Ok(raw) => {
            merge_status(payload, &raw);
            record_auth_slot(ctx.data_dir, "status", true, None, ctx.now);
            notes.push("车况整包已合并".to_string());
        }
        Err(err) => notes.push(status_failure(ctx, &err)),
    }
    notes
}

async fn fetch_journey<T: Transport, R: Renewer>(
    client: &mut SessionClient<'_, T>,
    renewer: &mut R,
    ctx: &ExtraContext<'_>,
    url: &str,
) -> Result<bool, NioError> {
    let raw = fetch_extra(client, url, renewer).await?;
    check_vehicle_binding(&raw, ctx.vehicle_id)?;
    let data = raw.get("data").and_then(Value::as_object);
    let month = data
        .and_then(|data| data.get("ai_month_report"))
        .and_then(Value::as_object)
        .and_then(|report| report.get("month"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let journey = data
        .and_then(|data| data.get("journey"))
        .and_then(Value::as_object);
    let journey_value = journey.map(|journey| Value::Object(journey.clone()));
    write_journey(
        ctx.data_dir,
        true,
        None,
        month.as_deref(),
        journey_value.as_ref(),
        ctx.now,
    )
    .map_err(NioError::generic)?;
    match journey {
        Some(journey) => append_journey_history(ctx.data_dir, journey).map_err(NioError::generic),
        None => Ok(false),
    }
}

async fn fetch_daily<T: Transport, R: Renewer>(
    client: &mut SessionClient<'_, T>,
    renewer: &mut R,
    ctx: &ExtraContext<'_>,
    url: &str,
) -> Result<(), NioError> {
    let raw = fetch_extra(client, url, renewer).await?;
    check_vehicle_binding(&raw, ctx.vehicle_id)?;
    let data = raw.get("data").and_then(Value::as_object);
    let number = |key: &str| {
        data.and_then(|data| data.get(key))
            .filter(|value| value.is_number())
    };
    let daily_mileage = number("daily_mileage");
    let mileage = number("mileage");
    let activate_days = number("activate_days");
    write_daily(
        ctx.data_dir,
        true,
        None,
        daily_mileage,
        mileage,
        activate_days,
        ctx.now,
    )
    .map_err(NioError::generic)?;
    if let Some(daily_mileage) = daily_mileage {
        append_daily_history(ctx.data_dir, daily_mileage, mileage, ctx.now, ctx.offset_ms)
            .map_err(NioError::generic)?;
    }
    Ok(())
}

/// Fetches journey and daily extras, writing their files, histories and auth slots.
pub async fn enrich_journey_daily<T: Transport, R: Renewer>(
    client: &mut SessionClient<'_, T>,
    renewer: &mut R,
    ctx: &ExtraContext<'_>,
    journey_url: Option<&str>,
    daily_url: Option<&str>,
) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(url) = journey_url {
        match fetch_journey(client, renewer, ctx, url).await {
            Ok(kept) => {
                record_auth_slot(ctx.data_dir, "journey", true, None, ctx.now);
                notes.push(if kept {
                    "最近行程已更新并记入路径".to_string()
                } else {
                    "最近行程已更新".to_string()
                });
            }
            Err(err) => {
                record_auth_slot(ctx.data_dir, "journey", false, Some(&err), ctx.now);
                let _ = write_journey(ctx.data_dir, false, Some(&err.message), None, None, ctx.now);
                notes.push(format!("最近行程失败：{}", err.message));
            }
        }
    }
    if let Some(url) = daily_url {
        match fetch_daily(client, renewer, ctx, url).await {
            Ok(()) => {
                record_auth_slot(ctx.data_dir, "daily", true, None, ctx.now);
                notes.push("当日里程已更新".to_string());
            }
            Err(err) => {
                record_auth_slot(ctx.data_dir, "daily", false, Some(&err), ctx.now);
                let _ = write_daily(
                    ctx.data_dir,
                    false,
                    Some(&err.message),
                    None,
                    None,
                    None,
                    ctx.now,
                );
                notes.push(format!("当日里程失败：{}", err.message));
            }
        }
    }
    notes
}
