use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceResponse};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

pub struct Triggers {
    pub vehicle: AtomicBool,
    pub change: AtomicBool,
}

impl Default for Triggers {
    fn default() -> Self {
        Self {
            vehicle: AtomicBool::new(false),
            change: AtomicBool::new(false),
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

fn parse_env_file(content: &str) -> Map<String, Value> {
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

fn apply_env_updates(content: &str, updates: &Map<String, Value>) -> String {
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

pub struct DaemonWorkspace {
    pub inner: Arc<StoreWorkspace>,
    pub env_file: PathBuf,
    pub card_layout_file: PathBuf,
    pub sidecar_url: Option<String>,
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

impl DaemonWorkspace {
    pub fn new(inner: Arc<StoreWorkspace>, env_file: PathBuf, card_layout_file: PathBuf) -> Self {
        Self {
            inner,
            env_file,
            card_layout_file,
            sidecar_url: None,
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
        let content = std::fs::read_to_string(&self.env_file).unwrap_or_default();
        let all = parse_env_file(&content);
        if path == "/config" && request.method == "GET" {
            let mut body = Map::new();
            body.insert("ok".into(), json!(true));
            body.insert("path".into(), json!(self.env_file.to_string_lossy()));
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
        if let Some(parent) = self.env_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if nio_auth::write_private_atomic(&self.env_file, next.as_bytes()).is_err() {
            return Some(json_response(
                500,
                json!({"ok": false, "error": "保存配置失败"}),
            ));
        }
        Some(json_response(
            200,
            json!({"ok": true, "updated": updates.keys().cloned().collect::<Vec<_>>()}),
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

    fn handle_trigger(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.method != "POST" {
            return None;
        }
        let target = match request.path.as_str() {
            "/trigger" | "/api/fetch-now" => Some("all"),
            "/trigger/vehicle" | "/api/fetch-vehicle" => Some("vehicle"),
            "/trigger/change" | "/api/fetch-change" => Some("change"),
            _ => None,
        }?;
        let flags = triggers();
        if target == "all" || target == "vehicle" {
            flags.vehicle.store(true, Ordering::SeqCst);
        }
        if target == "all" || target == "change" {
            flags.change.store(true, Ordering::SeqCst);
        }
        Some(json_response(
            200,
            json!({"ok": true, "target": target, "at": now_ms()}),
        ))
    }

    fn handle_fetch_log(&self, request: &WorkspaceRequest) -> Option<WorkspaceResponse> {
        if request.path != "/api/fetch-log" && request.path != "/fetch-log" {
            return None;
        }
        let flags = triggers();
        Some(json_response(
            200,
            json!({
                "ok": true,
                "at": now_ms(),
                "logCount": 0,
                "logLimit": 500,
                "schedule": {"vehicle": {}, "change": {}, "checkin": {}, "stock_watch": {}, "welfare": {}},
                "running": {
                    "all": flags.vehicle.load(Ordering::Relaxed) || flags.change.load(Ordering::Relaxed),
                    "vehicle": flags.vehicle.load(Ordering::Relaxed),
                    "change": flags.change.load(Ordering::Relaxed),
                    "checkin": false,
                    "stock_watch": false,
                    "welfare": false
                },
                "logs": []
            }),
        ))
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
        if let Some(response) = self.handle_config(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_card_layout(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_trigger(&request) {
            return Box::pin(async move { response });
        }
        if let Some(response) = self.handle_fetch_log(&request) {
            return Box::pin(async move { response });
        }
        let inner = self.inner.clone();
        let sidecar_url = self.sidecar_url.clone();
        Box::pin(async move {
            if let Some(response) = proxy_sidecar(sidecar_url.as_deref(), &request).await {
                return response;
            }
            if let Some(response) = handle_geocode(&request).await {
                return response;
            }
            inner.serve(request).await
        })
    }
}

fn is_sidecar_path(path: &str) -> bool {
    path.starts_with("/api/welfare")
        || path.starts_with("/api/stock-watch")
        || path.starts_with("/api/vehicle-photos")
        || path == "/api/quick-auth"
        || path == "/api/auth-slots"
        || path == "/data/stock-watch.json"
}

/// Same-origin proxy for D3 sidecar routes (welfare / stock-watch / photos / quick-auth / auth-slots).
async fn proxy_sidecar(
    base: Option<&str>,
    request: &WorkspaceRequest,
) -> Option<WorkspaceResponse> {
    if !is_sidecar_path(&request.path) {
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
