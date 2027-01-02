//! The log under 「运行日志」: what every task read, when, and why it failed. Each car has its own
//! `fetch-log.json`, and logins never get into it.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "fetch-log.json";
pub const MAX_LOGS: usize = 500;
/// How many entries of each task keep the whole answer. The file is written anew with every entry,
/// and the answers were most of it. `vehicle.json` and the others have the latest one anyway.
pub const MAX_RAW: usize = 5;
/// An answer longer than this only shows its beginning.
const MAX_ANSWER_CHARS: usize = 800_000;
const MAX_MESSAGE_CHARS: usize = 500;

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

/// The page tells entries apart by this, also several of one millisecond.
fn next_id(now: i64) -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{now}-{:x}-{count:x}", std::process::id())
}

/* ---------- What stays out of the log ---------- */

const HIDDEN: &str = "[redacted]";

/// Whether the value of a field with this name could let someone else into the account.
pub(crate) fn is_secret(name: &str) -> bool {
    // In lower case, like the name they are looked for in.
    const WORDS: [&str; 6] = [
        "token",
        "authorization",
        "password",
        "secret",
        "cookie",
        "bearer",
    ];
    let name = name.to_ascii_lowercase();
    WORDS.iter().any(|word| name.contains(word))
}

/// `Bearer abc` keeps only its first word, wherever it stands in a text.
fn hide_bearer(text: &str) -> String {
    const WORD: &str = "bearer";
    let lower = text.to_ascii_lowercase();
    let mut shown = String::with_capacity(text.len());
    let mut done = 0;
    while let Some(at) = lower[done..].find(WORD) {
        let word_end = done + at + WORD.len();
        let after = &text[word_end..];
        let token = after.trim_start();
        if token.is_empty() || token.len() == after.len() {
            shown.push_str(&text[done..word_end]);
            done = word_end;
            continue;
        }
        shown.push_str(&text[done..done + at]);
        shown.push_str("Bearer ");
        shown.push_str(HIDDEN);
        let token_len = token.find(char::is_whitespace).unwrap_or(token.len());
        done = text.len() - token.len() + token_len;
    }
    shown + &text[done..]
}

/// The same for an address or a form, and there also the values of `sign`, `…token` and `…key`.
fn hide_in_request(text: &str) -> String {
    let text = hide_bearer(text);
    let mut shown = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['?', '&']) {
        let (before, field) = rest.split_at(at + 1);
        shown.push_str(before);
        rest = field;
        let in_name = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
        let (name, value) = field.split_at(field.find(|ch| !in_name(ch)).unwrap_or(field.len()));
        let lower = name.to_ascii_lowercase();
        let secret = lower == "sign" || lower.ends_with("token") || lower.ends_with("key");
        if secret && value.starts_with('=') {
            shown.push_str(name);
            shown.push('=');
            shown.push_str(HIDDEN);
            let ends = |ch: char| ch == '&' || ch.is_whitespace();
            rest = &value[value.find(ends).unwrap_or(value.len())..];
        }
    }
    shown + rest
}

/// How much is kept of what a task noted down.
struct Limits {
    depth: usize,
    items: usize,
    chars: usize,
}
const NOTES: Limits = Limits {
    depth: 8,
    items: 30,
    chars: MAX_MESSAGE_CHARS,
};
/// NIO's own answer stays whole, as it is there to be looked into.
const ANSWER: Limits = Limits {
    depth: 64,
    items: usize::MAX,
    chars: usize::MAX,
};

fn clean(value: &Value, limits: &Limits, depth: usize) -> Value {
    if depth > limits.depth {
        return "[truncated]".into();
    }
    let inner = |value: &Value| clean(value, limits, depth + 1);
    match value {
        Value::String(text) => {
            let text: String = hide_bearer(text).chars().take(limits.chars).collect();
            text.into()
        }
        Value::Array(items) => items.iter().take(limits.items).map(inner).collect(),
        Value::Object(fields) => {
            let field = |(name, value): (&String, &Value)| match is_secret(name) {
                true => (name.clone(), HIDDEN.into()),
                false => (name.clone(), inner(value)),
            };
            Value::Object(fields.iter().map(field).collect())
        }
        plain => plain.clone(),
    }
}

/// Of a very long answer the beginning, as text.
fn clean_answer(answer: &Value) -> Value {
    let answer = clean(answer, &ANSWER, 0);
    let text = answer.to_string();
    let length = text.chars().count();
    if length <= MAX_ANSWER_CHARS {
        return answer;
    }
    // Inside another JSON text, quotes and backslashes take up two characters.
    let mut room = MAX_ANSWER_CHARS - 200;
    let fits = |ch: &char| {
        let takes = if matches!(ch, '"' | '\\') { 2 } else { 1 };
        let fits = room >= takes;
        room = room.saturating_sub(takes);
        fits
    };
    json!({
        "_truncated": true,
        "originalSizeChars": length,
        "message": "蔚来的回答太长，只留下开头",
        "preview": text.chars().take_while(fits).collect::<String>(),
    })
}

fn clean_request(request: &Value) -> Value {
    let text = |name: &str| {
        let text = request[name].as_str().filter(|text| !text.is_empty());
        text.map(hide_in_request)
    };
    let method = text("method").unwrap_or_else(|| "GET".into());
    json!({"method": method, "url": text("url"), "body": text("body")})
}

/// What a task noted down. `apiRequest` and `rawResponse` are what it sent to NIO and got back.
pub fn clean_detail(detail: &Map<String, Value>) -> Map<String, Value> {
    let field = |(name, value): (&String, &Value)| {
        let cleaned = match name.as_str() {
            "apiRequest" if !value.is_object() => return None,
            "apiRequest" => clean_request(value),
            "rawResponse" => clean_answer(value),
            name if is_secret(name) => HIDDEN.into(),
            _ => clean(value, &NOTES, 1),
        };
        Some((name.clone(), cleaned))
    };
    detail.iter().filter_map(field).collect()
}

/* ---------- The file ---------- */

fn lock() -> MutexGuard<'static, ()> {
    static FILES: Mutex<()> = Mutex::new(());
    FILES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A file that cannot be understood counts as empty.
fn read(data_dir: &Path) -> Vec<Value> {
    let text = std::fs::read(data_dir.join(FILE)).unwrap_or_default();
    let mut logs: Vec<Value> = serde_json::from_slice(&text).unwrap_or_default();
    logs.drain(..logs.len().saturating_sub(MAX_LOGS));
    logs
}

/// Oldest first.
pub fn read_logs(data_dir: &Path) -> Vec<Value> {
    let _turn = lock();
    read(data_dir)
}

/// Adds an entry and drops the oldest beyond `MAX_LOGS`. Returns its id.
pub fn append(
    data_dir: &Path,
    slot: &str,
    level: &str,
    message: &str,
    detail: Option<&Value>,
) -> String {
    let now = now_ms();
    let id = next_id(now);
    let message: String = hide_bearer(message)
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .collect();
    let entry = json!({
        "id": id,
        "at": now,
        "slot": slot,
        "level": level,
        "message": message,
        "detail": detail.and_then(Value::as_object).map(clean_detail),
    });
    let _turn = lock();
    let mut logs = read(data_dir);
    logs.push(entry);
    logs.drain(..logs.len().saturating_sub(MAX_LOGS));
    drop_old_answers(&mut logs);
    let text = Value::Array(logs).to_string();
    if let Err(err) = nio_auth::write_private_atomic(&data_dir.join(FILE), text.as_bytes()) {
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
