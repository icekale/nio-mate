//! Stock-watch (库存监控) polling, persistence, desktop alerts and HTTP triggers, ported from
//! `scripts/stock-watch.ts` and `scripts/stock-watch-api.ts`.
//!
//! Self-hosted/test override: `NIO_STOCK_WATCH_API_URL` replaces the `goodsDetail` endpoint
//! (loopback mock servers in tests); the default stays the real vtravel endpoint.
//! `NIO_STOCK_WATCH_URL` overrides the `swap` target URL exactly like the Node scheduler.

use crate::checkin::{now_ms, write_json_atomic};
use nio_fetch::{HttpRequest, Transport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub const DEFAULT_POLL_SEC: i64 = 300;
pub const MIN_POLL_SEC: i64 = 60;
pub const API_URL: &str =
    "https://vtravel.link2shops.com/vfuliApi/api/client/ypJyActivity/goodsDetail";
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const REFERER: &str = "https://vtravel.link2shops.com/yiyuan/";
const ORIGIN: &str = "https://vtravel.link2shops.com";
const INTER_TARGET_DELAY_MS: u64 = 2000;
const RETRY_DELAY_MS: u64 = 3000;
const MAX_BODY_BYTES: usize = 512 * 1024;
const SCHEDULE_DETAIL: &str = "换电订单 + 驾享订单";
const SWAP_TARGET_URL: &str = "https://vtravel.link2shops.com/yiyuan/#/detail?activityId=7979aea378db4b81ad4e9ab7e7511e67&goodsId=4cfd2723db544cd9b00ad7dd6a1860c1&channelId=73b34182aaed4559b56e5504801f557b&platformTp=T0098";
const DRIVE_TARGET_URL: &str = "https://vtravel.link2shops.com/yiyuan/#/detail?activityId=5b72b19680554b599eba64602e60fe51&goodsId=e4b87b60ae004fc49dae48046269151a&channelId=73b34182aaed4559b56e5504801f557b&platformTp=T0099";

pub const VALID_STATUSES: [&str; 5] = ["in_stock", "out_of_stock", "unknown", "error", "disabled"];

pub type SleepFn = Arc<dyn Fn(u64) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockWatchTarget {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YiyuanParams {
    pub activity_id: String,
    pub goods_id: String,
    pub channel_id: String,
    pub platform_tp: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockWatchItemSnapshot {
    pub id: String,
    pub name: String,
    pub ok: bool,
    pub status: String,
    pub label: String,
    pub detected_text: Option<String>,
    pub evidence: Option<String>,
    pub response_fingerprint: Option<String>,
    pub goods_name: Option<String>,
    pub at: i64,
    pub error: Option<String>,
    pub url: String,
    pub alert: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockWatchState {
    pub items: Vec<StockWatchItemSnapshot>,
    pub poll_sec: i64,
    pub cookie_configured: bool,
    pub token_configured: bool,
}

#[derive(Clone)]
pub struct StockWatchJob {
    pub data_dir: PathBuf,
    pub env_file: PathBuf,
    pub env: BTreeMap<String, String>,
    pub sidecar_url: Option<String>,
    pub sleep: Option<SleepFn>,
}

impl StockWatchJob {
    pub fn new(
        data_dir: PathBuf,
        env_file: PathBuf,
        env: BTreeMap<String, String>,
        sidecar_url: Option<String>,
    ) -> Self {
        Self {
            data_dir,
            env_file,
            env,
            sidecar_url,
            sleep: None,
        }
    }
}

// ---------------------------------------------------------------- JS-compatible helpers

fn js_number_value(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.0),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f64>().ok().filter(|f| f.is_finite())
            }
        }
        Value::Array(a) if a.is_empty() => Some(0.0),
        Value::Array(a) if a.len() == 1 => js_number_value(a.first()),
        _ => None,
    }
}

fn js_num_to_string(n: Option<f64>) -> String {
    match n {
        None => "NaN".to_string(),
        Some(v) if !v.is_finite() => {
            if v.is_nan() {
                "NaN".to_string()
            } else if v > 0.0 {
                "Infinity".to_string()
            } else {
                "-Infinity".to_string()
            }
        }
        Some(0.0) => "0".to_string(),
        Some(v) if v.fract() == 0.0 && v.abs() < 1e21 => format!("{}", v as i64),
        Some(v) => format!("{v}"),
    }
}

fn js_to_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_num_to_string(n.as_f64()),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(js_to_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn js_interp(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(v) => js_to_string(v),
    }
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
        _ => false,
    }
}

fn js_parse_int(raw: &str) -> Option<i64> {
    let s = raw.trim_start();
    let (sign, rest) = if let Some(r) = s.strip_prefix('-') {
        (-1i64, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (1, r)
    } else {
        (1, s)
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let n = digits.parse::<i64>().unwrap_or(i64::MAX);
    Some(sign * n)
}

// ---------------------------------------------------------------- env / config

fn env_trim<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(|v| v.trim())
}

/// Mirrors `reloadStockWatchEnv`: process env proved by the caller, overlaid with the
/// current `config.env` file contents (file wins, matching dotenv `override: true`).
pub fn effective_env(job: &StockWatchJob) -> BTreeMap<String, String> {
    let mut env = job.env.clone();
    if let Ok(text) = std::fs::read_to_string(&job.env_file) {
        for (key, value) in crate::workspace::parse_env_file(&text) {
            if let Some(text) = value.as_str() {
                env.insert(key, text.to_string());
            }
        }
    }
    env
}

pub fn normalize_poll_sec_str(raw: &str) -> i64 {
    match js_parse_int(raw) {
        Some(n) => n.max(MIN_POLL_SEC),
        None => DEFAULT_POLL_SEC,
    }
}

/// Mirrors `normalizeStockWatchPollSec(Number(body.pollSec))`.
pub fn normalize_poll_sec_value(value: Option<&Value>) -> i64 {
    let number = js_number_value(value);
    match js_parse_int(&js_num_to_string(number)) {
        Some(n) => n.max(MIN_POLL_SEC),
        None => DEFAULT_POLL_SEC,
    }
}

pub fn get_poll_sec(env: &BTreeMap<String, String>) -> i64 {
    let raw = env
        .get("NIO_STOCK_WATCH_POLL_SEC")
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .unwrap_or("300");
    normalize_poll_sec_str(raw)
}

pub fn get_cookie(env: &BTreeMap<String, String>) -> String {
    env_trim(env, "NIO_STOCK_WATCH_COOKIE")
        .unwrap_or("")
        .to_string()
}

pub fn get_token(env: &BTreeMap<String, String>) -> String {
    env_trim(env, "NIO_STOCK_WATCH_TOKEN")
        .unwrap_or("")
        .to_string()
}

pub fn build_stock_cookie(cookie: &str, token: &str) -> String {
    let mut parts: Vec<String> = cookie
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty() && !part.to_lowercase().starts_with("szcrtoken="))
        .map(str::to_string)
        .collect();
    if !token.is_empty() {
        parts.push(format!("SZCRtoken={token}"));
    }
    parts.join("; ")
}

pub fn build_cookie(env: &BTreeMap<String, String>) -> String {
    build_stock_cookie(&get_cookie(env), &get_token(env))
}

pub fn has_stock_watch_auth(env: &BTreeMap<String, String>) -> bool {
    !build_cookie(env).is_empty()
}

pub fn stock_watch_headers(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    headers.insert("Content-Type".to_string(), "application/json".to_string());
    headers.insert("User-Agent".to_string(), USER_AGENT.to_string());
    headers.insert("Referer".to_string(), REFERER.to_string());
    headers.insert("Origin".to_string(), ORIGIN.to_string());
    let cookie = build_cookie(env);
    if !cookie.is_empty() {
        headers.insert("Cookie".to_string(), cookie);
    }
    let token = get_token(env);
    if !token.is_empty() {
        headers.insert("token".to_string(), token);
    }
    headers
}

pub fn get_targets(env: &BTreeMap<String, String>) -> Vec<StockWatchTarget> {
    let override_url = env_trim(env, "NIO_STOCK_WATCH_URL")
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    vec![
        StockWatchTarget {
            id: "swap".to_string(),
            name: "换电订单".to_string(),
            url: override_url.unwrap_or_else(|| SWAP_TARGET_URL.to_string()),
        },
        StockWatchTarget {
            id: "drive".to_string(),
            name: "驾享订单".to_string(),
            url: DRIVE_TARGET_URL.to_string(),
        },
    ]
}

pub fn stock_watch_file(data_dir: &Path) -> PathBuf {
    data_dir.join("stock-watch.json")
}

pub fn schedule_detail() -> &'static str {
    SCHEDULE_DETAIL
}

// ---------------------------------------------------------------- parsing / redaction

pub fn parse_yiyuan_url(url: &str) -> Option<YiyuanParams> {
    let parsed = Url::parse(url).ok()?;
    let fragment = parsed.fragment().unwrap_or("");
    let query = if let Some((_, rest)) = fragment.split_once('?') {
        rest.to_string()
    } else {
        parsed.query().unwrap_or("").to_string()
    };
    let params: BTreeMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let get = |key: &str| params.get(key).filter(|v| !v.is_empty()).cloned();
    Some(YiyuanParams {
        activity_id: get("activityId")?,
        goods_id: get("goodsId")?,
        channel_id: get("channelId")?,
        platform_tp: get("platformTp")?,
    })
}

fn item_goods_id(item: &Map<String, Value>) -> String {
    let raw = item
        .get("goodsId")
        .filter(|v| !v.is_null())
        .or_else(|| item.get("id").filter(|v| !v.is_null()));
    match raw {
        Some(v) => js_to_string(v),
        None => String::new(),
    }
}

fn item_goods_name(item: &Map<String, Value>) -> Option<String> {
    let raw = ["goodsName", "name", "title"]
        .iter()
        .find_map(|key| item.get(*key).filter(|v| !v.is_null()))?;
    let name = js_to_string(raw);
    if name.trim().is_empty() {
        None
    } else {
        Some(name)
    }
}

pub fn is_in_stock(item: &Map<String, Value>) -> bool {
    let stock = js_number_value(item.get("stock"));
    let stock_status = js_number_value(item.get("stockStatus"));
    if stock.is_some_and(|v| v > 0.0) {
        return true;
    }
    stock_status == Some(1.0)
}

fn walk_records<'a>(value: &'a Value, out: &mut Vec<&'a Map<String, Value>>) {
    match value {
        Value::Array(items) => {
            for item in items {
                walk_records(item, out);
            }
        }
        Value::Object(map) => {
            out.push(map);
            for child in map.values() {
                walk_records(child, out);
            }
        }
        _ => {}
    }
}

pub fn find_goods_map<'a>(
    raw: &'a Map<String, Value>,
    goods_id: &str,
) -> Option<&'a Map<String, Value>> {
    if let Some(Value::Object(map)) = raw.get("goodsMap") {
        return Some(map);
    }
    let mut records: Vec<&Map<String, Value>> = vec![raw];
    for child in raw.values() {
        walk_records(child, &mut records);
    }
    records
        .iter()
        .copied()
        .find(|item| {
            item_goods_id(item) == goods_id
                && (item.contains_key("stock") || item.contains_key("stockStatus"))
        })
        .or_else(|| {
            records
                .iter()
                .copied()
                .find(|item| item.contains_key("stock") && item.contains_key("stockStatus"))
        })
}

fn json_cell(goods: &Map<String, Value>, key: &str) -> String {
    let value = goods.get(key).unwrap_or(&Value::Null);
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

pub fn stock_fingerprint(goods: Option<&Map<String, Value>>) -> Option<String> {
    let goods = goods?;
    Some(format!(
        "{{\"id\":{},\"name\":{},\"stock\":{},\"stockStatus\":{},\"btnName\":{},\"jumpBtnName\":{},\"soldOutPrompt\":{}}}",
        json_cell(goods, "id"),
        json_cell(goods, "name"),
        json_cell(goods, "stock"),
        json_cell(goods, "stockStatus"),
        json_cell(goods, "btnName"),
        json_cell(goods, "jumpBtnName"),
        json_cell(goods, "soldOutPrompt"),
    ))
}

fn sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    [
        "mobile",
        "phone",
        "token",
        "cookie",
        "authorization",
        "secret",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn redact_stock_response(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(redact_stock_response).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if sensitive_key(key) {
                    out.insert(key.clone(), Value::String("[redacted]".to_string()));
                    continue;
                }
                if key == "goodsIntroduction" || key == "appGoodsIntroduction" {
                    let text = match child {
                        Value::String(s) => s.clone(),
                        Value::Null => "\"\"".to_string(),
                        other => {
                            serde_json::to_string(other).unwrap_or_else(|_| "null".to_string())
                        }
                    };
                    let len = text.encode_utf16().count();
                    out.insert(key.clone(), Value::String(format!("[已省略 {len} 字符]")));
                    continue;
                }
                out.insert(key.clone(), redact_stock_response(child));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

// ---------------------------------------------------------------- state persistence

fn normalize_item_snapshot(
    raw: &Value,
    target: &StockWatchTarget,
) -> Option<StockWatchItemSnapshot> {
    let item = raw.as_object()?;
    let status = item.get("status").and_then(Value::as_str)?;
    if !VALID_STATUSES.contains(&status) {
        return None;
    }
    let opt_string = |key: &str| item.get(key).filter(|v| !v.is_null()).map(js_to_string);
    let label = match item.get("label") {
        None | Some(Value::Null) => "尚未检查".to_string(),
        Some(v) => js_to_string(v),
    };
    let at = js_number_value(item.get("at")).unwrap_or(0.0);
    let url = match item.get("url") {
        None | Some(Value::Null) => target.url.clone(),
        Some(v) => js_to_string(v),
    };
    Some(StockWatchItemSnapshot {
        id: target.id.clone(),
        name: target.name.clone(),
        ok: js_truthy(item.get("ok")),
        status: status.to_string(),
        label,
        detected_text: opt_string("detectedText"),
        evidence: opt_string("evidence"),
        response_fingerprint: opt_string("responseFingerprint"),
        goods_name: opt_string("goodsName"),
        at: if at == 0.0 { 0 } else { at as i64 },
        error: opt_string("error"),
        url,
        alert: js_truthy(item.get("alert")),
    })
}

fn read_saved_items(
    data_dir: &Path,
    env: &BTreeMap<String, String>,
) -> BTreeMap<String, StockWatchItemSnapshot> {
    let mut map = BTreeMap::new();
    let Some(raw) = crate::checkin::read_json_file(&stock_watch_file(data_dir)) else {
        return map;
    };
    let Some(root) = raw.as_object() else {
        return map;
    };
    let targets = get_targets(env);
    if let Some(items) = root.get("items").and_then(Value::as_array) {
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let Some(id) = obj.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(target) = targets.iter().find(|t| t.id == id) else {
                continue;
            };
            if let Some(normalized) = normalize_item_snapshot(item, target) {
                map.insert(normalized.id.clone(), normalized);
            }
        }
        return map;
    }
    // Legacy single-product format.
    if root.get("url").is_some_and(Value::is_string) {
        let target = targets
            .iter()
            .find(|t| t.id == "swap")
            .cloned()
            .unwrap_or_else(|| StockWatchTarget {
                id: "swap".to_string(),
                name: "换电订单".to_string(),
                url: SWAP_TARGET_URL.to_string(),
            });
        if let Some(normalized) = normalize_item_snapshot(&raw, &target) {
            map.insert(normalized.id.clone(), normalized);
        }
    }
    map
}

fn placeholder_item(target: &StockWatchTarget) -> StockWatchItemSnapshot {
    StockWatchItemSnapshot {
        id: target.id.clone(),
        name: target.name.clone(),
        ok: false,
        status: "unknown".to_string(),
        label: "尚未检查".to_string(),
        detected_text: None,
        evidence: None,
        response_fingerprint: None,
        goods_name: None,
        at: 0,
        error: None,
        url: target.url.clone(),
        alert: false,
    }
}

fn write_state(
    data_dir: &Path,
    env: &BTreeMap<String, String>,
    items: Vec<StockWatchItemSnapshot>,
) -> Result<StockWatchState, String> {
    let state = StockWatchState {
        items,
        poll_sec: get_poll_sec(env),
        cookie_configured: !get_cookie(env).is_empty(),
        token_configured: !get_token(env).is_empty(),
    };
    let file = stock_watch_file(data_dir);
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let value = serde_json::to_value(&state).map_err(|e| e.to_string())?;
    write_json_atomic(&file, &value)?;
    Ok(state)
}

pub fn load_state(job: &StockWatchJob) -> StockWatchState {
    let env = effective_env(job);
    let saved = read_saved_items(&job.data_dir, &env);
    let items = get_targets(&env)
        .into_iter()
        .map(|target| {
            saved
                .get(&target.id)
                .cloned()
                .unwrap_or_else(|| placeholder_item(&target))
        })
        .collect();
    StockWatchState {
        items,
        poll_sec: get_poll_sec(&env),
        cookie_configured: !get_cookie(&env).is_empty(),
        token_configured: !get_token(&env).is_empty(),
    }
}

pub fn ack_alert(job: &StockWatchJob, target_id: Option<&str>) -> StockWatchState {
    let env = effective_env(job);
    let state = load_state(job);
    let filter = target_id.filter(|id| !id.is_empty());
    let items = state
        .items
        .into_iter()
        .map(|mut item| {
            if filter.is_none() || filter == Some(item.id.as_str()) {
                item.alert = false;
            }
            item
        })
        .collect();
    write_state(&job.data_dir, &env, items).unwrap_or_else(|_| load_state(job))
}

// ---------------------------------------------------------------- config.env writes

fn write_env_updates(path: &Path, updates: &Map<String, Value>) -> Result<(), String> {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let next = crate::workspace::apply_env_updates(&content, updates);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    nio_auth::write_private_atomic(path, next.as_bytes()).map_err(|e| e.to_string())
}

pub fn save_auth(
    job: &StockWatchJob,
    cookie: Option<&str>,
    token: Option<&str>,
) -> Result<(), String> {
    let mut updates = Map::new();
    if let Some(cookie) = cookie {
        updates.insert(
            "NIO_STOCK_WATCH_COOKIE".to_string(),
            Value::String(cookie.trim().to_string()),
        );
    }
    if let Some(token) = token {
        updates.insert(
            "NIO_STOCK_WATCH_TOKEN".to_string(),
            Value::String(token.trim().to_string()),
        );
    }
    if updates.is_empty() {
        return Ok(());
    }
    write_env_updates(&job.env_file, &updates)
}

pub fn save_poll_sec(job: &StockWatchJob, value: Option<&Value>) -> Result<i64, String> {
    let normalized = normalize_poll_sec_value(value);
    let mut updates = Map::new();
    updates.insert(
        "NIO_STOCK_WATCH_POLL_SEC".to_string(),
        Value::String(normalized.to_string()),
    );
    write_env_updates(&job.env_file, &updates)?;
    Ok(normalized)
}

// ---------------------------------------------------------------- target check

pub struct TargetCheck {
    pub item: StockWatchItemSnapshot,
    pub raw_response: Option<Value>,
}

fn empty_item_snapshot(
    target: &StockWatchTarget,
    status: &str,
    label: &str,
    error: Option<String>,
    prev: Option<&StockWatchItemSnapshot>,
) -> StockWatchItemSnapshot {
    let prev_status = prev.map(|p| p.status.as_str());
    StockWatchItemSnapshot {
        id: target.id.clone(),
        name: target.name.clone(),
        ok: status != "error" && status != "disabled",
        status: status.to_string(),
        label: label.to_string(),
        detected_text: None,
        evidence: error.clone(),
        response_fingerprint: None,
        goods_name: None,
        at: now_ms(),
        error,
        url: target.url.clone(),
        alert: status == "in_stock" && prev_status != Some("in_stock"),
    }
}

fn check_target_with<'a, T: Transport + Sync>(
    transport: &'a T,
    env: &'a BTreeMap<String, String>,
    target: &'a StockWatchTarget,
    prev: Option<&'a StockWatchItemSnapshot>,
) -> Pin<Box<dyn Future<Output = TargetCheck> + Send + 'a>> {
    let response_error = move |message: String| TargetCheck {
        item: empty_item_snapshot(target, "error", "检查失败", Some(message), prev),
        raw_response: None,
    };
    let target = target.clone();
    Box::pin(async move {
        let Some(params) = parse_yiyuan_url(&target.url) else {
            return TargetCheck {
                item: empty_item_snapshot(
                    &target,
                    "error",
                    "链接无效",
                    Some("无法解析商品链接参数".to_string()),
                    prev,
                ),
                raw_response: None,
            };
        };
        let api_url = env_trim(env, "NIO_STOCK_WATCH_API_URL")
            .filter(|v| !v.is_empty())
            .unwrap_or(API_URL)
            .to_string();
        let Ok(url) = Url::parse(&api_url) else {
            return response_error("接口地址无效".to_string());
        };
        let body = serde_json::to_string(&params).unwrap_or_default();
        let response = match transport
            .send(HttpRequest {
                url,
                method: "POST".to_string(),
                headers: stock_watch_headers(env),
                body: Some(body),
            })
            .await
        {
            Ok(response) => response,
            Err(err) => return response_error(err),
        };
        let raw: Value = match serde_json::from_slice(&response.body) {
            Ok(value) => value,
            Err(err) => return response_error(err.to_string()),
        };
        let Some(raw_map) = raw.as_object() else {
            return response_error("接口返回格式异常".to_string());
        };
        let code = js_number_value(raw_map.get("code"));
        if code != Some(0.0) {
            let message = match raw_map.get("msg") {
                Some(v) if !v.is_null() => js_to_string(v),
                _ => format!("接口错误 ({})", js_num_to_string(code)),
            };
            return response_error(message);
        }
        let goods = find_goods_map(raw_map, &params.goods_id);
        let logged_in = has_stock_watch_auth(env);
        let fingerprint = stock_fingerprint(goods);
        let prev_fp = prev
            .and_then(|p| p.response_fingerprint.as_deref())
            .filter(|fp| !fp.is_empty());
        let response_changed = fingerprint
            .as_deref()
            .filter(|fp| !fp.is_empty())
            .is_some_and(|fp| prev_fp.is_some_and(|prior| prior != fp));
        let stock = goods.and_then(|g| js_number_value(g.get("stock")));
        let stock_status = goods.and_then(|g| js_number_value(g.get("stockStatus")));
        let stock_ready = stock.is_some_and(|v| v > 0.0);
        let status_ready = stock_status == Some(1.0);
        let mut status = "out_of_stock".to_string();
        let mut label = "商品库存不足".to_string();
        let mut detected_text = Some("商品库存不足".to_string());
        let goods_name = goods.and_then(item_goods_name);
        if let Some(goods) = goods {
            if is_in_stock(goods) {
                status = "in_stock".to_string();
                label = "有货".to_string();
                detected_text = Some(if stock_ready {
                    format!("stock={}", js_num_to_string(stock))
                } else {
                    format!("stockStatus={}", js_interp(goods.get("stockStatus")))
                });
            }
        } else if !logged_in {
            status = "unknown".to_string();
            label = "无法确认（未登录）".to_string();
            detected_text = None;
        } else {
            status = "unknown".to_string();
            label = "无法确认".to_string();
            detected_text = None;
        }
        let field_text = |key: &str| match goods.and_then(|g| g.get(key)) {
            Some(v) if !v.is_null() => js_to_string(v),
            _ => "无字段".to_string(),
        };
        let evidence = [
            format!(
                "stock={}",
                if goods.is_some() {
                    field_text("stock")
                } else {
                    "无 goodsMap".to_string()
                }
            ),
            format!(
                "stockStatus={}",
                if goods.is_some() {
                    field_text("stockStatus")
                } else {
                    "无 goodsMap".to_string()
                }
            ),
            format!(
                "有货条件：stock>0 {}，stockStatus=1 {}",
                if stock_ready { "满足" } else { "不满足" },
                if status_ready { "满足" } else { "不满足" }
            ),
            if response_changed {
                "响应有变化".to_string()
            } else if prev_fp.is_some() {
                "响应无变化".to_string()
            } else {
                "首次记录响应".to_string()
            },
        ]
        .join("；");
        let prev_alert = prev.is_some_and(|p| p.alert);
        let prev_status = prev.map(|p| p.status.as_str());
        let alert = prev_alert
            || (status == "in_stock" && prev_status != Some("in_stock"))
            || response_changed;
        TargetCheck {
            item: StockWatchItemSnapshot {
                id: target.id.clone(),
                name: target.name.clone(),
                ok: true,
                status,
                label,
                detected_text,
                evidence: Some(evidence),
                response_fingerprint: fingerprint,
                goods_name,
                at: now_ms(),
                error: None,
                url: target.url.clone(),
                alert,
            },
            raw_response: Some(redact_stock_response(&raw)),
        }
    })
}

// ---------------------------------------------------------------- fetch-log / alerts

async fn post_fetch_log(
    sidecar_url: Option<&str>,
    level: &str,
    message: &str,
    detail: Option<&Value>,
) {
    let Some(base) = sidecar_url.map(str::trim).filter(|value| !value.is_empty()) else {
        return;
    };
    let url = format!("{}/__internal/fetch-log", base.trim_end_matches('/'));
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return;
    };
    let mut body = json!({"slot": "stock_watch", "level": level, "message": message});
    if let Some(detail) = detail {
        body["detail"] = detail.clone();
    }
    match client.post(url).json(&body).send().await {
        Ok(response) if response.status().is_success() => {}
        Ok(response) => eprintln!(
            "[stock-watch] fetch-log 写入失败: HTTP {}",
            response.status().as_u16()
        ),
        Err(err) => eprintln!("[stock-watch] fetch-log 写入失败: {err}"),
    }
}

/// Node `fetch-log.ts` `sanitizeRawPayload`: keep the redacted raw payload unless its JSON
/// exceeds 800,000 chars, then replace it with a truncated preview. The preview is sized so
/// the serialized wrapper stays within the same cap (Node re-sanitizes on receipt).
pub fn sanitize_raw_payload(value: &Value) -> Value {
    const MAX_RAW_JSON_CHARS: usize = 800_000;
    let json = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    let chars: Vec<char> = json.chars().collect();
    if chars.len() <= MAX_RAW_JSON_CHARS {
        return value.clone();
    }
    let message = "响应体过大，以下为截断预览（可复制后在编辑器中查看完整文件 data/*.json）";
    let mut preview_len = MAX_RAW_JSON_CHARS;
    loop {
        let preview: String = chars.iter().take(preview_len).collect();
        let candidate = json!({
            "_truncated": true,
            "originalSizeChars": chars.len(),
            "message": message,
            "preview": preview,
        });
        let len = serde_json::to_string(&candidate)
            .map(|text| text.chars().count())
            .unwrap_or(usize::MAX);
        if len <= MAX_RAW_JSON_CHARS || preview_len == 0 {
            return candidate;
        }
        preview_len = preview_len.saturating_sub(len - MAX_RAW_JSON_CHARS);
    }
}

fn summary_message(state: &StockWatchState) -> String {
    state
        .items
        .iter()
        .map(|item| match (&item.status[..], &item.error) {
            ("error", Some(error)) => format!("{} 检查失败：{error}", item.name),
            _ => format!("{} {}", item.name, item.label),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn log_detail(state: &StockWatchState, api_url: &str, responses: &[(String, Value)]) -> Value {
    let mut raw_response = Map::new();
    for (name, raw) in responses {
        raw_response.insert(name.clone(), raw.clone());
    }
    json!({
        "kind": "stock_watch",
        "result": "success",
        "pollSec": state.poll_sec,
        "cookieConfigured": state.cookie_configured,
        "tokenConfigured": state.token_configured,
        "apiRequest": {
            "method": "POST",
            "url": api_url,
            "body": "各商品使用自身 activityId、goodsId、channelId、platformTp",
        },
        "rawResponse": sanitize_raw_payload(&Value::Object(raw_response)),
        "items": state.items.iter().map(|item| json!({
            "id": item.id,
            "name": item.name,
            "label": item.label,
            "status": item.status,
            "detectedText": item.detected_text,
            "evidence": item.evidence,
            "goodsName": item.goods_name,
            "at": item.at,
            "error": item.error,
        })).collect::<Vec<_>>(),
    })
}

fn notification_body(item: &StockWatchItemSnapshot) -> String {
    if item.status != "in_stock" {
        return item.label.clone();
    }
    match item.goods_name.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("{name} 现在有货了"),
        None => "监控的商品现在有货了".to_string(),
    }
}

fn deliver_alerts(
    job: &StockWatchJob,
    env: &BTreeMap<String, String>,
    state: StockWatchState,
) -> Result<StockWatchState, String> {
    let pending: Vec<&StockWatchItemSnapshot> =
        state.items.iter().filter(|item| item.alert).collect();
    if pending.is_empty() {
        return Ok(state);
    }
    let queue = env_trim(env, "NIO_DESKTOP_NOTIFY_FILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    if let Some(queue) = queue {
        for item in &pending {
            let title = format!(
                "{}{}",
                item.name,
                if item.status == "in_stock" {
                    " 有货"
                } else {
                    " 库存更新"
                }
            );
            let body = notification_body(item);
            if crate::vehicle_alerts::enqueue_desktop_notification(
                &queue,
                &title,
                &body,
                "stock",
                now_ms(),
            )
            .is_none()
            {
                // Keep pending alert flags so the next run retries delivery.
                return Ok(state);
            }
        }
    }
    let pending_ids: Vec<String> = pending.iter().map(|item| item.id.clone()).collect();
    let items = state
        .items
        .into_iter()
        .map(|mut item| {
            if pending_ids.contains(&item.id) {
                item.alert = false;
            }
            item
        })
        .collect();
    write_state(&job.data_dir, env, items)
}

fn sleep(job: &StockWatchJob, ms: u64) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
    let sleep_fn = job.sleep.clone();
    Box::pin(async move {
        match sleep_fn {
            Some(sleep_fn) => sleep_fn(ms).await,
            None => tokio::time::sleep(Duration::from_millis(ms)).await,
        }
    })
}

// ---------------------------------------------------------------- check entry point

pub async fn check_stock_watch_with<T: Transport + Sync>(
    transport: &T,
    job: &StockWatchJob,
    target_id: Option<&str>,
    log: bool,
) -> Result<StockWatchState, String> {
    let env = effective_env(job);
    let filter = target_id.filter(|id| !id.is_empty());
    let api_url = env_trim(&env, "NIO_STOCK_WATCH_API_URL")
        .filter(|v| !v.is_empty())
        .unwrap_or(API_URL)
        .to_string();
    if log {
        post_fetch_log(job.sidecar_url.as_deref(), "info", "库存 · 开始检查…", None).await;
    }
    let result: Result<StockWatchState, String> = async {
        let all_targets = get_targets(&env);
        let targets: Vec<StockWatchTarget> = all_targets
            .iter()
            .filter(|target| filter.is_none() || filter == Some(target.id.as_str()))
            .cloned()
            .collect();
        let saved = read_saved_items(&job.data_dir, &env);
        let mut items = Vec::new();
        let mut responses: Vec<(String, Value)> = Vec::new();
        for (index, target) in targets.iter().enumerate() {
            if index > 0 {
                sleep(job, INTER_TARGET_DELAY_MS).await;
            }
            let prev = saved.get(&target.id);
            let mut checked = check_target_with(transport, &env, target, prev).await;
            if checked
                .item
                .error
                .as_deref()
                .is_some_and(|error| error.contains("频繁"))
            {
                sleep(job, RETRY_DELAY_MS).await;
                checked = check_target_with(transport, &env, target, prev).await;
            }
            items.push(checked.item);
            responses.push((
                target.name.clone(),
                checked.raw_response.unwrap_or(Value::Null),
            ));
        }
        if let Some(id) = filter {
            let existing = read_saved_items(&job.data_dir, &env);
            for target in &all_targets {
                if target.id == id {
                    continue;
                }
                items.push(
                    existing
                        .get(&target.id)
                        .cloned()
                        .unwrap_or_else(|| placeholder_item(target)),
                );
            }
            items.sort_by_key(|item| {
                all_targets
                    .iter()
                    .position(|target| target.id == item.id)
                    .unwrap_or(usize::MAX)
            });
        }
        let state = write_state(&job.data_dir, &env, items)?;
        let state = deliver_alerts(job, &env, state)?;
        if log {
            post_fetch_log(
                job.sidecar_url.as_deref(),
                "success",
                &format!("库存 · {}", summary_message(&state)),
                Some(&log_detail(&state, &api_url, &responses)),
            )
            .await;
        }
        Ok(state)
    }
    .await;
    if let Err(message) = &result {
        if log {
            post_fetch_log(
                job.sidecar_url.as_deref(),
                "error",
                &format!("库存 · 检查失败：{message}"),
                Some(&json!({
                    "kind": "stock_watch",
                    "result": "error",
                    "reason": message,
                })),
            )
            .await;
        }
    }
    result
}

/// 15s-timeout reqwest transport for the goodsDetail endpoint (Node `AbortSignal.timeout(15_000)`).
struct StockTransport {
    client: reqwest::Client,
}

impl StockTransport {
    fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }
}

impl Transport for StockTransport {
    async fn send(&self, request: HttpRequest) -> Result<nio_fetch::HttpResponse, String> {
        let method =
            reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|e| e.to_string())?;
        let mut builder = self.client.request(method, request.url);
        for (key, value) in &request.headers {
            builder = builder.header(key.as_str(), value.as_str());
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let response = builder.send().await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let body = response
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|e| e.to_string())?;
        Ok(nio_fetch::HttpResponse { status, body })
    }
}

pub async fn run_stock_watch_check(
    job: &StockWatchJob,
    target_id: Option<&str>,
    log: bool,
) -> Result<StockWatchState, String> {
    let transport = StockTransport::new()?;
    check_stock_watch_with(&transport, job, target_id, log).await
}

// ---------------------------------------------------------------- triggers / scheduler helpers

pub fn is_running() -> bool {
    let flags = crate::workspace::triggers();
    flags.stock_watch_running.load(Ordering::SeqCst)
        || flags.stock_watch.load(Ordering::SeqCst)
        || flags
            .stock_watch_pending
            .lock()
            .is_ok_and(|pending| !pending.is_empty())
}

pub fn trigger_stock_watch(
    job: StockWatchJob,
    target_id: Option<String>,
) -> Pin<Box<dyn Future<Output = Result<StockWatchState, String>> + Send>> {
    let target_id = target_id.filter(|id| !id.is_empty());
    Box::pin(async move {
        let flags = crate::workspace::triggers();
        if flags.scheduler_active.load(Ordering::SeqCst) {
            let seq = flags.stock_watch_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
            if let Ok(mut pending) = flags.stock_watch_pending.lock() {
                pending.push_back(crate::workspace::PendingStockWatch {
                    seq,
                    target_id: target_id.clone(),
                });
            }
            flags.stock_watch.store(true, Ordering::SeqCst);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
            loop {
                if flags.stock_watch_done_seq.load(Ordering::SeqCst) >= seq {
                    let error = flags
                        .stock_watch_error
                        .lock()
                        .ok()
                        .and_then(|err| err.clone());
                    if let Some(message) = error {
                        return Err(message);
                    }
                    return Ok(load_state(&job));
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("库存检查超时".to_string());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        if flags.stock_watch_running.swap(true, Ordering::SeqCst) {
            return Err("库存检查进行中".to_string());
        }
        let result = run_stock_watch_check(&job, target_id.as_deref(), true).await;
        flags.stock_watch_running.store(false, Ordering::SeqCst);
        result
    })
}

/// Node `reschedule(false)`: move the next run to `now + pollSec * 1000` without running now.
pub fn reschedule_stock_watch(poll_sec: i64) {
    let flags = crate::workspace::triggers();
    if !flags.scheduler_active.load(Ordering::SeqCst) {
        return;
    }
    let now = now_ms();
    flags
        .stock_watch_next_at
        .store(now + poll_sec * 1000, Ordering::SeqCst);
    flags
        .stock_watch_interval_sec
        .store(poll_sec, Ordering::SeqCst);
    if let Ok(mut detail) = flags.stock_watch_schedule_detail.lock() {
        *detail = Some(SCHEDULE_DETAIL.to_string());
    }
}

pub fn stop_schedule() {
    let flags = crate::workspace::triggers();
    flags.stock_watch_running.store(false, Ordering::SeqCst);
    flags.stock_watch_next_at.store(0, Ordering::SeqCst);
    flags.stock_watch_interval_sec.store(0, Ordering::SeqCst);
    if let Ok(mut detail) = flags.stock_watch_schedule_detail.lock() {
        *detail = None;
    }
}

pub fn max_body_bytes() -> usize {
    MAX_BODY_BYTES
}
