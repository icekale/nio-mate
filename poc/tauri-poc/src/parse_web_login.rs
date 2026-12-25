//! Rust port of `scripts/nio-session.ts#parseWebLogin` and `electron/nio-account.ts#readLogin`.
//!
//! JS semantics preserved on purpose:
//! - `decodeURIComponent` (strict `%XX` UTF-8, `+` stays `+`, literal non-ASCII passes through)
//! - `??` (nullish coalescing: skips only `null`/missing, not `""`/`0`/`false`)
//! - `Number()` coercion for expiry fields and `String()` coercion for `userId`
//! - ASCII-only token regex `^[\w.~+/-]{16,8192}={0,2}$`
//! - lenient base64url JWT payload decode (never panics; failure keeps the pre-JWT expiry)
//! - cookie expiry minimum, epoch seconds (< 1e11) vs milliseconds

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LOGIN_COOKIE_NAME: &str = "nio-account-info";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebLogin {
    pub token: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<f64>,
    #[serde(rename = "userId")]
    pub user_id: String,
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// JS `decodeURIComponent`. Consecutive `%XX` bytes are decoded as one strict UTF-8 sequence;
/// a malformed escape or invalid UTF-8 returns `Err(())` (JS throws URIError).
pub fn decode_uri_component(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut group: Vec<u8> = Vec::new();
            while i < bytes.len() && bytes[i] == b'%' {
                if i + 2 >= bytes.len() {
                    return Err(());
                }
                let hi = hex_val(bytes[i + 1]).ok_or(())?;
                let lo = hex_val(bytes[i + 2]).ok_or(())?;
                group.push((hi << 4) | lo);
                i += 3;
            }
            let s = std::str::from_utf8(&group).map_err(|_| ())?;
            out.extend_from_slice(s.as_bytes());
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

/// JS `encodeURIComponent` (used for `seedSiteCookie` value parity).
pub fn encode_uri_component(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() * 2);
    for &b in s.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

fn radix_to_f64(rest: &str, radix: u32) -> f64 {
    if rest.is_empty() {
        return f64::NAN;
    }
    let mut acc = 0.0f64;
    for c in rest.chars() {
        let d = match c.to_digit(radix) {
            Some(d) => d as f64,
            None => return f64::NAN,
        };
        acc = acc * radix as f64 + d;
    }
    acc
}

fn is_js_decimal_literal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return false;
        }
    }
    i == b.len()
}

/// JS `Number(string)` for the string cases reachable from JSON values.
fn js_string_to_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return radix_to_f64(rest, 16);
    }
    if let Some(rest) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return radix_to_f64(rest, 2);
    }
    if let Some(rest) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        return radix_to_f64(rest, 8);
    }
    if !is_js_decimal_literal(t) {
        return f64::NAN;
    }
    // Rust's f64 parser accepts the same decimal forms validated above.
    t.parse::<f64>().unwrap_or(f64::NAN)
}

fn js_number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if n == 0.0 {
        return "0".into();
    }
    let abs = n.abs();
    if abs < 1e21 && abs >= 1e-6 {
        if n.fract() == 0.0 {
            return (n as i128).to_string();
        }
        return format!("{n}");
    }
    // Exponential form like JS String(1e21) = "1e+21", String(1e-7) = "1e-7".
    let raw = format!("{n:e}");
    match raw.split_once('e') {
        Some((mant, exp)) => {
            if exp.starts_with('-') {
                format!("{mant}e{exp}")
            } else {
                format!("{mant}e+{exp}")
            }
        }
        None => raw,
    }
}

fn js_join(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(js_join).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// JS `String(value)` coercion.
pub fn js_to_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(_) => js_join(v),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// JS `Number(value)` coercion for JSON values.
pub fn js_number(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => js_string_to_number(s),
        Value::Array(_) => js_string_to_number(&js_join(v)),
        Value::Object(_) => f64::NAN,
    }
}

/// JS `epochMs(value)`: finite and > 0; < 1e11 treated as seconds, else milliseconds.
pub fn epoch_ms(v: &Value) -> Option<f64> {
    epoch_ms_f64(js_number(v))
}

pub fn epoch_ms_f64(n: f64) -> Option<f64> {
    if !n.is_finite() || n <= 0.0 {
        return None;
    }
    Some(if n < 1e11 { n * 1000.0 } else { n })
}

/// Regex `^[\w.~+/-]{16,8192}={0,2}$` with ASCII `\w`.
pub fn token_valid(token: &str) -> bool {
    let bytes = token.as_bytes();
    let mut end = bytes.len();
    let mut eq = 0;
    while end > 0 && bytes[end - 1] == b'=' {
        eq += 1;
        end -= 1;
        if eq > 2 {
            return false;
        }
    }
    if !(16..=8192).contains(&end) {
        return false;
    }
    bytes[..end]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'~' | b'+' | b'/' | b'-'))
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

/// Lenient Node `Buffer.from(part, "base64url")`: accepts URL-safe and standard base64,
/// ignores invalid characters, tolerates missing padding. Never panics.
pub fn base64url_decode_lenient(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for &b in input.as_bytes() {
        if let Some(v) = b64_val(b) {
            buf = ((buf << 6) | v as u32) & 0xFFFFF;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(((buf >> bits) & 0xFF) as u8);
            }
        }
    }
    out
}

fn jwt_exp(token: &str) -> Option<f64> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let bytes = base64url_decode_lenient(parts[1]);
    let text = String::from_utf8_lossy(&bytes);
    let v: Value = serde_json::from_str(&text).ok()?;
    let obj = v.as_object()?;
    let exp = obj.get("exp")?;
    epoch_ms(exp)
}

fn nullish<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if !v.is_null() {
                return Some(v);
            }
        }
    }
    None
}

/// Port of `parseWebLogin(value, cookieExpiry?)`. `cookie_expiry` is epoch seconds (Electron
/// `Cookie.expirationDate`), or `None` when absent.
pub fn parse_web_login(value: &str, cookie_expiry: Option<f64>) -> Option<WebLogin> {
    let decoded = decode_uri_component(value).ok()?;
    let info: Value = serde_json::from_str(&decoded).ok()?;
    let obj = info.as_object()?;

    let token = nullish(obj, &["access_token", "accessToken", "token"])?.as_str()?;
    if !token_valid(token) {
        return None;
    }

    let mut expires_at = nullish(obj, &["expires_at", "expire_time", "expiresAt"]).and_then(epoch_ms);
    if let Some(jwt) = jwt_exp(token) {
        expires_at = Some(jwt);
    }
    if let Some(end) = cookie_expiry.and_then(epoch_ms_f64) {
        if expires_at.map_or(true, |e| end < e) {
            expires_at = Some(end);
        }
    }

    let user_id = nullish(obj, &["user_id", "userId", "account_id"])
        .map(js_to_string)
        .unwrap_or_default();

    Some(WebLogin {
        token: token.to_string(),
        expires_at,
        user_id,
    })
}

/// Electron `readLogin`: strip ONE leading dot; accept only `nio.cn` and `www.nio.cn`.
pub fn cookie_domain_accepted(domain: &str) -> bool {
    let stripped = domain.strip_prefix('.').unwrap_or(domain);
    matches!(stripped, "nio.cn" | "www.nio.cn")
}

pub fn read_login(
    name: &str,
    domain: &str,
    value: &str,
    cookie_expiry: Option<f64>,
) -> Option<WebLogin> {
    if name != LOGIN_COOKIE_NAME {
        return None;
    }
    if !cookie_domain_accepted(domain) {
        return None;
    }
    parse_web_login(value, cookie_expiry)
}

/// Injected `nio-account-info` JSON payload (key order preserved). Uses `access_token`, which is
/// the field the live NIO site writes and reads (observed on 2026-12-25 real logins). Electron
/// `seedSiteCookie` wrote `token`; `parseWebLogin` accepts both, but www.nio.cn did not treat the
/// `token`-only payload as logged in (R9, REPORT §6.8).
pub fn seed_cookie_json(token: &str, token_type: Option<&str>, user_id: &str) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    format!(
        "{{\"access_token\":{},\"token_type\":{},\"type\":\"login\",\"brand\":\"nio\",\"avatar\":\"\",\"nike_name\":\"\",\"account_id\":{}}}",
        q(token),
        q(token_type.unwrap_or("Bearer")),
        q(user_id)
    )
}

/// Exact `seedSiteCookie` cookie value: `encodeURIComponent(JSON.stringify({...}))`.
pub fn seed_cookie_value(token: &str, token_type: Option<&str>, user_id: &str) -> String {
    encode_uri_component(&seed_cookie_json(token, token_type, user_id))
}

/// `seedSiteCookie` expiry in epoch seconds: `floor(expiresAt / 1000)` or `now + 604800`.
pub fn seed_cookie_expiry(expires_at_ms: Option<f64>, now_secs: f64) -> f64 {
    match expires_at_ms {
        Some(ms) if ms.is_finite() && ms > 0.0 => (ms / 1000.0).floor(),
        _ => now_secs.floor() + 604800.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vectors() -> Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/session/vectors.json");
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        serde_json::from_str(&raw).expect("vectors.json is valid JSON")
    }

    #[test]
    fn fixture_parse_web_login_all_vectors() {
        let v = vectors();
        let cases = v["parseWebLogin"].as_array().expect("parseWebLogin array");
        assert_eq!(cases.len(), 26, "fixture must contain the 26 frozen parseWebLogin cases");
        let mut failures = Vec::new();
        for case in cases {
            let name = case["name"].as_str().unwrap_or("<unnamed>");
            let value = case["value"].as_str().expect("case.value string");
            let cookie_expiry = case["cookieExpiry"].as_f64();
            let got = parse_web_login(value, cookie_expiry);
            let expected = &case["expected"];
            if expected.is_null() {
                if got.is_some() {
                    failures.push(format!("{name}: expected null, got {got:?}"));
                }
            } else {
                let want = WebLogin {
                    token: expected["token"].as_str().expect("expected.token").to_string(),
                    expires_at: expected["expiresAt"].as_f64(),
                    user_id: expected["userId"].as_str().expect("expected.userId").to_string(),
                };
                match got {
                    Some(g) if g == want => {}
                    Some(g) => failures.push(format!("{name}: expected {want:?}, got {g:?}")),
                    None => failures.push(format!("{name}: expected {want:?}, got None")),
                }
            }
        }
        assert!(failures.is_empty(), "parseWebLogin vector mismatches:\n{}", failures.join("\n"));
    }

    #[test]
    fn token_length_and_padding_boundaries() {
        assert!(!token_valid(&"a".repeat(15)));
        assert!(token_valid(&"a".repeat(16)));
        assert!(token_valid(&"a".repeat(8192)));
        assert!(!token_valid(&"a".repeat(8193)));
        // trailing '=' counts: 0..=2 allowed, 3 rejected
        assert!(token_valid(&format!("{}=", "a".repeat(16))));
        assert!(token_valid(&format!("{}==", "a".repeat(16))));
        assert!(!token_valid(&format!("{}===", "a".repeat(16))));
        // body 15 + "=" is body 15 -> invalid
        assert!(!token_valid(&format!("{}=", "a".repeat(15))));
        // max body 8192 + 2 '=' valid; 8193 + '=' invalid
        assert!(token_valid(&format!("{}==", "a".repeat(8192))));
        assert!(!token_valid(&format!("{}=", "a".repeat(8193))));
        // allowed body characters (16 chars minimum)
        assert!(token_valid("abcDEF012_.~+/-X"));
        assert!(token_valid("abcdefghijklmnop"));
        assert!(token_valid("0123456789abcdef"));
        assert!(token_valid("AAAA.BBBB-CCCC~DDDD+EEEE/FFFF"));
        assert!(!token_valid("token@0123456789"));
        assert!(!token_valid("token 0123456789"));
        // unicode letters are NOT \w
        assert!(!token_valid("töken0123456789"));
        // '=' inside the body
        assert!(!token_valid("abc=def0123456789"));
    }

    #[test]
    fn expiry_boundaries_and_number_coercion() {
        let t = "token-plain-0123456789";
        let p = |extra: Value, cookie: Option<f64>| {
            let mut o = serde_json::Map::new();
            o.insert("token".into(), json!(t));
            if let Value::Object(m) = extra {
                for (k, v) in m {
                    o.insert(k, v);
                }
            }
            parse_web_login(&Value::Object(o).to_string(), cookie)
        };
        // 0 / negative / NaN-ish -> null
        assert_eq!(p(json!({"expires_at": 0}), None).unwrap().expires_at, None);
        assert_eq!(p(json!({"expires_at": -5}), None).unwrap().expires_at, None);
        assert_eq!(p(json!({"expires_at": "abc"}), None).unwrap().expires_at, None);
        // seconds vs ms boundary at 1e11
        assert_eq!(p(json!({"expires_at": 99999999999i64}), None).unwrap().expires_at, Some(99999999999000.0));
        assert_eq!(p(json!({"expires_at": 100000000000i64}), None).unwrap().expires_at, Some(100000000000.0));
        // numeric strings, whitespace, bool, array coercion
        assert_eq!(p(json!({"expires_at": "1900000000"}), None).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": " 1900000000 "}), None).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": "1.9e9"}), None).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": true}), None).unwrap().expires_at, Some(1000.0));
        assert_eq!(p(json!({"expires_at": false}), None).unwrap().expires_at, None);
        assert_eq!(p(json!({"expires_at": []}), None).unwrap().expires_at, None);
        assert_eq!(p(json!({"expires_at": [5]}), None).unwrap().expires_at, Some(5000.0));
        assert_eq!(p(json!({"expires_at": "0x10"}), None).unwrap().expires_at, Some(16000.0));
        assert_eq!(p(json!({"expires_at": {}}), None).unwrap().expires_at, None);
        assert_eq!(p(json!({"expires_at": "Infinity"}), None).unwrap().expires_at, None);
        // cookie expiry: smaller/larger/zero/negative/ms/seconds/non-numeric
        assert_eq!(p(json!({"expires_at": 1900000000}), Some(0.0)).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": 1900000000}), Some(-1.0)).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": 1900000000}), Some(f64::NAN)).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": 1900000000}), Some(1800000000.0)).unwrap().expires_at, Some(1800000000000.0));
        assert_eq!(p(json!({"expires_at": 1900000000}), Some(2000000000.0)).unwrap().expires_at, Some(1900000000000.0));
        assert_eq!(p(json!({"expires_at": 1900000000000i64}), Some(1800000000000.0)).unwrap().expires_at, Some(1800000000000.0));
        assert_eq!(p(json!({}), Some(2000000000.0)).unwrap().expires_at, Some(2000000000000.0));
    }

    #[test]
    fn jwt_lenient_decode_and_parts() {
        // payload {"exp":1900000000,"sub":"u"} with URL-safe base64 (no padding)
        let jwt = "eyJhbGciOiJub25lIn0.eyJleHAiOjE5MDAwMDAwMDAsInN1YiI6InUifQ.sig";
        let v = parse_web_login(&json!({"access_token": jwt}).to_string(), None).unwrap();
        assert_eq!(v.expires_at, Some(1900000000000.0));
        // lenient: invalid base64 characters inside the payload are ignored ('~' is allowed by the token regex)
        let payload = "eyJleHAiOjE5MDAwMDAwMDB9"; // {"exp":1900000000}
        let noisy = format!("eyJhbGciOiJub25lIn0.{}~~.sig", payload);
        let v = parse_web_login(&json!({"access_token": noisy}).to_string(), None).unwrap();
        assert_eq!(v.expires_at, Some(1900000000000.0));
        // trailing token padding ('=' up to 2) is tolerated and payload without padding still decodes
        let padded = format!("eyJhbGciOiJub25lIn0.{}.sig==", payload);
        let v = parse_web_login(&json!({"access_token": padded}).to_string(), None).unwrap();
        assert_eq!(v.expires_at, Some(1900000000000.0));
        // 4 parts not decoded
        let four = "eyJhbGciOiJub25lIn0.eyJleHAiOjE5MDAwMDAwMDB9.sig.extra";
        let v = parse_web_login(&json!({"access_token": four, "expires_at": 1700000000}).to_string(), None).unwrap();
        assert_eq!(v.expires_at, Some(1700000000000.0));
        // jwt exp wins over cookie expiry only when smaller? cookie min still applies
        let v = parse_web_login(&json!({"access_token": jwt}).to_string(), Some(1800000000.0)).unwrap();
        assert_eq!(v.expires_at, Some(1800000000000.0));
        // malformed / non-object payloads never panic and keep the pre-JWT expiry
        for bad in ["aaaaaaaaaaaaaaaa.~~~.sig", "aaaaaaaaaaaaaaaa.e30.sig", "aaaaaaaaaaaaaaaa.bm90LWpzb24.sig", "aaaaaaaaaaaaaaaa....sig"] {
            let v = parse_web_login(&json!({"access_token": bad, "expires_at": 1700000000}).to_string(), None).unwrap();
            assert_eq!(v.expires_at, Some(1700000000000.0), "bad={bad}");
        }
    }

    #[test]
    fn nullish_and_string_coercion() {
        let t = "token-plain-0123456789";
        // null access_token falls through; empty string does NOT fall through
        let v = parse_web_login(&json!({"access_token": null, "token": t}).to_string(), None).unwrap();
        assert_eq!(v.token, t);
        assert!(parse_web_login(&json!({"access_token": "", "token": t}).to_string(), None).is_none());
        // non-string token does not fall through
        assert!(parse_web_login(&json!({"access_token": 123, "token": t}).to_string(), None).is_none());
        // userId coercions
        let u = |extra: Value| parse_web_login(&Value::Object({
            let mut m = serde_json::Map::new();
            m.insert("token".into(), json!(t));
            if let Value::Object(x) = extra { for (k, v) in x { m.insert(k, v); } }
            m
        }).to_string(), None).unwrap().user_id;
        assert_eq!(u(json!({"user_id": 123})), "123");
        assert_eq!(u(json!({"user_id": false})), "false");
        assert_eq!(u(json!({"user_id": ""})), "");
        assert_eq!(u(json!({"user_id": null, "userId": "u2"})), "u2");
        assert_eq!(u(json!({"account_id": "acct"})), "acct");
        assert_eq!(u(json!({"user_id": ["a", "b"]})), "a,b");
        assert_eq!(u(json!({"user_id": {"x": 1}})), "[object Object]");
        assert_eq!(u(json!({})), "");
        // non-object JSON returns null
        for raw in ["null", "123", "\"str\"", "[]", "true"] {
            assert!(parse_web_login(raw, None).is_none(), "raw={raw}");
        }
    }

    #[test]
    fn uri_decode_semantics() {
        assert_eq!(decode_uri_component("a+b%20c").unwrap(), "a+b c");
        assert_eq!(decode_uri_component("%E4%B8%AD").unwrap(), "中");
        assert_eq!(decode_uri_component("中").unwrap(), "中");
        assert!(decode_uri_component("%ZZ").is_err());
        assert!(decode_uri_component("%").is_err());
        assert!(decode_uri_component("%4").is_err());
        assert!(decode_uri_component("%C0%AF").is_err()); // overlong
        assert!(decode_uri_component("%ED%A0%80").is_err()); // surrogate
        assert!(decode_uri_component("%E4%41").is_err());
        // encodeURIComponent parity on seed payload
        let enc = encode_uri_component("{\"a\":\"中 +/\"}");
        assert_eq!(enc, "%7B%22a%22%3A%22%E4%B8%AD%20%2B%2F%22%7D");
        assert_eq!(decode_uri_component(&enc).unwrap(), "{\"a\":\"中 +/\"}");
    }

    #[test]
    fn read_login_domain_matrix() {
        let value = json!({"token": "token-plain-0123456789", "user_id": "u"}).to_string();
        for ok in ["nio.cn", ".nio.cn", "www.nio.cn", ".www.nio.cn"] {
            assert!(read_login("nio-account-info", ok, &value, None).is_some(), "{ok} should be accepted");
        }
        for bad in ["app.nio.cn", "nio.com", ".nio.com", "evil.nio.cn", "nio.cn.evil.com", "", "..nio.cn", "www.nio.cn."] {
            assert!(read_login("nio-account-info", bad, &value, None).is_none(), "{bad} should be rejected");
        }
        assert!(read_login("other", "nio.cn", &value, None).is_none());
    }

    #[test]
    fn seed_cookie_round_trip() {
        let token = "vector-token-0123456789";
        let value = seed_cookie_value(token, None, "user-1");
        let json_text = decode_uri_component(&value).unwrap();
        assert_eq!(
            json_text,
            "{\"access_token\":\"vector-token-0123456789\",\"token_type\":\"Bearer\",\"type\":\"login\",\"brand\":\"nio\",\"avatar\":\"\",\"nike_name\":\"\",\"account_id\":\"user-1\"}"
        );
        let expires = 1_900_000_000_000.0;
        let cookie_exp = seed_cookie_expiry(Some(expires), 1_700_000_000.0);
        assert_eq!(cookie_exp, 1_900_000_000.0);
        let parsed = parse_web_login(&value, Some(cookie_exp)).unwrap();
        assert_eq!(parsed.token, token);
        assert_eq!(parsed.user_id, "user-1");
        assert_eq!(parsed.expires_at, Some(expires));
        // default expiry: now + 604800 s
        assert_eq!(seed_cookie_expiry(None, 1_700_000_000.9), 1_700_604_800.0);
        // token_type override preserved
        assert!(seed_cookie_json(token, Some("MAC"), "u").contains("\"token_type\":\"MAC\""));
    }

    #[test]
    fn js_number_formatting() {
        assert_eq!(js_number_to_string(123.0), "123");
        assert_eq!(js_number_to_string(-0.0), "0");
        assert_eq!(js_number_to_string(1.5), "1.5");
        assert_eq!(js_number_to_string(1e21), "1e+21");
        assert_eq!(js_number_to_string(1e-7), "1e-7");
        assert_eq!(js_number_to_string(f64::NAN), "NaN");
        assert_eq!(js_number_to_string(f64::INFINITY), "Infinity");
    }
}
