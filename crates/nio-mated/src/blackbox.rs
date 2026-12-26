//! Pure-Rust Tongdun (TrustDevice) Black-Box for the NIO website login.
//!
//! The website's `fm.js` (TrustDeviceJs Pro v3.9.3) collects a body of device signals, sends
//! them to `palm.nio.com/web3_8/profile.json` and receives a 23-character `tokenId`. It then
//! decorates that token into the 26-character `Black-Box` header. No browser is needed for the
//! second half, and the first half is a plain signed GET that can be issued from Rust:
//!
//! 1. `token_id` and the JSONP callback name are generated fresh per login.
//! 2. The 11 opaque device fields in `fixtures/login/blackbox-template.json` are replayed.
//! 3. `h = MurmurHash3_x64_128("?" + query).hex()`.
//! 4. `profile.json` answers `_callback({"code":"000","result":{"tokenId":"..."}})`.
//! 5. `tokenId` is decorated locally into 26 characters.
//!
//! The template was captured once from a real `fm.js` run (app name `nio_h5_login`, desktop
//! Chrome-131 macOS user agent). If Tongdun ever starts answering `074`/`014`, capture a newer
//! template with the same 11 fields; the surrounding algorithm stays the same.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::Rng;
use serde::Deserialize;
use serde_json::Value;

const PROFILE_URL: &str = "https://palm.nio.com/web3_8/profile.json";
const PARTNER: &str = "nio";
const APP_NAME: &str = "nio_h5_login";
const LOGIN_ORIGIN: &str = "https://www.nio.cn";
const TEMPLATE_JSON: &str = include_str!("../../../fixtures/login/blackbox-template.json");
/// Query-parameter order used by the SDK when it forwards the device fields.
const FIELD_ORDER: [&str; 11] = ["a", "b", "c", "d", "g", "f", "e", "v", "idf", "w", "ct"];
const BASE62: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const HEX: &[u8; 16] = b"0123456789abcdef";

#[derive(Deserialize)]
struct TemplateFile {
    fields: DeviceFields,
}

#[derive(Deserialize)]
struct DeviceFields {
    a: String,
    b: String,
    c: String,
    d: String,
    g: String,
    f: String,
    e: String,
    v: String,
    idf: String,
    w: String,
    ct: String,
}

impl DeviceFields {
    fn get(&self, key: &str) -> &str {
        match key {
            "a" => &self.a,
            "b" => &self.b,
            "c" => &self.c,
            "d" => &self.d,
            "g" => &self.g,
            "f" => &self.f,
            "e" => &self.e,
            "v" => &self.v,
            "idf" => &self.idf,
            "w" => &self.w,
            "ct" => &self.ct,
            _ => "",
        }
    }
}

fn template() -> &'static DeviceFields {
    static TEMPLATE: OnceLock<DeviceFields> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let file: TemplateFile =
            serde_json::from_str(TEMPLATE_JSON).expect("embedded blackbox template is valid JSON");
        file.fields
    })
}

/// `encodeURIComponent`: letters, digits and `-_.!~*'()` stay literal, everything else is `%XX`.
fn encode_component(value: &str) -> String {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let literal = matches!(
            byte,
            b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')'
        );
        if literal {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX_UPPER[usize::from(byte >> 4)]));
            out.push(char::from(HEX_UPPER[usize::from(byte & 0x0f)]));
        }
    }
    out
}

fn build_profile_query(fields: &DeviceFields, token_id: &str, callback: &str) -> String {
    let mut parts = Vec::with_capacity(16);
    parts.push(format!("partner={}", encode_component(PARTNER)));
    parts.push(format!("app_name={}", encode_component(APP_NAME)));
    parts.push(format!("token_id={}", encode_component(token_id)));
    for key in FIELD_ORDER {
        parts.push(format!("{key}={}", encode_component(fields.get(key))));
    }
    parts.push(format!("_callback={}", encode_component(callback)));
    parts.join("&")
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

/// MurmurHash3 x64 128-bit, seed 0, returned as 32 lowercase hex characters (h1 then h2).
/// Same result as `fm.js`'s `hash128` for the ASCII query strings used here.
pub fn murmur3_x64_128_hex(data: &[u8]) -> String {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let mut h1: u64 = 0;
    let mut h2: u64 = 0;

    let mut chunks = data.chunks_exact(16);
    for chunk in &mut chunks {
        let mut k1 = u64::from_le_bytes(chunk[0..8].try_into().expect("8 bytes"));
        let mut k2 = u64::from_le_bytes(chunk[8..16].try_into().expect("8 bytes"));

        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1.rotate_left(27).wrapping_add(h2);
        h1 = h1.wrapping_mul(5).wrapping_add(0x52dc_e729);

        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2.rotate_left(31).wrapping_add(h1);
        h2 = h2.wrapping_mul(5).wrapping_add(0x3849_5ab5);
    }

    let tail = chunks.remainder();
    let mut k1: u64 = 0;
    let mut k2: u64 = 0;
    for (index, &byte) in tail.iter().enumerate() {
        if index < 8 {
            k1 |= u64::from(byte) << (8 * index);
        } else {
            k2 |= u64::from(byte) << (8 * (index - 8));
        }
    }
    if tail.len() > 8 {
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
    }
    if !tail.is_empty() {
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
    }

    let len = data.len() as u64;
    h1 ^= len;
    h2 ^= len;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);

    format!("{h1:016x}{h2:016x}")
}

/// Decorates a 23-character `tokenId` into the 26-character Black-Box, using the supplied
/// three base62 characters as the inserted noise (the SDK uses `Math.random()` for these).
fn salt_with_chars(token: &str, noise: [char; 3]) -> Result<String, String> {
    if token.len() != 23 || !token.is_ascii() {
        return Err(format!("同盾 tokenId 格式异常（长度 {}）", token.len()));
    }
    let first = token
        .as_bytes()
        .first()
        .and_then(|byte| char::from(*byte).to_digit(16))
        .ok_or_else(|| "同盾 tokenId 首字符不是十六进制".to_string())?;
    let mut out = String::with_capacity(26);
    out.push(char::from(b'g' + first as u8));
    out.push_str(&token[1..4]);
    out.push(noise[0]);
    out.push_str(&token[4..14]);
    out.push(noise[1]);
    out.push_str(&token[14..22]);
    out.push(noise[2]);
    out.push_str(&token[22..23]);
    Ok(out)
}

/// `tokenId` (23 chars) -> `Black-Box` (26 chars) with fresh random decoration characters.
pub fn blackbox_from_token(token: &str) -> Result<String, String> {
    let mut rng = rand::thread_rng();
    let noise = [
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
    ];
    salt_with_chars(token, noise)
}

fn fresh_ids() -> (String, String) {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut rng = rand::thread_rng();
    let random_hex: String = (0..13)
        .map(|_| char::from(HEX[rng.gen_range(0..16)]))
        .collect();
    let token_id = format!("nio-{millis}-{random_hex}");
    let callback = format!("_{millis}_{}", rng.gen_range(0..10_000));
    (token_id, callback)
}

/// Parses the JSONP answer of `profile.json` and returns `result.tokenId`.
pub fn parse_profile_response(body: &str) -> Result<String, String> {
    let body = body.trim();
    let open = body
        .find('(')
        .ok_or_else(|| "同盾 profile 响应不是 JSONP".to_string())?;
    let close = body
        .rfind(')')
        .ok_or_else(|| "同盾 profile 响应不是 JSONP".to_string())?;
    if close <= open {
        return Err("同盾 profile 响应不是 JSONP".to_string());
    }
    let value: Value = serde_json::from_str(&body[open + 1..close])
        .map_err(|err| format!("同盾 profile 响应解析失败: {err}"))?;
    let code = value["code"].as_str().unwrap_or_default();
    if code != "000" {
        let desc = value["desc"].as_str().unwrap_or_default();
        return Err(format!("同盾 profile 返回 {code} {desc}")
            .trim()
            .to_string());
    }
    value["result"]["tokenId"]
        .as_str()
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "同盾 profile 未返回 tokenId".to_string())
}

async fn fetch_blackbox_at(http: &reqwest::Client, profile_url: &str) -> Result<String, String> {
    let (token_id, callback) = fresh_ids();
    let query = build_profile_query(template(), &token_id, &callback);
    let signature = murmur3_x64_128_hex(format!("?{query}").as_bytes());
    let url = format!("{profile_url}?{query}&h={signature}");
    let response = http
        .get(url)
        .header("Accept", "*/*")
        .header("Referer", format!("{LOGIN_ORIGIN}/"))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|err| format!("同盾 profile 请求失败: {}", err.without_url()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("同盾 profile HTTP {}", status.as_u16()));
    }
    let body = response
        .text()
        .await
        .map_err(|err| format!("读取同盾 profile 响应失败: {err}"))?;
    let token = parse_profile_response(&body)?;
    blackbox_from_token(&token)
}

/// Requests a fresh login Black-Box (one lightweight GET to Tongdun's profile endpoint).
pub async fn fetch_login_blackbox(http: &reqwest::Client) -> Result<String, String> {
    fetch_blackbox_at(http, PROFILE_URL).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vectors() -> Value {
        serde_json::from_str(include_str!(
            "../../../fixtures/login/blackbox-vectors.json"
        ))
        .unwrap()
    }

    fn unsalt(blackbox: &str) -> String {
        // Inverse of the first-character mapping: g..v -> 0..f, then drop the three noise chars.
        let first = blackbox.as_bytes()[0].wrapping_sub(b'g');
        format!(
            "{:x}{}{}{}{}",
            first,
            &blackbox[1..4],
            &blackbox[5..15],
            &blackbox[16..24],
            &blackbox[25..26]
        )
    }

    #[test]
    fn murmur3_matches_the_reference_vectors() {
        for item in vectors()["murmur3_x64_128"].as_array().unwrap() {
            let input = item["input"].as_str().unwrap();
            assert_eq!(
                murmur3_x64_128_hex(input.as_bytes()),
                item["expected"].as_str().unwrap(),
                "input={input:?}"
            );
        }
    }

    #[test]
    fn salt_reproduces_the_captured_blackbox() {
        let vector = &vectors()["salt_vector"];
        let token = vector["token"].as_str().unwrap();
        let inserted = vector["inserted"].as_array().unwrap();
        let noise = [
            inserted[0].as_str().unwrap().chars().next().unwrap(),
            inserted[1].as_str().unwrap().chars().next().unwrap(),
            inserted[2].as_str().unwrap().chars().next().unwrap(),
        ];
        let blackbox = salt_with_chars(token, noise).unwrap();
        assert_eq!(blackbox, vector["blackbox"].as_str().unwrap());
        assert_eq!(blackbox.len(), 26);
        assert_eq!(unsalt(&blackbox), token);
        // Random decoration still gives a valid 26-character token for the same core.
        let random = blackbox_from_token(token).unwrap();
        assert_eq!(random.len(), 26);
        assert_eq!(unsalt(&random), token);
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        assert!(blackbox_from_token("short").is_err());
        assert!(blackbox_from_token(&"z".repeat(23)).is_err());
        assert!(blackbox_from_token(&"中".repeat(23)).is_err());
    }

    #[test]
    fn profile_query_and_signature_match_the_captured_fmjs_request() {
        let vectors = vectors();
        let query = build_profile_query(
            template(),
            vectors["captured_token_id"].as_str().unwrap(),
            vectors["captured_callback"].as_str().unwrap(),
        );
        assert_eq!(query, vectors["captured_profile_query"].as_str().unwrap());
        let signed = format!("?{query}");
        assert_eq!(
            murmur3_x64_128_hex(signed.as_bytes()),
            vectors["captured_profile_hash"].as_str().unwrap()
        );
    }

    #[test]
    fn profile_response_is_parsed() {
        let token = "2WPV17982783564yVeQxyf5";
        let body = format!("_1798278365_123({{\"code\":\"000\",\"result\":{{\"tokenId\":\"{token}\",\"xxid\":\"x\"}},\"desc\":\"\"}});");
        assert_eq!(parse_profile_response(&body).unwrap(), token);
        assert!(parse_profile_response("{\"code\":\"074\"}").is_err());
        assert!(
            parse_profile_response("_1({\"code\":\"074\",\"desc\":\"数据伪造\"})")
                .unwrap_err()
                .contains("074")
        );
        assert!(parse_profile_response("_1({\"code\":\"000\",\"result\":{}})").is_err());
    }

    #[tokio::test]
    async fn fetch_roundtrip_against_a_local_profile_server() {
        use axum::extract::State;
        use axum::http::Uri;
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Router;
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Option<String>>>;
        let seen: Seen = Arc::new(Mutex::new(None));
        let token = "2WPV17982783564yVeQxyf5".to_string();
        let reply_token = token.clone();
        let app = Router::new()
            .route(
                "/web3_8/profile.json",
                get(|State(seen): State<Seen>, uri: Uri| async move {
                    let query = uri.query().unwrap_or_default().to_string();
                    *seen.lock().unwrap() = Some(query.clone());
                    let (raw, h) = query.rsplit_once("&h=").unwrap();
                    // Server-side signature check: h covers "?" + query without &h.
                    assert_eq!(murmur3_x64_128_hex(format!("?{raw}").as_bytes()), h);
                    assert!(raw.contains("app_name=nio_h5_login"));
                    assert!(raw.contains("partner=nio"));
                    assert!(raw.contains("_callback=_"));
                    let body =
                        json!({"code":"000","result":{"tokenId":reply_token,"xxid":"x"},"desc":""});
                    (
                        [("content-type", "text/javascript")],
                        format!("_cb({body})"),
                    )
                        .into_response()
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let blackbox = fetch_blackbox_at(&http, &format!("http://{addr}/web3_8/profile.json"))
            .await
            .unwrap();
        assert_eq!(blackbox.len(), 26);
        assert_eq!(unsalt(&blackbox), token);
        assert!(seen.lock().unwrap().is_some());
    }
}
