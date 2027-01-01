//! Change-order (换电/服务订单) polling, ledger and persistence, ported from
//! `scripts/fetch-change.ts`, `scripts/nio-change.ts` and `src/lib/orders-ledger.ts`.

use crate::fetch::NoRenewer;
use nio_auth::{Brand, SavedLogin, SessionMachine, WebLogin};
use nio_fetch::headers::{normalize_bearer_token, sanitize_headers};
use nio_fetch::{
    allowed_route, classify_change_api_failure, classify_session_response, HttpRequest,
    NioErrorKind, ReqwestTransport, SessionClient, Transport, FIREFLY_USER_AGENT, ONVO_USER_AGENT,
};
use nio_store::Store;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use url::Url;

pub const ALL_ORDER_TYPES: [&str; 8] = [
    "pe_shaman",
    "pe_shaman_change",
    "service_pe_discharge",
    "battery_flexible_upgrade",
    "nsom_so_maintenance",
    "nsom_so_chauffeur",
    "chauffeur_vehicle_delivery",
    "so_case_accident",
];
pub const ORDERS_PAGE_SIZE: usize = 50;
pub const ORDERS_RECENT_LIMIT: usize = 10;
pub const BACKFILL_PAGE_GAP_MS: i64 = 600_000;
pub const CURSOR_PAGE_SIZE: usize = 10;
pub const CURSOR_MAX_PAGES: usize = 200;
pub const CURSOR_PAGE_GAP_MS: u64 = 800;
/// An order that is older and still not over is not looked for any more.
const OPEN_ORDER_MS: i64 = 180 * nio_core::DAY_MS;

const SERVICE_ORDER_URL: &str = "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder";
/// The service orders on the order page of ONVO's app (offline package 10099).
const ONVO_ORDER_URL: &str = "https://gateway-front-external.nio.com/moat/1100023/n/a/oip/serviceOrder/getTabOrder?hash_type=sha256&lang=zh-cn&region=cn&tz_offset=28800";
/// The same in Firefly's app (offline package 10192).
const FIREFLY_ORDER_URL: &str = "https://gateway-front-external.nio.com/firefly/moat/2001399/n/a/oip/serviceOrder/getTabOrder?hash_type=sha256&lang=zh-cn&region=cn&tz_offset=28800";
const DEFAULT_CHANGE_USER_AGENT: &str =
    "NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)";
const CURSOR_PAGING_KEYS: [&str; 5] = [
    "offset",
    "limit",
    "lastCursorCreateTime",
    "lastCursorId",
    "orderTypes",
];
const CURSOR_DEFAULT_PARAMS: [(&str, &str); 10] = [
    ("hash_type", "sha256"),
    ("lang", "zh"),
    ("region", "US"),
    ("tz_offset", "28800"),
    ("nioAppVersion", "6.9.0"),
    ("appVersion", "5.31.0"),
    ("orderConfVersion", "5.31.0"),
    ("app_ver", "6.9.0"),
    ("inProgressStatus", "false"),
    ("pagination_method", "2"),
];
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- env / URLs

fn env_trim<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(|value| value.trim())
}

fn change_env<'a>(env: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    env_trim(env, &format!("NIO_CHANGE_{name}"))
}

fn change_value(env: &BTreeMap<String, String>, name: &str, fallback: &str) -> String {
    match change_env(env, name) {
        Some(value) => value.to_string(),
        None => fallback.to_string(),
    }
}

fn change_has(env: &BTreeMap<String, String>, name: &str) -> bool {
    change_env(env, name).is_some_and(|value| !value.is_empty())
}

pub fn change_params_from_env(env: &BTreeMap<String, String>) -> Vec<(&'static str, String)> {
    let order_types = ALL_ORDER_TYPES.join(",");
    let specs: [(&'static str, &str, &str); 13] = [
        ("hash_type", "HASH_TYPE", "sha256"),
        ("lang", "LANG", "zh"),
        ("region", "REGION", "US"),
        ("tz_offset", "TZ_OFFSET", "28800"),
        ("nioAppVersion", "NIO_APP_VERSION", "6.5.3"),
        ("appVersion", "APP_VERSION", "5.31.0"),
        ("orderConfVersion", "ORDER_CONF_VERSION", "5.31.0"),
        ("app_ver", "APP_VER", "6.5.3"),
        ("offset", "OFFSET", "0"),
        ("limit", "LIMIT", "200"),
        ("orderTypes", "ORDER_TYPES", ""),
        ("inProgressStatus", "IN_PROGRESS_STATUS", "false"),
        ("pagination_method", "PAGINATION_METHOD", "2"),
    ];
    specs
        .into_iter()
        .map(|(key, name, fallback)| {
            let fallback = if name == "ORDER_TYPES" {
                &order_types
            } else {
                fallback
            };
            (key, change_value(env, name, fallback))
        })
        .collect()
}

/// Active sessions sync like the App (cursor paging); env `raw` / `params` keep legacy modes.
pub fn uses_cursor_sync(env: &BTreeMap<String, String>, active_session: bool) -> bool {
    if active_session {
        return true;
    }
    let mode = env_trim(env, "NIO_CHANGE_API_MODE").unwrap_or("");
    mode.is_empty() || mode == "cursor"
}

pub fn uses_ledger_backfill(env: &BTreeMap<String, String>, active_session: bool) -> bool {
    if uses_cursor_sync(env, active_session) {
        return false;
    }
    if env_trim(env, "NIO_CHANGE_API_MODE") == Some("raw") {
        return false;
    }
    let explicit = env_trim(env, "NIO_CHANGE_API_URL").unwrap_or("");
    if explicit.is_empty() {
        return true;
    }
    if env_trim(env, "NIO_CHANGE_API_MODE") == Some("params") {
        return true;
    }
    change_has(env, "HASH_TYPE")
}

pub fn change_configured(env: &BTreeMap<String, String>, active_session: bool) -> bool {
    uses_cursor_sync(env, active_session)
        || !env_trim(env, "NIO_CHANGE_API_URL").unwrap_or("").is_empty()
        || env_trim(env, "NIO_CHANGE_API_MODE") == Some("params")
        || change_has(env, "HASH_TYPE")
}

pub fn build_cursor_page_url(
    env: &BTreeMap<String, String>,
    active_session: bool,
    offset: usize,
    cursor_time: Option<&str>,
    cursor_id: Option<&str>,
) -> Result<Url, String> {
    let explicit = env_trim(env, "NIO_CHANGE_API_URL").unwrap_or("");
    let base = if !active_session && explicit.contains("/serviceOrder/getTabOrder") {
        explicit
    } else {
        SERVICE_ORDER_URL
    };
    let mut url = Url::parse(base).map_err(|e| e.to_string())?;
    let existing: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !CURSOR_PAGING_KEYS.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let mut query = url.query_pairs_mut();
    query.clear();
    for (key, value) in &existing {
        query.append_pair(key, value);
    }
    for (key, value) in CURSOR_DEFAULT_PARAMS {
        if !existing.iter().any(|(name, _)| name == key) {
            query.append_pair(key, value);
        }
    }
    query.append_pair("offset", &offset.to_string());
    query.append_pair("limit", &CURSOR_PAGE_SIZE.to_string());
    if let (Some(time), Some(id)) = (cursor_time, cursor_id) {
        if !time.is_empty() && !id.is_empty() {
            query.append_pair("lastCursorCreateTime", time);
            query.append_pair("lastCursorId", id);
        }
    }
    drop(query);
    Ok(url)
}

fn change_base(env: &BTreeMap<String, String>) -> String {
    match env_trim(env, "NIO_CHANGE_API_BASE") {
        Some(base) if !base.is_empty() => base.to_string(),
        _ => SERVICE_ORDER_URL.to_string(),
    }
}

pub fn build_change_url_with_paging(
    env: &BTreeMap<String, String>,
    offset: i64,
    limit: i64,
) -> String {
    let mut params = change_params_from_env(env);
    for (key, value) in &mut params {
        if *key == "offset" {
            *value = offset.to_string();
        } else if *key == "limit" {
            *value = limit.to_string();
        } else if *key == "orderTypes" {
            *value = ALL_ORDER_TYPES.join(",");
        }
    }
    let qs = params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");
    format!("{}?{qs}", change_base(env))
}

pub fn build_change_url(env: &BTreeMap<String, String>) -> Result<String, String> {
    if let Some(explicit) = env_trim(env, "NIO_CHANGE_API_URL").filter(|v| !v.is_empty()) {
        return Ok(explicit.to_string());
    }
    let use_params =
        env_trim(env, "NIO_CHANGE_API_MODE") == Some("params") || change_has(env, "HASH_TYPE");
    if !use_params {
        return Err(
            "请设置 NIO_CHANGE_API_URL（完整请求 URL）和 NIO_CHANGE_ACCESS_TOKEN".to_string(),
        );
    }
    let offset = change_value(env, "OFFSET", "0").parse::<i64>().unwrap_or(0);
    let limit = change_value(env, "LIMIT", "200")
        .parse::<i64>()
        .unwrap_or(200);
    Ok(build_change_url_with_paging(env, offset, limit))
}

// ---------------------------------------------------------------- tokens / headers

pub fn change_auth_tokens(env: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();
    for key in [
        "NIO_CHANGE_ACCESS_TOKEN",
        "NIO_ACCESS_TOKEN",
        "NIO_VEHICLE_ACCESS_TOKEN",
    ] {
        let Some(raw) = env_trim(env, key).filter(|value| !value.is_empty()) else {
            continue;
        };
        if let Some(auth) = normalize_bearer_token(Some(raw), "NIO_CHANGE_ACCESS_TOKEN")? {
            if seen.insert(auth.clone()) {
                tokens.push(auth);
            }
        }
    }
    Ok(tokens)
}

pub fn change_headers(
    env: &BTreeMap<String, String>,
    active_session: bool,
    token: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    let defaults = [
        ("Accept", "ACCEPT", "application/json, text/plain, */*"),
        // The HTTP client does not decompress, so never offer to accept compressed answers.
        ("Accept-Encoding", "ACCEPT_ENCODING", "identity"),
        ("Accept-Language", "ACCEPT_LANGUAGE", "zh-CN,zh-Hans;q=0.9"),
        ("Content-Type", "CONTENT_TYPE", "application/json"),
        ("Connection", "CONNECTION", "keep-alive"),
        ("Origin", "ORIGIN", "null"),
        ("Priority", "PRIORITY", "u=3, i"),
        ("Sec-Fetch-Dest", "SEC_FETCH_DEST", "empty"),
        ("Sec-Fetch-Mode", "SEC_FETCH_MODE", "cors"),
        ("Sec-Fetch-Site", "SEC_FETCH_SITE", "cross-site"),
        ("User-Agent", "USER_AGENT", DEFAULT_CHANGE_USER_AGENT),
    ];
    let mut headers: BTreeMap<String, String> = defaults
        .into_iter()
        .map(|(key, name, fallback)| {
            let value = match change_env(env, name) {
                Some(value) if !value.is_empty() => value.to_string(),
                _ => fallback.to_string(),
            };
            (key.to_string(), value)
        })
        .collect();
    if let Some(mobile_info) = change_env(env, "MOBILEINFO").filter(|v| !v.is_empty()) {
        headers.insert("mobileinfo".to_string(), mobile_info.to_string());
    }
    if let Some(raw) = env_trim(env, "NIO_CHANGE_API_HEADERS").filter(|v| !v.is_empty()) {
        let parsed: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        for (key, value) in parsed.as_object().into_iter().flatten() {
            if let Some(text) = value.as_str() {
                headers.insert(key.clone(), text.to_string());
            }
        }
    }
    let auth = if active_session {
        None
    } else {
        match token {
            Some(token) => Some(token.to_string()),
            None => change_auth_tokens(env)?.into_iter().next(),
        }
    };
    if let Some(auth) = auth {
        if !headers.contains_key("Authorization") && !headers.contains_key("authorization") {
            headers.insert("Authorization".to_string(), auth);
        }
    }
    if let Some(cookie) = change_env(env, "COOKIE").filter(|v| !v.is_empty()) {
        headers.insert("Cookie".to_string(), cookie.to_string());
    }
    sanitize_headers(&headers)
}

// ---------------------------------------------------------------- payload / ledger

pub fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0 && !v.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn cursor_string(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(_) => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChangePage {
    pub orders: Vec<Value>,
    pub has_more: bool,
    pub cursor_time: Option<String>,
    pub cursor_id: Option<String>,
}

pub fn extract_orders_from_payload(payload: &Value) -> ChangePage {
    let result_data = payload.get("resultData");
    let orders = result_data
        .and_then(|rd| rd.get("data"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    ChangePage {
        orders,
        has_more: js_truthy(result_data.and_then(|rd| rd.get("hasMore"))),
        cursor_time: cursor_string(result_data.and_then(|rd| rd.get("lastCursorCreateTime"))),
        cursor_id: cursor_string(result_data.and_then(|rd| rd.get("lastCursorId"))),
    }
}

fn payload_code(payload: &Value) -> String {
    for key in ["resultCode", "result_code"] {
        match payload.get(key) {
            Some(Value::Null) | None => continue,
            Some(Value::String(s)) => return s.clone(),
            Some(Value::Number(n)) => return n.to_string(),
            Some(Value::Bool(b)) => return b.to_string(),
            Some(_) => return String::new(),
        }
    }
    String::new()
}

pub fn assert_change_payload(payload: &Value, http_status: u16) -> Result<(), nio_fetch::NioError> {
    let code = payload_code(payload);
    if code == "0000" || code == "success" {
        return Ok(());
    }
    Err(classify_change_api_failure(Some(payload), http_status))
}

fn normalize_json(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("换电接口返回空内容".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.starts_with("<!") || lower.starts_with("<html") || trimmed.starts_with("<!DOCTYPE") {
        return Err("换电接口返回 HTML 而非 JSON，请检查 URL / Header / sign".to_string());
    }
    serde_json::from_str(trimmed).map_err(|e| e.to_string())
}

fn should_retry_change_auth(message: &str) -> bool {
    let lower = message.to_lowercase();
    message.contains("用户名不能为空")
        || lower.contains("token")
        || lower.contains("auth")
        || message.contains("登录")
        || message.contains("鉴权")
        || lower.contains("0002")
}

pub type OrderLedger = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderLedgerState {
    pub backfill_complete: bool,
    pub backfill_offset: usize,
    pub last_backfill_at: Option<i64>,
    /// All of ONVO's own list was read and kept once. `backfill_complete` can come from NIO's address, which
    /// knows nothing of ONVO's orders.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_list: bool,
}

fn state_from_value(value: &Value) -> OrderLedgerState {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

fn state_to_value(state: &OrderLedgerState) -> Value {
    serde_json::to_value(state).unwrap_or(Value::Null)
}

fn order_no(order: &Value) -> Option<String> {
    match order.get("orderNo") {
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    }
}

fn same_signature(a: &Value, b: &Value) -> bool {
    let signature = |order: &Value| {
        let mut sig = Map::new();
        for key in [
            "orderStatus",
            "orderStatusName",
            "paymentStatus",
            "priceCash",
            "payDesc",
            "resourceAddress",
        ] {
            if let Some(value) = order.get(key) {
                if !value.is_null() {
                    sig.insert(key.to_string(), value.clone());
                }
            }
        }
        Value::Object(sig)
    };
    signature(a) == signature(b)
}

pub struct MergeOutcome {
    pub ledger: OrderLedger,
    pub changed: bool,
}

pub fn merge_orders_into_ledger(ledger: &OrderLedger, fetched: &[Value]) -> MergeOutcome {
    let mut next = ledger.clone();
    let mut changed = false;
    for raw in fetched {
        let Some(no) = order_no(raw) else {
            continue;
        };
        let same = next.get(&no).is_some_and(|prev| same_signature(prev, raw));
        if !same {
            next.insert(no, raw.clone());
            changed = true;
        }
    }
    MergeOutcome {
        ledger: next,
        changed,
    }
}

/// Nothing more will happen to it. The app shows an order as over when `oipStatus` is 2, but some that
/// are, such as a charger that was paid for, stay at 1.
fn is_over(order: &Value) -> bool {
    let name = order["orderStatusName"].as_str().unwrap_or_default();
    let ends = ["完成", "取消", "终止", "关闭", "结束", "已支付", "已付款"];
    // `充电已完成，待支付` is not.
    order["oipStatus"] == 2 || !name.contains('待') && ends.iter().any(|end| name.contains(end))
}

/// The orders of the last months that were not over when they were last read. The list is newest first
/// and reading it ends at a page without news: below that, one of these would stay as it was for good.
fn open_orders(ledger: &OrderLedger, now: i64) -> BTreeSet<String> {
    let recent = |order: &Value| {
        let created = order["createTime"].as_f64().unwrap_or(0.0);
        let created = if created < 1e11 {
            created * 1000.0
        } else {
            created
        };
        created >= (now - OPEN_ORDER_MS) as f64
    };
    let open = ledger
        .iter()
        .filter(|(_, order)| recent(order) && !is_over(order));
    open.map(|(number, _)| number.clone()).collect()
}

pub fn ledger_from_change_response(payload: &Value) -> OrderLedger {
    let mut ledger = BTreeMap::new();
    let Some(orders) = payload
        .pointer("/resultData/data")
        .and_then(Value::as_array)
    else {
        return ledger;
    };
    for order in orders {
        if let Some(no) = order
            .get("orderNo")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            ledger.insert(no.to_string(), order.clone());
        }
    }
    ledger
}

pub fn ledger_to_change_response(ledger: &OrderLedger, now: i64) -> Value {
    let mut orders: Vec<Value> = ledger.values().cloned().collect();
    orders.sort_by(|a, b| {
        let at = a.get("createTime").and_then(Value::as_f64).unwrap_or(0.0);
        let bt = b.get("createTime").and_then(Value::as_f64).unwrap_or(0.0);
        bt.partial_cmp(&at).unwrap_or(std::cmp::Ordering::Equal)
    });
    let total = orders.len();
    json!({
        "resultCode": "0000",
        "resultDesc": "success",
        "resultData": {
            "data": orders,
            "total": total,
            "hasMore": false,
        },
        "serviceTime": now,
    })
}

pub fn ledger_sync_label(state: &OrderLedgerState, ledger_size: usize) -> String {
    if !state.backfill_complete {
        format!(
            "历史回填中 · 已 {ledger_size} 条 · offset {}",
            state.backfill_offset
        )
    } else {
        format!("账本 {ledger_size} 条 · 已同步全量")
    }
}

fn summarize_ledger(state: &OrderLedgerState, ledger_size: usize, page_count: usize) -> String {
    let base = ledger_sync_label(state, ledger_size);
    if page_count > 0 {
        format!("{base} · 本页 {page_count} 条")
    } else {
        base
    }
}

// ---------------------------------------------------------------- errors

#[derive(Debug, Clone, PartialEq)]
pub struct ChangeError {
    pub kind: &'static str,
    pub message: String,
    pub http_status: Option<u16>,
    pub raw_body: Option<String>,
}

impl ChangeError {
    pub fn generic(message: impl Into<String>) -> Self {
        Self {
            kind: "generic",
            message: message.into(),
            http_status: None,
            raw_body: None,
        }
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self {
            kind: "auth",
            message: message.into(),
            http_status: None,
            raw_body: None,
        }
    }

    fn from_nio(
        err: nio_fetch::NioError,
        http_status: Option<u16>,
        raw_body: Option<String>,
    ) -> Self {
        let kind = match err.kind {
            nio_fetch::NioErrorKind::Sign => "sign",
            nio_fetch::NioErrorKind::Auth => "auth",
            nio_fetch::NioErrorKind::Generic => "generic",
        };
        Self {
            kind,
            message: err.message,
            http_status,
            raw_body,
        }
    }

    /// `kindOf` in `scripts/auth-slots.ts`: refine generic errors from their message.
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

// ---------------------------------------------------------------- request

fn reqwest_transport() -> Result<ReqwestTransport, ChangeError> {
    ReqwestTransport::new().map_err(ChangeError::generic)
}

/// `fetchWithSession` headers: drop cookie/host, force the session bearer token.
fn session_change_headers(
    env: &BTreeMap<String, String>,
    token: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut headers = change_headers(env, true, None)?;
    headers.retain(|key, _| {
        let lower = key.to_lowercase();
        lower != "cookie" && lower != "host" && lower != "authorization"
    });
    headers.insert("Authorization".to_string(), format!("Bearer {token}"));
    sanitize_headers(&headers)
}

/// Mirrors `NioSession.request`: refresh near expiry, and on an auth failure renew once and
/// retry if the provider issued a different token. Returns true when the token changed.
async fn refresh_session(machine: &mut SessionMachine, job: &ChangeJob) -> bool {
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
    match machine.complete_refresh(&prior, web, job.now) {
        Some(next) => next.token != prior_token,
        None => false,
    }
}

async fn post_session_change_request<T: Transport>(
    transport: &T,
    job: &ChangeJob,
    url: &str,
    method: &str,
    body: Option<&str>,
) -> Result<(Value, u16, String), ChangeError> {
    let login = job
        .login
        .clone()
        .ok_or_else(|| ChangeError::auth("请先登录蔚来账号"))?;
    let parsed_url = Url::parse(url).map_err(|e| ChangeError::generic(e.to_string()))?;
    let upper = method.to_uppercase();
    if allowed_route(&parsed_url, &upper).is_none() {
        return Err(ChangeError::generic("该地址不支持蔚来账号授权"));
    }
    let request_body = if upper == "GET" || upper == "HEAD" {
        None
    } else {
        body.map(str::to_string)
    };
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), job.now);
    refresh_session(&mut machine, job).await;
    let mut retried = false;
    loop {
        let current = machine.current().cloned().unwrap_or_else(|| login.clone());
        let headers =
            session_change_headers(&job.env, &current.token).map_err(ChangeError::generic)?;
        let response = transport
            .send(HttpRequest {
                url: parsed_url.clone(),
                method: upper.clone(),
                headers,
                body: request_body.clone(),
            })
            .await
            .map_err(ChangeError::generic)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = match normalize_json(&text) {
            Ok(payload) => payload,
            Err(message) => {
                if response.status >= 400 {
                    let err = classify_change_api_failure(None, response.status);
                    let error = ChangeError::from_nio(err, Some(response.status), Some(text));
                    // Node's fetchWithSession throws NioAuthError on 401, which retries once.
                    if response.status == 401 && !retried {
                        retried = true;
                        machine.reject_current(&current.token);
                        if refresh_session(&mut machine, job).await {
                            continue;
                        }
                    }
                    return Err(error);
                }
                let mut error = ChangeError::generic(message);
                error.http_status = Some(response.status);
                error.raw_body = Some(text);
                return Err(error);
            }
        };
        match assert_change_payload(&payload, response.status) {
            Ok(()) => return Ok((payload, response.status, text)),
            Err(nio_err) => {
                let auth_failure =
                    classify_session_response(false, false, response.status, Some(&payload))
                        .is_some_and(|err| err.kind == NioErrorKind::Auth);
                let error = ChangeError::from_nio(nio_err, Some(response.status), Some(text));
                if auth_failure && !retried {
                    retried = true;
                    machine.reject_current(&current.token);
                    if refresh_session(&mut machine, job).await {
                        continue;
                    }
                }
                return Err(error);
            }
        }
    }
}

async fn post_change_request<T: Transport>(
    transport: &T,
    job: &ChangeJob,
    url: &str,
    method: &str,
    body: Option<&str>,
) -> Result<(Value, u16, String), ChangeError> {
    if job.account.is_some() {
        return post_session_change_request(transport, job, url, method, body).await;
    }
    let env = &job.env;
    let tokens = change_auth_tokens(env).map_err(ChangeError::generic)?;
    if tokens.is_empty() {
        return Err(ChangeError::generic(
            "未配置换电 Token（NIO_CHANGE_ACCESS_TOKEN 或 NIO_VEHICLE_ACCESS_TOKEN）",
        ));
    }
    let parsed_url = Url::parse(url).map_err(|e| ChangeError::generic(e.to_string()))?;
    let upper = method.to_uppercase();
    let request_body = if upper == "GET" || upper == "HEAD" {
        None
    } else {
        body.map(str::to_string)
    };
    let mut last_error: Option<ChangeError> = None;
    for (index, token) in tokens.iter().enumerate() {
        let headers =
            change_headers(env, false, Some(token.as_str())).map_err(ChangeError::generic)?;
        let response = transport
            .send(HttpRequest {
                url: parsed_url.clone(),
                method: upper.clone(),
                headers,
                body: request_body.clone(),
            })
            .await
            .map_err(ChangeError::generic)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = match normalize_json(&text) {
            Ok(payload) => payload,
            Err(message) => {
                if response.status >= 400 {
                    let err = classify_change_api_failure(None, response.status);
                    return Err(ChangeError::from_nio(
                        err,
                        Some(response.status),
                        Some(text),
                    ));
                }
                let mut error = ChangeError::generic(message);
                error.http_status = Some(response.status);
                error.raw_body = Some(text);
                return Err(error);
            }
        };
        match assert_change_payload(&payload, response.status) {
            Ok(()) => return Ok((payload, response.status, text)),
            Err(err) => {
                let error = ChangeError::from_nio(err, Some(response.status), Some(text.clone()));
                let retry = index + 1 < tokens.len() && should_retry_change_auth(&error.message);
                last_error = Some(error.clone());
                if retry {
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| ChangeError::generic("换电请求失败")))
}

// ---------------------------------------------------------------- files

fn read_json_file(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), ChangeError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ChangeError::generic(e.to_string()))?;
    }
    let bytes = serde_json::to_vec(value).map_err(|e| ChangeError::generic(e.to_string()))?;
    nio_auth::write_private_atomic(path, &bytes).map_err(|e| ChangeError::generic(e.to_string()))
}

fn load_ledger_and_state(files_dir: &Path) -> (OrderLedger, OrderLedgerState) {
    let change_file = files_dir.join("change.json");
    let ledger_path = files_dir.join("change-ledger.json");
    let state_path = files_dir.join("change-ledger-state.json");
    let mut ledger: OrderLedger = read_json_file(&ledger_path)
        .and_then(|value| value.as_object().cloned())
        .map(|obj| obj.into_iter().collect())
        .unwrap_or_default();
    let mut state = read_json_file(&state_path)
        .map(|value| state_from_value(&value))
        .unwrap_or_default();
    if ledger.is_empty() && change_file.exists() {
        if let Some(existing) = read_json_file(&change_file) {
            let has_data = existing
                .pointer("/resultData/data")
                .and_then(Value::as_array)
                .is_some();
            if has_data {
                ledger = ledger_from_change_response(&existing);
                let has_more = existing
                    .pointer("/resultData/hasMore")
                    .map(|v| js_truthy(Some(v)))
                    .unwrap_or(false);
                if has_more {
                    let len = existing
                        .pointer("/resultData/data")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    state = OrderLedgerState {
                        backfill_complete: false,
                        backfill_offset: len,
                        last_backfill_at: None,
                        own_list: false,
                    };
                } else if !ledger.is_empty() {
                    state.backfill_complete = true;
                }
            }
        }
    }
    (ledger, state)
}

fn write_meta(
    files_dir: &Path,
    ok: bool,
    error: Option<&str>,
    error_kind: Option<&str>,
    now: i64,
) -> Result<(), ChangeError> {
    write_json_atomic(
        &files_dir.join("last-fetch-change.json"),
        &json!({"ok": ok, "at": now, "error": error, "errorKind": error_kind}),
    )
}

fn record_auth_slot(files_dir: &Path, ok: bool, error: Option<&ChangeError>, now: i64) {
    let path = files_dir.join("auth-slots.json");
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
        "change".to_string(),
        json!({"ok": ok, "kind": kind, "at": now}),
    );
    let _ = write_json_atomic(&path, &Value::Object(map));
}

fn persist_ledger(
    job: &ChangeJob,
    ledger: &OrderLedger,
    state: &OrderLedgerState,
) -> Result<usize, ChangeError> {
    std::fs::create_dir_all(&job.files_dir).map_err(|e| ChangeError::generic(e.to_string()))?;
    let ledger_value = Value::Object(ledger.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
    write_json_atomic(&job.files_dir.join("change-ledger.json"), &ledger_value)?;
    write_json_atomic(
        &job.files_dir.join("change-ledger-state.json"),
        &state_to_value(state),
    )?;
    write_json_atomic(
        &job.files_dir.join("change.json"),
        &ledger_to_change_response(ledger, job.now),
    )?;

    let mut recorded = 0usize;
    let orders: Vec<Value> = ledger.values().cloned().collect();
    match Store::open_data_dir(&job.db_dir) {
        Ok(store) => {
            let profile = job
                .account
                .as_ref()
                .map(|a| a.profile.as_str())
                .filter(|p| !p.is_empty())
                .unwrap_or("local");
            match store.record_orders_to_db(profile, &orders, job.now) {
                Ok(written) => recorded = written,
                Err(err) => eprintln!("[orders] 写入订单数据库失败: {err}"),
            }
            let vehicle = job
                .account
                .as_ref()
                .map(|a| a.vehicle_id.as_str())
                .filter(|v| !v.is_empty())
                .unwrap_or("default");
            if let Err(err) = store.sync_swap_orders_from_db(profile, vehicle, job.now) {
                eprintln!("[energy-log] 换电订单同步失败: {err}");
            }
        }
        Err(err) => eprintln!("[orders] 打开数据库失败: {err}"),
    }
    Ok(recorded)
}

pub fn post_fetch_log(data_dir: &Path, level: &str, message: &str) {
    crate::fetch_log::append(data_dir, "change", level, message, None);
}

/// Process env with `config.env` filling/overriding gaps (same lookup order as fetch.rs).
pub fn job_env(env_file: &Path) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars().collect();
    env.extend(crate::vehicle_alerts::read_env_file(env_file));
    env
}

// ---------------------------------------------------------------- job / runner

#[derive(Debug, Clone, PartialEq)]
pub struct ChangeAccount {
    pub profile: String,
    pub vehicle_id: String,
}

pub type ChangeRenewFn =
    Arc<dyn Fn(SavedLogin) -> Pin<Box<dyn Future<Output = Option<WebLogin>> + Send>> + Send + Sync>;

#[derive(Clone)]
pub struct RenewHook(pub ChangeRenewFn);

impl RenewHook {
    pub fn new<F>(hook: F) -> Self
    where
        F: Fn(SavedLogin) -> Pin<Box<dyn Future<Output = Option<WebLogin>> + Send>>
            + Send
            + Sync
            + 'static,
    {
        Self(Arc::new(hook))
    }
}

impl std::fmt::Debug for RenewHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RenewHook")
    }
}

#[derive(Debug, Clone)]
pub struct ChangeJob {
    pub db_dir: PathBuf,
    /// The orders are those of an account, so this is its own folder.
    pub files_dir: PathBuf,
    /// Next to the records of the car, where the pages look for it.
    pub log_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub account: Option<ChangeAccount>,
    /// Active-session login token; required when `account` is `Some`.
    pub login: Option<SavedLogin>,
    /// Optional renewal provider used to refresh an expired/rejected session token.
    pub renew: Option<RenewHook>,
    pub now: i64,
    pub cursor_page_gap_ms: u64,
    pub max_cursor_pages: usize,
}

impl ChangeJob {
    pub fn new(
        db_dir: PathBuf,
        files_dir: PathBuf,
        env: BTreeMap<String, String>,
        account: Option<ChangeAccount>,
        now: i64,
    ) -> Self {
        Self {
            db_dir,
            log_dir: files_dir.clone(),
            files_dir,
            env,
            account,
            login: None,
            renew: None,
            now,
            cursor_page_gap_ms: CURSOR_PAGE_GAP_MS,
            max_cursor_pages: CURSOR_MAX_PAGES,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeOutcome {
    pub pages: usize,
    pub fetched: usize,
    pub total: usize,
    pub throttled: bool,
    pub skipped: bool,
    pub orders_recorded: usize,
}

pub async fn run_change_job(job: ChangeJob) -> Result<ChangeOutcome, ChangeError> {
    let transport = reqwest_transport()?;
    run_change_job_with(&job, &transport).await
}

/// Same as [`run_change_job`], with an injected transport.
pub async fn run_change_job_with<T: Transport>(
    job: &ChangeJob,
    transport: &T,
) -> Result<ChangeOutcome, ChangeError> {
    match run_change_inner(job, transport).await {
        Ok(outcome) => Ok(outcome),
        Err(err) => {
            post_fetch_log(&job.log_dir, "error", &format!("拉取失败：{}", err.message));
            record_auth_slot(&job.log_dir, false, Some(&err), job.now);
            // Node `writeMeta` uses `extractErrorKind(err)` (plain errors stay generic);
            // only auth-slots.json refines the kind via `kindOf`.
            let _ = write_meta(
                &job.files_dir,
                false,
                Some(&err.message),
                Some(err.kind),
                job.now,
            );
            Err(err)
        }
    }
}

async fn run_change_inner<T: Transport>(
    job: &ChangeJob,
    transport: &T,
) -> Result<ChangeOutcome, ChangeError> {
    let active_session = job.account.is_some();
    if uses_cursor_sync(&job.env, active_session) {
        return run_cursor_sync(job, transport).await;
    }
    let change_file = job.files_dir.join("change.json");
    let has_config = !env_trim(&job.env, "NIO_CHANGE_API_URL")
        .unwrap_or("")
        .is_empty()
        || env_trim(&job.env, "NIO_CHANGE_API_MODE") == Some("params")
        || change_has(&job.env, "HASH_TYPE");
    if !has_config {
        if !change_file.exists() {
            return Err(ChangeError::generic(
                "未配置换电 API，且 data/change.json 不存在",
            ));
        }
        post_fetch_log(&job.log_dir, "info", "未配置换电 API，保留当前 change.json");
        write_meta(&job.files_dir, true, None, None, job.now)?;
        return Ok(ChangeOutcome {
            skipped: true,
            ..Default::default()
        });
    }

    let (mut ledger, mut state) = load_ledger_and_state(&job.files_dir);
    let use_backfill = uses_ledger_backfill(&job.env, active_session);
    let now = job.now;
    let url = if use_backfill && !state.backfill_complete {
        if let Some(last) = state.last_backfill_at {
            if now - last < BACKFILL_PAGE_GAP_MS {
                let total = ledger.len();
                let recorded = persist_ledger(job, &ledger, &state)?;
                write_meta(&job.files_dir, true, None, None, now)?;
                post_fetch_log(&job.log_dir, "info", &summarize_ledger(&state, total, 0));
                return Ok(ChangeOutcome {
                    total,
                    throttled: true,
                    orders_recorded: recorded,
                    ..Default::default()
                });
            }
        }
        build_change_url_with_paging(
            &job.env,
            state.backfill_offset as i64,
            ORDERS_PAGE_SIZE as i64,
        )
    } else if use_backfill {
        build_change_url_with_paging(&job.env, 0, ORDERS_RECENT_LIMIT as i64)
    } else {
        build_change_url(&job.env).map_err(ChangeError::generic)?
    };

    let method = match env_trim(&job.env, "NIO_CHANGE_API_METHOD") {
        Some(value) if !value.is_empty() => value.to_uppercase(),
        _ => "POST".to_string(),
    };
    let raw_body = env_trim(&job.env, "NIO_CHANGE_API_BODY")
        .unwrap_or("")
        .trim()
        .to_string();
    let body = if method == "GET" || method == "HEAD" {
        None
    } else if raw_body.is_empty() {
        Some("{}".to_string())
    } else {
        Some(raw_body)
    };
    let (payload, _status, _text) =
        post_change_request(transport, job, &url, &method, body.as_deref()).await?;
    let page = extract_orders_from_payload(&payload);
    let orders = page.orders;
    let merged = merge_orders_into_ledger(&ledger, &orders);
    ledger = merged.ledger;

    if use_backfill && !state.backfill_complete {
        state.backfill_offset += orders.len();
        state.last_backfill_at = Some(now);
        state.backfill_complete = !page.has_more || orders.is_empty();
    } else if !use_backfill && !page.has_more {
        state.backfill_complete = true;
    }

    let recorded = persist_ledger(job, &ledger, &state)?;
    record_auth_slot(&job.log_dir, true, None, now);
    write_meta(&job.files_dir, true, None, None, now)?;
    let total = ledger.len();
    post_fetch_log(
        &job.log_dir,
        "success",
        &summarize_ledger(&state, total, orders.len()),
    );
    Ok(ChangeOutcome {
        pages: 1,
        fetched: orders.len(),
        total,
        orders_recorded: recorded,
        ..Default::default()
    })
}

/// What the order pages of ONVO and Firefly do differently.
struct OwnOrders {
    name: &'static str,
    url: &'static str,
    brand: &'static str,
    user_agent: &'static str,
    question: fn(usize) -> Value,
}

/// `None` for NIO, whose orders come from `SERVICE_ORDER_URL`.
fn own_orders(brand: Brand) -> Option<OwnOrders> {
    match brand {
        Brand::Nio => None,
        Brand::Onvo => Some(OwnOrders {
            name: "乐道",
            url: ONVO_ORDER_URL,
            brand: "alps",
            user_agent: ONVO_USER_AGENT,
            question: |offset| {
                json!({
                    "app_version": "1.5.0", "offset": offset,
                    "limit": CURSOR_PAGE_SIZE, "order_types": [],
                })
            },
        }),
        Brand::Firefly => Some(OwnOrders {
            name: "萤火虫",
            url: FIREFLY_ORDER_URL,
            brand: "fy",
            user_agent: FIREFLY_USER_AGENT,
            question: |offset| {
                json!({
                    "appVersion": "1.0.2", "offset": offset,
                    "limit": CURSOR_PAGE_SIZE, "orderTypes": [],
                })
            },
        }),
    }
}

/// One page of the brand's own list, asked for the way its order page does.
async fn own_page<T: Transport>(
    job: &ChangeJob,
    transport: &T,
    login: &SavedLogin,
    own: &OwnOrders,
    offset: usize,
) -> Result<ChangePage, ChangeError> {
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), job.now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: job.now,
    };
    let headers = [
        ("Accept", "application/json, text/plain, */*"),
        ("Content-Type", "application/json"),
        ("User-Agent", own.user_agent),
        ("x-request-brand", own.brand),
    ];
    let headers = BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into())));
    let question = (own.question)(offset).to_string();
    let mut renewer = NoRenewer;
    let fetched = client.fetch(own.url, "POST", &headers, Some(&question), &mut renewer);
    let (response, payload) = fetched
        .await
        .map_err(|err| ChangeError::from_nio(err, None, None))?;
    let unreadable = || {
        let mut err = ChangeError::generic(format!("{}订单的格式无法识别", own.name));
        err.http_status = Some(response.status);
        err
    };
    let payload = payload.ok_or_else(unreadable)?;
    assert_change_payload(&payload, response.status)
        .map_err(|err| ChangeError::from_nio(err, Some(response.status), None))?;
    read_own_orders(&payload).ok_or_else(unreadable)
}

/// ONVO may write `order_no` where NIO writes `orderNo`; its own page accepts both. `None` when
/// there is no list in the answer.
fn read_own_orders(payload: &Value) -> Option<ChangePage> {
    let camel = |value: &Value| -> Map<String, Value> {
        let named = value.as_object().into_iter().flatten().map(|(key, value)| {
            let mut parts = key.split('_');
            let mut name = parts.next().unwrap_or_default().to_string();
            for part in parts {
                let (first, rest) = part.split_at(part.chars().next().map_or(0, char::len_utf8));
                name.push_str(&first.to_uppercase());
                name.push_str(rest);
            }
            (name, value.clone())
        });
        named.collect()
    };
    let payload = camel(payload);
    let result = payload.get("resultData").filter(|data| data.is_object());
    let result = result.map_or_else(|| payload.clone(), camel);
    let orders = result.get("data")?.as_array()?.iter();
    let orders: Vec<_> = orders.map(|order| Value::Object(camel(order))).collect();
    let full = orders.len() >= CURSOR_PAGE_SIZE;
    Some(ChangePage {
        orders,
        // Without a word about it, a full page is no proof of the end.
        has_more: match result.get("hasMore") {
            None | Some(Value::Null) => full,
            more => js_truthy(more),
        },
        cursor_time: None,
        cursor_id: None,
    })
}

async fn run_cursor_sync<T: Transport>(
    job: &ChangeJob,
    transport: &T,
) -> Result<ChangeOutcome, ChangeError> {
    let (mut ledger, state) = load_ledger_and_state(&job.files_dir);
    let incremental = state.backfill_complete;
    let raw_body = env_trim(&job.env, "NIO_CHANGE_API_BODY")
        .unwrap_or("")
        .trim()
        .to_string();
    let body = if raw_body.is_empty() {
        "{}".to_string()
    } else {
        raw_body
    };
    let mut offset = 0usize;
    let mut cursor_time: Option<String> = None;
    let mut cursor_id: Option<String> = None;
    let mut seen_cursors: BTreeSet<(String, String)> = BTreeSet::new();
    let mut fetched = 0usize;
    let mut pages = 0usize;
    let mut reached_end = false;
    let mut stopped_early = false;
    let mut incomplete = false;

    let mut loop_result: Result<(), ChangeError> = Ok(());
    let login = job.login.as_ref();
    let mut own = login.and_then(|login| Some((login, own_orders(login.brand)?)));
    let mut own_list = state.own_list;
    let mut nameless = 0;
    let mut last_page = Vec::new();
    let mut open = open_orders(&ledger, job.now);
    let mut seen = |orders: &[Value]| {
        for number in orders.iter().filter_map(order_no) {
            open.remove(&number);
        }
        open.is_empty()
    };
    while pages < job.max_cursor_pages {
        if let Some((login, list)) = &own {
            // Which car it was would be a guess: one that was sold, or a NIO car of the same person.
            let named = |order: &&Value| js_truthy(order.get("vehicleId"));
            let page = own_page(job, transport, login, list, offset).await;
            let page = page.and_then(|page| {
                if pages > 0 || page.orders.is_empty() || page.orders.iter().any(|o| named(&o)) {
                    return Ok(page);
                }
                let mut err = ChangeError::generic(format!("{}订单都没写是哪辆车", list.name));
                err.http_status = Some(200);
                Err(err)
            });
            let page = match page {
                Ok(page) => page,
                // Not yet confirmed with an account of either brand: when it is refused, ask as
                // before. A broken connection is no refusal.
                Err(err) if pages == 0 && err.http_status.is_some_and(|code| code < 500) => {
                    let message =
                        format!("{}订单读取失败，改用蔚来的地址：{}", list.name, err.message);
                    post_fetch_log(&job.log_dir, "info", &message);
                    own = None;
                    continue;
                }
                Err(err) => {
                    loop_result = Err(err);
                    break;
                }
            };
            pages += 1;
            fetched += page.orders.len();
            offset += page.orders.len();
            let named: Vec<_> = page.orders.iter().filter(named).cloned().collect();
            nameless += page.orders.len() - named.len();
            let merged = merge_orders_into_ledger(&ledger, &named);
            ledger = merged.ledger;
            let all_seen = seen(&page.orders);
            stopped_early = page.has_more && state.own_list && !merged.changed && all_seen;
            reached_end = !page.has_more || stopped_early;
            // Orders left out are looked at again.
            own_list = reached_end && nameless == 0;
            // The same page again: the list cannot be turned this way.
            incomplete = !reached_end && (page.orders.is_empty() || page.orders == last_page);
            if reached_end || incomplete {
                break;
            }
            last_page = page.orders;
            tokio::time::sleep(Duration::from_millis(job.cursor_page_gap_ms)).await;
            continue;
        }
        let url = build_cursor_page_url(
            &job.env,
            job.account.is_some(),
            offset,
            cursor_time.as_deref(),
            cursor_id.as_deref(),
        )
        .map_err(ChangeError::generic)?;
        let (payload, _status, _text) =
            match post_change_request(transport, job, url.as_str(), "POST", Some(&body)).await {
                Ok(value) => value,
                Err(err) => {
                    loop_result = Err(err);
                    break;
                }
            };
        pages += 1;
        let page = extract_orders_from_payload(&payload);
        fetched += page.orders.len();
        let merged = merge_orders_into_ledger(&ledger, &page.orders);
        ledger = merged.ledger;
        // 增量同步：订单按时间倒序返回，没结束的都看过以后，遇到整页都是已存在且未变化的旧订单即可停止。
        let all_seen = seen(&page.orders);
        if incremental && !page.orders.is_empty() && !merged.changed && all_seen {
            reached_end = true;
            stopped_early = true;
            break;
        }
        if !page.has_more {
            reached_end = true;
            break;
        }
        let (Some(next_time), Some(next_id)) = (page.cursor_time, page.cursor_id) else {
            incomplete = true;
            break;
        };
        if page.orders.is_empty() {
            incomplete = true;
            break;
        }
        if !seen_cursors.insert((next_time.clone(), next_id.clone())) {
            // 游标不再前进：视为响应异常，保留未完成标记，避免死循环。
            incomplete = true;
            break;
        }
        offset += page.orders.len();
        cursor_time = Some(next_time);
        cursor_id = Some(next_id);
        if job.cursor_page_gap_ms > 0 && pages < job.max_cursor_pages {
            tokio::time::sleep(Duration::from_millis(job.cursor_page_gap_ms)).await;
        }
    }

    if let Err(err) = loop_result {
        if fetched > 0 {
            // What is kept now looks like the end to the next run, but older orders are missing.
            let state = OrderLedgerState {
                backfill_complete: false,
                own_list: false,
                ..state
            };
            let _ = persist_ledger(job, &ledger, &state);
        }
        let message = format!(
            "第 {} 页失败（已拿到 {} 条）：{}",
            pages + 1,
            fetched,
            err.message
        );
        return Err(ChangeError {
            kind: err.kind,
            message,
            http_status: err.http_status,
            raw_body: err.raw_body,
        });
    }

    let complete = state.backfill_complete || reached_end;
    if nameless > 0 {
        let message = format!("有 {nameless} 条订单没写是哪辆车，没有记录");
        post_fetch_log(&job.log_dir, "info", &message);
    }
    let next_state = OrderLedgerState {
        own_list,
        backfill_complete: complete,
        backfill_offset: if complete { 0 } else { state.backfill_offset },
        last_backfill_at: Some(job.now),
    };
    let recorded = persist_ledger(job, &ledger, &next_state)?;
    record_auth_slot(&job.log_dir, true, None, job.now);
    write_meta(&job.files_dir, true, None, None, job.now)?;
    let total = ledger.len();
    let tail = if incomplete {
        " · 响应缺少下一页游标，保留未完成标记"
    } else if stopped_early {
        " · 增量已到旧记录"
    } else if reached_end {
        ""
    } else {
        " · 已到 200 页上限"
    };
    post_fetch_log(
        &job.log_dir,
        "success",
        &format!("翻到 {pages} 页 · 本次 {fetched} 条 · 账本 {total} 条{tail}"),
    );
    Ok(ChangeOutcome {
        pages,
        fetched,
        total,
        orders_recorded: recorded,
        ..Default::default()
    })
}

// ---------------------------------------------------------------- single-flight / triggers

type FlightResult = Result<ChangeOutcome, ChangeError>;
type FlightRx = tokio::sync::watch::Receiver<Option<FlightResult>>;

/// The runs in flight, by the folder of the account and car they are for.
fn flights() -> &'static tokio::sync::Mutex<BTreeMap<PathBuf, FlightRx>> {
    static FLIGHTS: OnceLock<tokio::sync::Mutex<BTreeMap<PathBuf, FlightRx>>> = OnceLock::new();
    FLIGHTS.get_or_init(Default::default)
}

/// Coalesces concurrent runs for the same account and car: a second caller awaits the in-flight
/// run (matching Node's `withChangeLock`).
pub async fn run_change_once(job: ChangeJob) -> FlightResult {
    let id = job.files_dir.clone();
    let mut guard = flights().lock().await;
    if let Some(mut rx) = guard.get(&id).cloned() {
        drop(guard);
        loop {
            if let Some(result) = rx.borrow_and_update().clone() {
                return result;
            }
            if rx.changed().await.is_err() {
                return Err(ChangeError::generic("换电拉取已取消"));
            }
        }
    }
    let (tx, rx) = tokio::sync::watch::channel(None);
    guard.insert(id.clone(), rx);
    drop(guard);
    let result = run_change_job(job).await;
    let _ = tx.send(Some(result.clone()));
    flights().lock().await.remove(&id);
    result
}

/// Trigger the Rust change poller: with an active scheduler the request wakes the scheduler
/// and awaits its outcome; otherwise (tests / no scheduler) it runs inline.
pub async fn trigger_change(job: ChangeJob) -> FlightResult {
    let flags = crate::workspace::triggers();
    if flags.scheduler_active.load(Ordering::SeqCst) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(1800);
        let seq = flags.change_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags.want_change(seq, job.login.map(|login| login.account_key()));
        loop {
            if flags.change_done_seq.load(Ordering::SeqCst) >= seq {
                let error = flags.change_error.lock().ok().and_then(|err| err.clone());
                return match error {
                    None => Ok(ChangeOutcome::default()),
                    Some(message) => Err(ChangeError::generic(message)),
                };
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ChangeError::generic("换电拉取超时"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    flags.change.store(false, Ordering::SeqCst);
    run_change_once(job).await
}
