//! Port of `scripts/quick-auth.ts`, `scripts/auth-slots.ts` and `scripts/power-home.ts`:
//! `/api/auth-slots` snapshot, `/api/quick-auth` HAR/token parsing, env updates and
//! `power.json` import.

use nio_api::{WorkspaceRequest, WorkspaceResponse};
use nio_core::SHANGHAI_OFFSET_MS;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;
use url::Url;

const TOKEN_KEYS: [&str; 3] = [
    "NIO_VEHICLE_ACCESS_TOKEN",
    "NIO_CHANGE_ACCESS_TOKEN",
    "NIO_VEHICLE_EXTRA_TOKEN",
];
const URL_TARGETS: [(&str, &str); 4] = [
    ("NIO_VEHICLE_API_URL", "车况 widget"),
    ("NIO_VEHICLE_STATUS_URL", "车况整包"),
    ("NIO_JOURNEY_API_URL", "最近行程"),
    ("NIO_DAILY_API_URL", "当日里程"),
];
const CHANGE_PAGING_KEYS: [&str; 4] = ["offset", "limit", "lastCursorCreateTime", "lastCursorId"];
const MAX_BODY: usize = 1024 * 1024;

struct SlotDef {
    id: &'static str,
    label: &'static str,
    method: &'static str,
    address: &'static str,
    needs_url: bool,
    env_key: &'static str,
}

const AUTH_SLOTS: [SlotDef; 6] = [
    SlotDef {
        id: "widget",
        label: "车况 widget",
        method: "GET",
        address: "https://app.nio.com/app/api/icar/v2/widget/info",
        needs_url: true,
        env_key: "NIO_VEHICLE_API_URL",
    },
    SlotDef {
        id: "status",
        label: "车况整包",
        method: "GET",
        address: "https://icar.nio.com/api/2/rvs/vehicle/{vehicle_id}/status",
        needs_url: true,
        env_key: "NIO_VEHICLE_STATUS_URL",
    },
    SlotDef {
        id: "journey",
        label: "最近行程",
        method: "GET",
        address: "https://icar.nio.com/api/1/vehicle/journey_merge/status",
        needs_url: true,
        env_key: "NIO_JOURNEY_API_URL",
    },
    SlotDef {
        id: "daily",
        label: "当日里程",
        method: "GET",
        address: "https://icar.nio.com/api/1/vehicle/journeys/daily_data",
        needs_url: true,
        env_key: "NIO_DAILY_API_URL",
    },
    SlotDef {
        id: "change",
        label: "换电订单",
        method: "POST",
        address: "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder",
        needs_url: false,
        env_key: "NIO_CHANGE_API_URL",
    },
    SlotDef {
        id: "checkin",
        label: "签到",
        method: "GET",
        address: "https://gateway-front-external.nio.com/moat/10086/n/c/award/square",
        needs_url: false,
        env_key: "NIO_CHECKIN_API_URL",
    },
];

#[derive(Debug, Clone, PartialEq)]
pub struct QuickAuthResult {
    pub ok: bool,
    pub token_updated: bool,
    pub updated: Vec<String>,
    pub power: Option<String>,
    pub warnings: Vec<String>,
}

impl QuickAuthResult {
    fn fail(warnings: Vec<String>) -> Self {
        Self {
            ok: false,
            token_updated: false,
            updated: Vec::new(),
            power: None,
            warnings,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "tokenUpdated": self.token_updated,
            "updated": self.updated,
            "power": self.power,
            "warnings": self.warnings,
        })
    }
}

/// Request-scoped context: scoped data dir for `power.json`, `config.env` and sidecar hooks.
pub struct QuickAuthContext {
    pub data_dir: PathBuf,
    pub env_file: PathBuf,
    pub sidecar_url: Option<String>,
    pub docker: bool,
    /// Active-session login for session-authenticated change requests.
    pub login: Option<nio_auth::SavedLogin>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- auth-slots

pub fn auth_slot_snapshot(data_dir: &Path) -> Value {
    let raw = std::fs::read_to_string(data_dir.join("auth-slots.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let map = raw.as_ref().and_then(Value::as_object);
    let slots: Vec<Value> = AUTH_SLOTS
        .iter()
        .map(|slot| {
            let status = map.and_then(|m| m.get(slot.id)).filter(|v| v.is_object());
            let ok = status
                .and_then(|s| s.get("ok"))
                .and_then(Value::as_bool)
                .map(Value::Bool)
                .unwrap_or(Value::Null);
            let kind = status
                .and_then(|s| s.get("kind"))
                .and_then(Value::as_str)
                .map(Value::from)
                .unwrap_or(Value::Null);
            let at = status
                .and_then(|s| s.get("at"))
                .and_then(|v| {
                    v.as_i64()
                        .map(Value::from)
                        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| json!(f)))
                })
                .unwrap_or(Value::Null);
            json!({
                "id": slot.id,
                "label": slot.label,
                "method": slot.method,
                "address": slot.address,
                "needsUrl": slot.needs_url,
                "ok": ok,
                "kind": kind,
                "at": at,
            })
        })
        .collect();
    Value::Array(slots)
}

// ---------------------------------------------------------------- parsing helpers

fn pathname_of(url: &str) -> String {
    Url::parse(url)
        .map(|u| u.path().to_string())
        .unwrap_or_default()
}

fn is_nio_https(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some(host) = rest.split('/').next() else {
        return false;
    };
    host.ends_with("nio.com") && rest.len() > host.len()
}

fn is_status_path(path: &str) -> bool {
    let Some(end) = path.strip_suffix("/status") else {
        return false;
    };
    let Some(start) = end.rfind("/rvs/vehicle/") else {
        return false;
    };
    let rest = &end[start + "/rvs/vehicle/".len()..];
    !rest.is_empty() && !rest.contains('/')
}

fn target_matches(key: &str, path: &str) -> bool {
    match key {
        "NIO_VEHICLE_API_URL" => path.ends_with("/icar/v2/widget/info"),
        "NIO_VEHICLE_STATUS_URL" => is_status_path(path),
        "NIO_JOURNEY_API_URL" => path.ends_with("/vehicle/journey_merge/status"),
        "NIO_DAILY_API_URL" => path.ends_with("/vehicle/journeys/daily_data"),
        _ => false,
    }
}

fn slot_matches_url(id: &str, path: &str) -> bool {
    match id {
        "widget" => target_matches("NIO_VEHICLE_API_URL", path),
        "status" => is_status_path(path),
        "journey" => target_matches("NIO_JOURNEY_API_URL", path),
        "daily" => target_matches("NIO_DAILY_API_URL", path),
        "change" => path.ends_with("/serviceOrder/getTabOrder"),
        "checkin" => path.ends_with("/award/square"),
        _ => false,
    }
}

fn url_timestamp(url: Option<&str>) -> i64 {
    let Some(url) = url else {
        return 0;
    };
    let Ok(parsed) = Url::parse(url) else {
        return 0;
    };
    let Some((_, raw)) = parsed.query_pairs().find(|(k, _)| k == "timestamp") else {
        return 0;
    };
    let Ok(n) = raw.trim().parse::<f64>() else {
        return 0;
    };
    if !n.is_finite() || n <= 0.0 {
        return 0;
    }
    if n < 10_000_000_000.0 {
        (n * 1000.0) as i64
    } else {
        n as i64
    }
}

fn change_base_url(url: &str) -> String {
    let Ok(mut parsed) = Url::parse(url) else {
        return url.to_string();
    };
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| !CHANGE_PAGING_KEYS.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    parsed.to_string()
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'-')
}

/// `[A-Za-z0-9._~+/-]{20,}={0,2}` starting at `start`; returns token and bytes consumed.
fn take_token(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    let mut i = start;
    while i < bytes.len() && is_token_char(bytes[i]) {
        i += 1;
    }
    if i - start < 20 {
        return None;
    }
    let mut eq = 0;
    while eq < 2 && i < bytes.len() && bytes[i] == b'=' {
        i += 1;
        eq += 1;
    }
    Some((s[start..i].to_string(), i - start))
}

fn bare_token(raw: &str) -> Option<String> {
    let mut text = raw.trim();
    let bytes = text.as_bytes();
    if bytes.len() > 6
        && bytes[..6].eq_ignore_ascii_case(b"bearer")
        && bytes[6].is_ascii_whitespace()
    {
        text = text[6..].trim_start();
    }
    let text = text.strip_prefix(|c| c == '"' || c == '\'').unwrap_or(text);
    let text = text.strip_suffix(|c| c == '"' || c == '\'').unwrap_or(text);
    let (token, consumed) = take_token(text, 0)?;
    (consumed == text.len()).then_some(token)
}

fn find_ci(text: &str, needle: &str) -> Option<usize> {
    text.to_ascii_lowercase().find(needle)
}

fn skip_ws(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii() && (bytes[i] as char).is_whitespace() {
        i += 1;
    }
    while i < bytes.len() {
        let Some(c) = s[i..].chars().next() else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        i += c.len_utf8();
    }
    i
}

fn token_from_text(text: &str) -> Option<String> {
    // authorization\s*[:\n]\s*(?:Bearer\s+)?<token>  (case-insensitive)
    if let Some(pos) = find_ci(text, "authorization") {
        let bytes = text.as_bytes();
        let start = pos + "authorization".len();
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        if let Some(sep) =
            (start..=end).find(|&k| k < bytes.len() && (bytes[k] == b':' || bytes[k] == b'\n'))
        {
            let mut i = skip_ws(text, sep + 1);
            if bytes
                .get(i..i + 6)
                .is_some_and(|w| w.eq_ignore_ascii_case(b"bearer"))
                && bytes.get(i + 6).is_some_and(u8::is_ascii_whitespace)
            {
                i = skip_ws(text, i + 6);
            }
            if let Some((token, _)) = take_token(text, i) {
                return Some(token);
            }
        }
    }
    // Bearer\s+<token> (case-sensitive)
    if let Some(pos) = text.find("Bearer") {
        let start = pos + "Bearer".len();
        let i = skip_ws(text, start);
        if i > start {
            if let Some((token, _)) = take_token(text, i) {
                return Some(token);
            }
        }
    }
    let single = text.trim();
    if single.chars().any(char::is_whitespace) {
        return None;
    }
    bare_token(single)
}

fn scan_urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = text[pos..].find("https://") {
        let start = pos + rel;
        let mut end = start + "https://".len();
        while let Some(c) = text[end..].chars().next() {
            if c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>') {
                break;
            }
            end += c.len_utf8();
        }
        if end > start + "https://".len() {
            out.push(text[start..end].to_string());
        }
        pos = end.max(start + "https://".len());
    }
    out
}

fn first_url(text: &str) -> Option<String> {
    scan_urls(text).into_iter().next()
}

fn mentions_timestamp(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    lower.match_indices("timestamp").any(|(i, _)| {
        let before = i == 0 || !is_word(bytes[i - 1]);
        let end = i + "timestamp".len();
        let after = end >= bytes.len() || !is_word(bytes[end]);
        before && after
    })
}

// ---------------------------------------------------------------- time helpers

fn days_from_civil(y: i64, m: i64, d: i64) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

/// HAR `startedDateTime` (ISO 8601 with timezone) to epoch ms; 0 when unparseable.
fn parse_iso_ms(raw: &str) -> i64 {
    let s = raw.trim();
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') {
        return 0;
    }
    let num = |a: usize, z: usize| s.get(a..z).and_then(|v| v.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(sec)) = (
        num(0, 4),
        num(5, 7),
        num(8, 10),
        num(11, 13),
        num(14, 16),
        num(17, 19),
    ) else {
        return 0;
    };
    if b[13] != b':' || b[16] != b':' {
        return 0;
    }
    let mut pos = 19;
    let mut ms = 0i64;
    if b.get(pos) == Some(&b'.') {
        pos += 1;
        let start = pos;
        while pos < b.len() && b[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == start {
            return 0;
        }
        let mut digits: String = s[start..pos].chars().take(3).collect();
        while digits.len() < 3 {
            digits.push('0');
        }
        ms = digits.parse::<i64>().unwrap_or(0);
    }
    let offset_min = match b.get(pos) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let rest = &s[pos + 1..];
            let parts = if rest.len() >= 5 && rest.as_bytes()[2] == b':' {
                (rest.get(0..2), rest.get(3..5))
            } else if rest.len() >= 4 {
                (rest.get(0..2), rest.get(2..4))
            } else {
                (None, None)
            };
            let (Some(oh), Some(om)) = (
                parts.0.and_then(|v| v.parse::<i64>().ok()),
                parts.1.and_then(|v| v.parse::<i64>().ok()),
            ) else {
                return 0;
            };
            (if *sign == b'-' { -1 } else { 1 }) * (oh * 60 + om)
        }
        _ => return 0,
    };
    let Some(days) = days_from_civil(y, mo, d) else {
        return 0;
    };
    let total = days * 86_400_000 + (h * 3600 + mi * 60 + sec) * 1000 + ms - offset_min * 60_000;
    total.max(0)
}

fn civil_from_days(z: i64) -> (i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m)
}

fn month_key(ms: i64) -> String {
    let local = ms + SHANGHAI_OFFSET_MS;
    let (y, m) = civil_from_days(local.div_euclid(86_400_000));
    format!("{y:04}-{m:02}")
}

// ---------------------------------------------------------------- env handling

fn read_env(env_file: &Path) -> Map<String, Value> {
    crate::workspace::parse_env_file(&std::fs::read_to_string(env_file).unwrap_or_default())
}

fn save_env(env_file: &Path, updates: &BTreeMap<String, String>) {
    if updates.is_empty() {
        return;
    }
    let content = std::fs::read_to_string(env_file).unwrap_or_default();
    let map: Map<String, Value> = updates
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let next = crate::workspace::apply_env_updates(&content, &map);
    if let Some(parent) = env_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = nio_auth::write_private_atomic(env_file, next.as_bytes());
}

fn checkin_token_set(current: &Map<String, Value>) -> bool {
    current
        .get("NIO_CHECKIN_ACCESS_TOKEN")
        .and_then(Value::as_str)
        .is_some_and(|v| !v.trim().is_empty())
}

// ---------------------------------------------------------------- applyQuickAuth

struct Candidate {
    url: String,
    started_at: i64,
    response_text: String,
}

struct CapturedEntry {
    url: String,
    status: i64,
    started_at: i64,
    response_text: String,
}

fn decode_base64(text: &str) -> String {
    use base64::Engine;
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&cleaned)
        .or_else(|_| {
            base64::engine::general_purpose::STANDARD_NO_PAD.decode(cleaned.trim_end_matches('='))
        })
        .unwrap_or_default();
    String::from_utf8_lossy(&bytes).to_string()
}

fn decode_har_text(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    let Some(text) = content
        .get("text")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    else {
        return String::new();
    };
    if content.get("encoding").and_then(Value::as_str) == Some("base64") {
        decode_base64(text)
    } else {
        text.to_string()
    }
}

fn pick_candidate<'a>(key: &str, list: &'a [Candidate]) -> Option<&'a Candidate> {
    let first = list.first()?;
    if key == "NIO_VEHICLE_STATUS_URL" {
        let with_tyre: Vec<&Candidate> = list
            .iter()
            .filter(|c| c.response_text.contains("tyre_status"))
            .collect();
        let pool: Vec<&Candidate> = if with_tyre.is_empty() {
            list.iter().collect()
        } else {
            with_tyre
        };
        let mut best = pool[0];
        for c in &pool[1..] {
            if c.response_text.len() > best.response_text.len()
                || (c.response_text.len() == best.response_text.len()
                    && c.started_at > best.started_at)
            {
                best = c;
            }
        }
        return Some(best);
    }
    let mut best = first;
    for c in &list[1..] {
        if c.started_at > best.started_at {
            best = c;
        }
    }
    Some(best)
}

pub fn apply_quick_auth(input: &str, ctx: &QuickAuthContext) -> QuickAuthResult {
    let text = input.trim();
    let mut warnings: Vec<String> = Vec::new();
    let mut updated: Vec<String> = Vec::new();
    let mut updates: BTreeMap<String, String> = BTreeMap::new();
    let current = read_env(&ctx.env_file);

    let mut token: Option<String>;
    let mut candidates: BTreeMap<&'static str, Vec<Candidate>> = BTreeMap::new();
    let mut change_url: Option<String> = None;
    let mut entries: Vec<CapturedEntry> = Vec::new();

    let har: Option<Value> = if text.starts_with('{') {
        serde_json::from_str::<Value>(text).ok()
    } else {
        None
    };
    let har_entries = har
        .as_ref()
        .and_then(|h| h.pointer("/log/entries"))
        .and_then(Value::as_array);

    if let Some(list) = har_entries {
        let mut token_times: Vec<(String, i64)> = Vec::new();
        for entry in list {
            let url = entry
                .pointer("/request/url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !is_nio_https(&url) {
                continue;
            }
            let started_at = parse_iso_ms(
                entry
                    .get("startedDateTime")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
            let auth = entry
                .pointer("/request/headers")
                .and_then(Value::as_array)
                .and_then(|list| {
                    list.iter().find(|h| {
                        h.get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|n| n.eq_ignore_ascii_case("authorization"))
                    })
                })
                .and_then(|h| h.get("value"))
                .and_then(Value::as_str);
            if let Some(t) = auth.and_then(bare_token) {
                if let Some(found) = token_times.iter_mut().find(|(k, _)| *k == t) {
                    found.1 = found.1.max(started_at);
                } else {
                    token_times.push((t, started_at));
                }
            }
            let response_text = decode_har_text(entry.pointer("/response/content"));
            let method = entry.pointer("/request/method").and_then(Value::as_str);
            let status = entry
                .pointer("/response/status")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0);
            entries.push(CapturedEntry {
                url: url.clone(),
                status,
                started_at,
                response_text: response_text.clone(),
            });
            let path = pathname_of(&url);
            for (key, _) in URL_TARGETS {
                if method == Some("GET") && status == 200 && target_matches(key, &path) {
                    candidates.entry(key).or_default().push(Candidate {
                        url: url.clone(),
                        started_at,
                        response_text: response_text.clone(),
                    });
                }
            }
            if path.ends_with("/serviceOrder/getTabOrder") && method == Some("POST") {
                change_url = Some(url);
            }
        }
        let mut best: Option<(String, i64)> = None;
        for (t, at) in token_times {
            if best.as_ref().is_none_or(|(_, b)| at > *b) {
                best = Some((t, at));
            }
        }
        token = best.map(|(t, _)| t);
    } else {
        token = token_from_text(text);
        for url in scan_urls(text) {
            let path = pathname_of(&url);
            for (key, _) in URL_TARGETS {
                if target_matches(key, &path) {
                    candidates.insert(
                        key,
                        vec![Candidate {
                            url: url.clone(),
                            started_at: url_timestamp(Some(&url)),
                            response_text: String::new(),
                        }],
                    );
                }
            }
            if path.ends_with("/serviceOrder/getTabOrder") {
                change_url = Some(url);
            }
        }
    }
    let had_change = change_url.is_some();

    if ctx.docker {
        token = None;
    }
    if let Some(t) = &token {
        for key in TOKEN_KEYS {
            updates.insert(key.to_string(), t.clone());
        }
        if checkin_token_set(&current) {
            updates.insert("NIO_CHECKIN_ACCESS_TOKEN".to_string(), t.clone());
        }
    } else if !ctx.docker {
        warnings.push("没有找到 Bearer Token，Token 未更新".to_string());
    }

    for (key, label) in URL_TARGETS {
        let Some(picked) =
            pick_candidate(key, candidates.get(key).map(Vec::as_slice).unwrap_or(&[]))
        else {
            continue;
        };
        if url_timestamp(Some(&picked.url))
            < url_timestamp(current.get(key).and_then(Value::as_str))
        {
            warnings.push(format!("{label}：抓包比现有地址旧，保留现有地址"));
            continue;
        }
        updates.insert(key.to_string(), picked.url.clone());
        updated.push(label.to_string());
    }

    if let Some(url) = change_url.as_deref() {
        updates.insert("NIO_CHANGE_API_URL".to_string(), change_base_url(url));
        updates.insert("NIO_CHANGE_API_MODE".to_string(), "cursor".to_string());
        updated.push("换电订单列表".to_string());
    } else if current.get("NIO_CHANGE_API_MODE").and_then(Value::as_str) == Some("raw")
        && current
            .get("NIO_CHANGE_API_URL")
            .and_then(Value::as_str)
            .is_some_and(|u| u.contains("/aggr/orders"))
    {
        updates.insert("NIO_CHANGE_API_URL".to_string(), String::new());
        updates.insert("NIO_CHANGE_API_MODE".to_string(), "cursor".to_string());
        updated.push("换电订单改为翻到底".to_string());
    }

    save_env(&ctx.env_file, &updates);

    let power = if entries.is_empty() {
        None
    } else {
        import_power_from_entries(&ctx.data_dir, &entries)
    };

    if mentions_timestamp(text) && har.is_none() && candidates.is_empty() && !had_change {
        warnings.push(
            "单独的时间戳用不上：sign 按每条接口单独计算，需要整条 URL；Token 已足够刷新车况和换电"
                .to_string(),
        );
    }

    let power_ok = power.as_deref().is_some_and(|value| !value.is_empty());
    QuickAuthResult {
        ok: token.is_some() || !updated.is_empty() || power_ok,
        token_updated: token.is_some(),
        updated,
        power,
        warnings,
    }
}

// ---------------------------------------------------------------- applySlotAuth

pub fn apply_slot_auth(
    slot_id: &str,
    url: &str,
    token_input: &str,
    ctx: &QuickAuthContext,
) -> QuickAuthResult {
    let Some(slot) = AUTH_SLOTS.iter().find(|s| s.id == slot_id) else {
        return QuickAuthResult::fail(vec!["请先选中要更新的接口".to_string()]);
    };
    let url_text = url.trim();
    let token_text = token_input.trim();
    let token = if ctx.docker {
        None
    } else {
        token_from_text(token_text).or_else(|| token_from_text(url_text))
    };
    let url = first_url(url_text);
    let mut updates: BTreeMap<String, String> = BTreeMap::new();
    let mut updated: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if let Some(t) = &token {
        let current = read_env(&ctx.env_file);
        for key in TOKEN_KEYS {
            updates.insert(key.to_string(), t.clone());
        }
        if checkin_token_set(&current) {
            updates.insert("NIO_CHECKIN_ACCESS_TOKEN".to_string(), t.clone());
        }
    }

    if let Some(url) = url.as_deref() {
        if !slot_matches_url(slot.id, &pathname_of(url)) {
            warnings.push(format!(
                "这不是{}的地址。上面要找的是 {} {}",
                slot.label, slot.method, slot.address
            ));
        } else {
            updates.insert(
                slot.env_key.to_string(),
                if slot.id == "change" {
                    change_base_url(url)
                } else {
                    url.to_string()
                },
            );
            if slot.id == "change" {
                updates.insert("NIO_CHANGE_API_MODE".to_string(), "cursor".to_string());
            }
            updated.push(slot.label.to_string());
        }
    }

    if token.is_none() && updated.is_empty() {
        warnings.push(
            if slot.needs_url {
                "完整地址贴在上面，Bearer Token 贴在下面"
            } else {
                "这条只需要把 Bearer Token 贴在下面"
            }
            .to_string(),
        );
        return QuickAuthResult::fail(warnings);
    }

    if slot.needs_url && url.is_none() && token.is_some() {
        warnings.push(format!(
            "{}如果是签名失效，还要把这条的完整地址贴在上面",
            slot.label
        ));
    }

    save_env(&ctx.env_file, &updates);

    QuickAuthResult {
        ok: true,
        token_updated: token.is_some(),
        updated,
        power: None,
        warnings,
    }
}

// ---------------------------------------------------------------- power import

const MAX_SERVICES: usize = 500;

fn js_num(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Some(0.0);
            }
            trimmed.parse::<f64>().ok().filter(|f| f.is_finite())
        }
        _ => None,
    }
}

fn num_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_992.0 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn opt_num(value: Option<&Value>) -> Option<Value> {
    js_num(value).map(num_value)
}

fn js_str(value: Option<&Value>) -> Option<String> {
    value?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn js_bool(value: Option<&Value>) -> Option<Value> {
    value?.as_bool().map(Value::Bool)
}

fn js_stringify(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn insert_opt(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(v) = value {
        map.insert(key.to_string(), v);
    }
}

fn load_power_file(data_dir: &Path) -> Value {
    let mut value = std::fs::read_to_string(data_dir.join("power.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({"at": 0, "months": {}, "services": []}));
    if let Some(obj) = value.as_object_mut() {
        if !obj.get("months").is_some_and(Value::is_object) {
            obj.insert("months".to_string(), json!({}));
        }
        if !obj.get("services").is_some_and(Value::is_array) {
            obj.insert("services".to_string(), json!([]));
        }
    }
    value
}

fn power_path(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let pathname = parsed.path();
    let idx = pathname.find("/powerhome/")?;
    let rest = &pathname[idx + "/powerhome/".len()..];
    if let Some(after) = rest.strip_prefix("NPC-") {
        if let Some(slash) = after.find('/') {
            if slash > 0 {
                return Some(format!("{{spot}}/{}", &after[slash + 1..]));
            }
        }
    }
    Some(rest.to_string())
}

fn parse_power_data(entry: &CapturedEntry) -> Option<Map<String, Value>> {
    if entry.status != 200 || entry.response_text.is_empty() {
        return None;
    }
    let body: Value = serde_json::from_str(&entry.response_text).ok()?;
    let obj = body.as_object()?;
    if obj.get("result_code").and_then(Value::as_str) != Some("success") {
        return None;
    }
    obj.get("data")?.as_object().cloned()
}

fn import_power_from_entries(data_dir: &Path, entries: &[CapturedEntry]) -> Option<String> {
    let mut power = load_power_file(data_dir);
    let mut latest = 0i64;
    let mut saw_spot = false;
    let mut saw_realtime = false;
    let mut sorted: Vec<&CapturedEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| e.started_at);

    let mut services: Vec<Value> = power
        .get("services")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (i, service) in services.iter().enumerate() {
        if let Some(id) = service.get("order_id") {
            index.insert(js_stringify(id), i);
        }
    }
    let mut service_count = 0usize;
    let mut month_count = 0usize;
    let mut month_updates: Vec<(String, Value)> = Vec::new();

    for entry in sorted {
        let Some(path) = power_path(&entry.url) else {
            continue;
        };
        let Some(data) = parse_power_data(entry) else {
            continue;
        };
        latest = latest.max(entry.started_at);
        match path.as_str() {
            "entrance" => {
                let Some(spot) = data
                    .get("spots")
                    .and_then(Value::as_array)
                    .and_then(|list| list.first())
                    .filter(|v| v.is_object())
                else {
                    continue;
                };
                let share = spot.get("share_info").filter(|v| v.is_object());
                let mut out = Map::new();
                insert_opt(&mut out, "name", js_str(spot.get("name")).map(Value::from));
                insert_opt(
                    &mut out,
                    "model",
                    js_str(spot.get("model")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "resource_type",
                    js_str(spot.get("resource_type")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "work_state",
                    js_str(spot.get("work_state")).map(Value::from),
                );
                insert_opt(&mut out, "is_online", js_bool(spot.get("is_online")));
                insert_opt(
                    &mut out,
                    "mobile_network_state",
                    js_bool(spot.get("mobile_network_state")),
                );
                insert_opt(
                    &mut out,
                    "reservation_state",
                    js_bool(spot.get("reservation_state")),
                );
                insert_opt(
                    &mut out,
                    "reservation_starttime",
                    js_str(spot.get("reservation_starttime")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "reservation_endtime",
                    js_str(spot.get("reservation_endtime")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "charging_mode",
                    opt_num(spot.get("charging_mode")),
                );
                insert_opt(&mut out, "battery_care", opt_num(spot.get("battery_care")));
                insert_opt(&mut out, "quiet_mode", opt_num(spot.get("quiet_mode")));
                insert_opt(
                    &mut out,
                    "share_state",
                    share
                        .and_then(|s| js_str(s.get("share_state")))
                        .map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "software_version",
                    js_str(spot.get("software_version")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "hardware_version",
                    js_str(spot.get("hardware_version")).map(Value::from),
                );
                out.insert("at".to_string(), json!(entry.started_at));
                if let Some(obj) = power.as_object_mut() {
                    obj.insert("spot".to_string(), Value::Object(out));
                }
                saw_spot = true;
            }
            "realtime/status" => {
                saw_realtime = true;
                let mut out = Map::new();
                insert_opt(
                    &mut out,
                    "effective_state",
                    js_str(data.get("effective_state")).map(Value::from),
                );
                insert_opt(
                    &mut out,
                    "effective_state_desc",
                    js_str(data.get("effective_state_desc")).map(Value::from),
                );
                out.insert("at".to_string(), json!(entry.started_at));
                if let Some(obj) = power.as_object_mut() {
                    obj.insert("realtime".to_string(), Value::Object(out));
                }
            }
            "{spot}/charge/services" => {
                let Some(list) = data.get("services").and_then(Value::as_array) else {
                    continue;
                };
                for raw in list {
                    let Some(obj) = raw.as_object() else {
                        continue;
                    };
                    let Some(order_id) = obj
                        .get("order_id")
                        .filter(|v| !v.is_null())
                        .map(js_stringify)
                    else {
                        continue;
                    };
                    let mut service = Map::new();
                    service.insert("order_id".to_string(), Value::String(order_id.clone()));
                    insert_opt(
                        &mut service,
                        "consume_power",
                        opt_num(obj.get("display_consume_power"))
                            .or_else(|| opt_num(obj.get("consume_power"))),
                    );
                    insert_opt(&mut service, "start_time", opt_num(obj.get("start_time")));
                    insert_opt(&mut service, "end_time", opt_num(obj.get("end_time")));
                    insert_opt(
                        &mut service,
                        "charge_duration",
                        opt_num(obj.get("charge_duration")),
                    );
                    insert_opt(
                        &mut service,
                        "status",
                        js_str(obj.get("status")).map(Value::from),
                    );
                    let value = Value::Object(service);
                    if let Some(&i) = index.get(&order_id) {
                        services[i] = value;
                    } else {
                        index.insert(order_id, services.len());
                        services.push(value);
                    }
                    service_count += 1;
                }
            }
            "{spot}/statistics/daily" => {
                let Some(summary) = data.get("statistic_summary").filter(|v| v.is_object()) else {
                    continue;
                };
                let Some(start) = js_num(summary.get("start_time")).filter(|n| *n != 0.0) else {
                    continue;
                };
                let mut reports: Vec<(String, Value)> = data
                    .get("statistic_reports")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|r| {
                        let obj = r.as_object()?;
                        let date = js_str(obj.get("date"))?;
                        let mut out = Map::new();
                        out.insert("date".to_string(), Value::String(date.clone()));
                        out.insert(
                            "charging_times".to_string(),
                            opt_num(obj.get("charging_times")).unwrap_or(json!(0)),
                        );
                        out.insert(
                            "charging_duration".to_string(),
                            opt_num(obj.get("charging_duration")).unwrap_or(json!(0)),
                        );
                        out.insert(
                            "real_charge_kwh".to_string(),
                            opt_num(obj.get("real_charge_kwh")).unwrap_or(json!(0)),
                        );
                        Some((date, Value::Object(out)))
                    })
                    .collect();
                reports.sort_by(|a, b| a.0.cmp(&b.0));
                let mut month = Map::new();
                month.insert(
                    "total_charging_times".to_string(),
                    opt_num(summary.get("total_charging_times")).unwrap_or(json!(0)),
                );
                month.insert(
                    "total_charging_duration".to_string(),
                    opt_num(summary.get("total_charging_duration")).unwrap_or(json!(0)),
                );
                month.insert(
                    "total_real_charge_kwh".to_string(),
                    opt_num(summary.get("total_real_charge_kwh")).unwrap_or(json!(0)),
                );
                insert_opt(
                    &mut month,
                    "last_update_time",
                    opt_num(summary.get("last_update_time")),
                );
                month.insert(
                    "reports".to_string(),
                    Value::Array(reports.into_iter().map(|(_, v)| v).collect()),
                );
                month.insert("at".to_string(), json!(entry.started_at));
                month_updates.push((month_key(start as i64), Value::Object(month)));
                month_count += 1;
            }
            _ => {}
        }
    }

    if latest == 0 {
        return None;
    }
    let mut notes: Vec<String> = Vec::new();
    if saw_spot {
        notes.push("充电桩".to_string());
    }
    if saw_realtime {
        notes.push("实时状态".to_string());
    }
    if service_count > 0 {
        notes.push(format!("充电记录 {service_count} 条"));
    }
    if month_count > 0 {
        notes.push(format!("月统计 {month_count} 个月"));
    }
    services.sort_by(|a, b| {
        let fa = a
            .get("start_time")
            .and_then(|v| js_num(Some(v)))
            .unwrap_or(0.0);
        let fb = b
            .get("start_time")
            .and_then(|v| js_num(Some(v)))
            .unwrap_or(0.0);
        fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal)
    });
    services.truncate(MAX_SERVICES);
    if let Some(obj) = power.as_object_mut() {
        if let Some(Value::Object(months)) = obj.get_mut("months") {
            for (key, value) in month_updates {
                months.insert(key, value);
            }
        }
        obj.insert("services".to_string(), Value::Array(services));
        obj.insert("capturedAt".to_string(), json!(latest));
        obj.insert("at".to_string(), json!(now_ms()));
    }
    let _ = std::fs::create_dir_all(data_dir);
    let bytes = serde_json::to_vec(&power).unwrap_or_default();
    let _ = nio_auth::write_private_atomic(&data_dir.join("power.json"), &bytes);
    Some(notes.join(" · "))
}

// ---------------------------------------------------------------- HTTP routes

fn content_length(request: &WorkspaceRequest) -> Option<u64> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
}

async fn post_fetch_log(sidecar_url: Option<&str>, message: &str) {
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
    let _ = client
        .post(url)
        .json(&json!({"slot": "vehicle", "level": "info", "message": message}))
        .send()
        .await;
}

/// Infer `profiles/<profile>/<vehicle>` from a scoped data dir (Node `activeSession`).
/// Legacy `profiles/<profile>/account` maps to the canonical `default` vehicle scope.
fn change_account_from_dir(data_dir: &Path) -> Option<crate::change::ChangeAccount> {
    let vehicle = data_dir.file_name()?.to_str()?.to_string();
    let profile_dir = data_dir.parent()?;
    let profile = profile_dir.file_name()?.to_str()?;
    if profile_dir.parent()?.file_name()?.to_str()? != "profiles" {
        return None;
    }
    let vehicle_id = if vehicle == nio_core::scope::LEGACY_VEHICLE_DIR {
        nio_core::DEFAULT_VEHICLE.to_string()
    } else {
        vehicle
    };
    Some(crate::change::ChangeAccount {
        profile: nio_core::canonical_profile(Some(profile)).to_string(),
        vehicle_id,
    })
}

/// Scoped data lives at `<root>/profiles/<profile>/<vehicle>` while the SQLite store stays
/// at `<root>/data/nio-mate.db` (matching Node's `NIO_DATA_DIR=/data/data`).
fn change_db_dir(files_dir: &Path, scoped: bool) -> PathBuf {
    if scoped {
        if let Some(root) = files_dir.ancestors().nth(3) {
            return root.join("data");
        }
    }
    files_dir.to_path_buf()
}

async fn trigger_change(ctx: &QuickAuthContext) -> String {
    let files_dir = ctx.data_dir.clone();
    let account = change_account_from_dir(&files_dir);
    let db_dir = change_db_dir(&files_dir, account.is_some());
    let mut job = crate::change::ChangeJob::new(
        db_dir,
        files_dir,
        crate::change::job_env(&ctx.env_file),
        account,
        ctx.sidecar_url.clone(),
        crate::change::now_ms(),
    );
    job.login = ctx.login.clone();
    match crate::change::trigger_change(job).await {
        Ok(_) => "ok".to_string(),
        Err(err) => err.message,
    }
}

async fn trigger_vehicle() -> String {
    let flags = crate::workspace::triggers();
    if !flags.scheduler_active.load(Ordering::SeqCst) {
        return "车辆轮询未启动".to_string();
    }
    let seq = flags.vehicle_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
    flags.vehicle.store(true, Ordering::SeqCst);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    loop {
        if flags.vehicle_done_seq.load(Ordering::SeqCst) >= seq {
            return flags
                .vehicle_error
                .lock()
                .ok()
                .and_then(|error| error.clone())
                .unwrap_or_else(|| "ok".to_string());
        }
        if tokio::time::Instant::now() >= deadline {
            return "车辆拉取超时".to_string();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn handle_quick_auth(
    request: &WorkspaceRequest,
    ctx: &QuickAuthContext,
) -> WorkspaceResponse {
    let bad_format = || WorkspaceResponse::json(400, json!({"ok": false, "error": "请求格式不对"}));
    if content_length(request).is_some_and(|len| len > MAX_BODY as u64)
        || request.body.len() > MAX_BODY
    {
        return bad_format();
    }
    let body: Map<String, Value> = if request.body.is_empty() {
        Map::new()
    } else {
        match serde_json::from_slice::<Value>(&request.body) {
            Ok(Value::Object(map)) => map,
            Ok(Value::Null) => return bad_format(),
            Ok(_) => Map::new(),
            Err(_) => return bad_format(),
        }
    };
    let field = |name: &str| {
        body.get(name)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let (text, slot, url, token) = (field("text"), field("slot"), field("url"), field("token"));
    if text.trim().is_empty() && slot.is_empty() {
        return WorkspaceResponse::json(
            400,
            json!({"ok": false, "error": "请先选中失效的接口，再填写地址和 Bearer Token"}),
        );
    }
    let result = if !text.trim().is_empty() {
        apply_quick_auth(&text, ctx)
    } else {
        apply_slot_auth(&slot, &url, &token, ctx)
    };
    if !result.ok {
        let error = if result.warnings.is_empty() {
            "没有可用的内容".to_string()
        } else {
            result.warnings.join("；")
        };
        return WorkspaceResponse::json(
            400,
            json!({"ok": false, "error": error, "result": result.to_json()}),
        );
    }
    let mut parts: Vec<String> = Vec::new();
    if result.token_updated {
        parts.push("Token".to_string());
    }
    parts.extend(result.updated.iter().cloned());
    if let Some(power) = result.power.as_deref().filter(|power| !power.is_empty()) {
        parts.push(format!("加电 {power}"));
    }
    let message = format!("快速更新 · {}", parts.join(" · "));
    post_fetch_log(ctx.sidecar_url.as_deref(), &message).await;

    let runs_vehicle = trigger_vehicle().await;
    let runs_change = trigger_change(ctx).await;

    WorkspaceResponse::json(
        200,
        json!({
            "ok": true,
            "result": result.to_json(),
            "runs": {"vehicle": runs_vehicle, "change": runs_change},
        }),
    )
}

/// Handles `GET /api/auth-slots` and `POST /api/quick-auth`; `None` leaves other paths alone.
pub async fn handle(
    request: &WorkspaceRequest,
    ctx: &QuickAuthContext,
) -> Option<WorkspaceResponse> {
    match request.path.as_str() {
        "/api/auth-slots" => match request.method.as_str() {
            "GET" => Some(WorkspaceResponse::json(
                200,
                json!({"ok": true, "slots": auth_slot_snapshot(&ctx.data_dir)}),
            )),
            "HEAD" => Some(WorkspaceResponse::json(
                404,
                json!({"ok": false, "error": "not_found"}),
            )),
            _ => Some(WorkspaceResponse::json(
                405,
                json!({"ok": false, "error": "method_not_allowed"}),
            )),
        },
        "/api/quick-auth" => match request.method.as_str() {
            "POST" => Some(handle_quick_auth(request, ctx).await),
            "GET" | "HEAD" => Some(WorkspaceResponse::json(
                404,
                json!({"ok": false, "error": "not_found"}),
            )),
            _ => Some(WorkspaceResponse::json(
                405,
                json!({"ok": false, "error": "method_not_allowed"}),
            )),
        },
        _ => None,
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    #[test]
    fn scoped_dirs_resolve_account_and_database_path() {
        let root = std::env::temp_dir().join(format!("nio-qscope-{}", nio_auth::random_uuid()));
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let scoped = root.join("profiles").join("p1").join("v1");
        std::fs::create_dir_all(&scoped).unwrap();

        let account = change_account_from_dir(&scoped).unwrap();
        assert_eq!(account.profile, "p1");
        assert_eq!(account.vehicle_id, "v1");
        assert_eq!(change_db_dir(&scoped, true), data);

        let legacy = root.join("profiles").join("p1").join("account");
        std::fs::create_dir_all(&legacy).unwrap();
        let account = change_account_from_dir(&legacy).unwrap();
        assert_eq!(account.vehicle_id, "default");
        assert_eq!(change_db_dir(&legacy, true), data);

        // Unscoped base dir stays as-is and is not treated as an active-session scope.
        assert!(change_account_from_dir(&data).is_none());
        assert_eq!(change_db_dir(&data, false), data);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
