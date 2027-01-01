//! Fetch-log store, mirroring `scripts/fetch-log.ts`.
//!
//! Rust jobs append entries to the vehicle-scoped `fetch-log.json` and the workspace serves
//! `/api/fetch-log` + `/fetch-log` straight from disk; the Node sidecar is no longer involved.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_LOGS: usize = 500;
/// How many entries of each task keep the whole answer. The file is written anew with every entry,
/// and the answers were most of it. `vehicle.json` and the others have the latest one anyway.
pub const MAX_RAW: usize = 5;
const MAX_RAW_JSON_CHARS: usize = 800_000;
const SENSITIVE_KEY_PARTS: [&str; 6] = [
    "token",
    "authorization",
    "password",
    "secret",
    "cookie",
    "bearer",
];

static STORE_LOCK: Mutex<()> = Mutex::new(());
static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next_id(now: i64) -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mixed = (now as u64).rotate_left(17)
        ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ u64::from(std::process::id());
    format!("{now}-{:x}", mixed & 0xffff_ffff_ffff)
}

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_KEY_PARTS.iter().any(|part| lower.contains(part))
}

fn ascii_eq_ignore_case(chars: &[char], needle: &str) -> bool {
    if chars.len() != needle.len() {
        return false;
    }
    chars
        .iter()
        .zip(needle.chars())
        .all(|(a, b)| a.eq_ignore_ascii_case(&b))
}

/// `message.replace(/Bearer\s+\S+/gi, "Bearer [redacted]")`.
fn redact_bearer(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < n {
        if i + 6 <= n && ascii_eq_ignore_case(&chars[i..i + 6], "bearer") {
            let mut j = i + 6;
            let ws_start = j;
            while j < n && chars[j].is_whitespace() {
                j += 1;
            }
            if j > ws_start {
                let token_start = j;
                while j < n && !chars[j].is_whitespace() {
                    j += 1;
                }
                if j > token_start {
                    out.push_str("Bearer [redacted]");
                    i = j;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn redact_inline_secrets(text: &str) -> String {
    let first = redact_bearer(text);
    let chars: Vec<char> = first.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(first.len());
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if c == '?' || c == '&' {
            let key_start = i + 1;
            let mut j = key_start;
            while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '_' || chars[j] == '-')
            {
                j += 1;
            }
            if j < n && j > key_start && chars[j] == '=' {
                let key: String = chars[key_start..j].iter().collect();
                let lower = key.to_ascii_lowercase();
                if lower == "sign" || lower.ends_with("token") || lower.ends_with("key") {
                    out.push(c);
                    out.push_str(&key);
                    out.push_str("=[redacted]");
                    let mut k = j + 1;
                    while k < n && chars[k] != '&' && !chars[k].is_whitespace() {
                        k += 1;
                    }
                    i = k;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn sanitize_log_message(message: &str) -> String {
    redact_bearer(message).chars().take(500).collect()
}

pub fn sanitize_detail_value(value: &Value, depth: usize) -> Value {
    if depth > 8 {
        return Value::String("[truncated]".to_string());
    }
    match value {
        Value::Null | Value::Number(_) | Value::Bool(_) => value.clone(),
        Value::String(text) => {
            Value::String(sanitize_log_message(text).chars().take(2000).collect())
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(30)
                .map(|item| sanitize_detail_value(item, depth + 1))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, val) in map {
                let next = if is_sensitive_key(key) {
                    Value::String("[redacted]".to_string())
                } else {
                    sanitize_detail_value(val, depth + 1)
                };
                out.insert(key.clone(), next);
            }
            Value::Object(out)
        }
    }
}

pub fn sanitize_raw_payload_value(value: &Value, depth: usize) -> Value {
    if depth > 64 {
        return Value::String("[max depth exceeded]".to_string());
    }
    match value {
        Value::Null | Value::Number(_) | Value::Bool(_) => value.clone(),
        Value::String(text) => Value::String(redact_bearer(text)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_raw_payload_value(item, depth + 1))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, val) in map {
                let next = if is_sensitive_key(key) {
                    Value::String("[redacted]".to_string())
                } else {
                    sanitize_raw_payload_value(val, depth + 1)
                };
                out.insert(key.clone(), next);
            }
            Value::Object(out)
        }
    }
}

/// Full API response: redact only sensitive values, then replace oversized payloads with a
/// preview sized so the serialized wrapper stays within `MAX_RAW_JSON_CHARS`.
pub fn sanitize_raw_payload(value: &Value) -> Value {
    let sanitized = sanitize_raw_payload_value(value, 0);
    let json = serde_json::to_string(&sanitized).unwrap_or_else(|_| "null".to_string());
    let chars: Vec<char> = json.chars().collect();
    if chars.len() <= MAX_RAW_JSON_CHARS {
        return sanitized;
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

fn sanitize_api_request(value: &Value) -> Option<Value> {
    let obj = value.as_object()?;
    let url = match obj.get("url") {
        Some(Value::String(text)) => Value::String(redact_inline_secrets(text)),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    let body_raw = match obj.get("body") {
        Some(Value::String(text)) => Some(text.clone()),
        _ => match obj.get("bodyPreview") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        },
    };
    let body = match body_raw {
        Some(text) if !text.is_empty() => Value::String(redact_inline_secrets(&text)),
        _ => Value::Null,
    };
    let method = obj
        .get("method")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| Value::String("GET".to_string()));
    Some(json!({"method": method, "url": url, "body": body}))
}

pub fn sanitize_detail(detail: &Map<String, Value>) -> Map<String, Value> {
    let raw_response = detail.get("rawResponse").cloned();
    let api_request = detail.get("apiRequest").cloned();
    let mut rest = detail.clone();
    rest.remove("rawResponse");
    rest.remove("apiRequest");
    let mut out = match sanitize_detail_value(&Value::Object(rest), 0) {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    if let Some(api_request) = api_request {
        if let Some(sanitized) = sanitize_api_request(&api_request) {
            out.insert("apiRequest".to_string(), sanitized);
        }
    }
    if let Some(raw_response) = raw_response {
        out.insert(
            "rawResponse".to_string(),
            sanitize_raw_payload(&raw_response),
        );
    }
    out
}

fn read_logs_unlocked(data_dir: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(data_dir.join("fetch-log.json")) else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    if items.len() > MAX_LOGS {
        items[items.len() - MAX_LOGS..].to_vec()
    } else {
        items
    }
}

fn persist_unlocked(data_dir: &Path, logs: &[Value]) -> io::Result<()> {
    let bytes = serde_json::to_vec(&Value::Array(logs.to_vec()))
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    nio_auth::write_private_atomic(&data_dir.join("fetch-log.json"), &bytes)
        .map_err(|err| io::Error::other(err.to_string()))
}

pub fn read_logs(data_dir: &Path) -> Vec<Value> {
    let _guard = lock_store();
    read_logs_unlocked(data_dir)
}

/// Append one entry to `<data_dir>/fetch-log.json`, keeping the newest `MAX_LOGS` entries.
pub fn append(
    data_dir: &Path,
    slot: &str,
    level: &str,
    message: &str,
    detail: Option<&Value>,
) -> String {
    let now = now_ms();
    let id = next_id(now);
    let detail_value = match detail {
        Some(Value::Object(map)) => Value::Object(sanitize_detail(map)),
        _ => Value::Null,
    };
    let entry = json!({
        "id": id,
        "at": now,
        "slot": slot,
        "level": level,
        "message": sanitize_log_message(message),
        "detail": detail_value,
    });
    let _guard = lock_store();
    let mut logs = read_logs_unlocked(data_dir);
    logs.push(entry);
    if logs.len() > MAX_LOGS {
        let excess = logs.len() - MAX_LOGS;
        logs.drain(0..excess);
    }
    drop_old_answers(&mut logs);
    if let Err(err) = persist_unlocked(data_dir, &logs) {
        eprintln!("[fetch-log] 写入失败: {err}");
    }
    id
}

fn drop_old_answers(logs: &mut [Value]) {
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    for entry in logs.iter_mut().rev() {
        let slot = entry["slot"].as_str().unwrap_or_default().to_string();
        let detail = entry.get_mut("detail").and_then(Value::as_object_mut);
        let Some(detail) = detail else {
            continue;
        };
        if !detail.contains_key("rawResponse") {
            continue;
        }
        let seen = kept.entry(slot).or_default();
        *seen += 1;
        if *seen > MAX_RAW {
            detail.remove("rawResponse");
            detail.insert("rawDropped".to_string(), json!(true));
        }
    }
}

/// Snapshot payload for `/api/fetch-log` + `/fetch-log` with logs newest-first. `brief` is for the
/// page that only shows how each task went: its last entry, without the details.
pub fn snapshot(data_dir: &Path, schedule: Value, running: Value, brief: bool) -> Value {
    let mut logs = read_logs(data_dir);
    logs.reverse();
    let count = logs.len();
    if brief {
        let mut slots = BTreeSet::new();
        logs.retain(|entry| slots.insert(entry["slot"].as_str().unwrap_or_default().to_string()));
        for entry in logs.iter_mut().filter_map(Value::as_object_mut) {
            entry.insert("detail".to_string(), Value::Null);
        }
    }
    json!({
        "ok": true,
        "at": now_ms(),
        "logCount": count,
        "logLimit": MAX_LOGS,
        "schedule": schedule,
        "running": running,
        "logs": logs,
    })
}
