use crate::crypto::random_bytes;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The Node version saved browser cookie expiry times as they came, with fractions of a millisecond.
pub(crate) fn whole_ms<'de, D: Deserializer<'de>>(input: D) -> Result<i64, D::Error> {
    Ok(f64::deserialize(input)? as i64)
}

pub(crate) fn optional_whole_ms<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<i64>, D::Error> {
    Ok(Option::<f64>::deserialize(input)?.map(|ms| ms as i64))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NioCar {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// NIO's picture of this very car, in its own color and wheels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl NioCar {
    /// Where the pages load the car's picture; a new picture gets a new address.
    pub fn image_path(&self, profile: &str) -> Option<String> {
        let version = image_version(self.image.as_deref()?);
        let key = vehicle_key(profile, &self.id);
        Some(format!("/api/car-images/{key}?v={version}"))
    }
}

pub fn image_version(source: &str) -> String {
    sha256_hex(source)[..12].to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WebLogin {
    pub token: String,
    #[serde(default, deserialize_with = "optional_whole_ms")]
    pub expires_at: Option<i64>,
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<u8>,
}

/// Which car brand's account this is. NIO is the default for logins saved before ONVO support.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Brand {
    #[default]
    Nio,
    Onvo,
    Firefly,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedLogin {
    #[serde(default)]
    pub brand: Brand,
    pub token: String,
    #[serde(default, deserialize_with = "optional_whole_ms")]
    pub expires_at: Option<i64>,
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<u8>,
    pub device_id: String,
    pub profile: String,
    pub cars: Vec<NioCar>,
    pub vehicle_id: Option<String>,
    #[serde(default, deserialize_with = "optional_whole_ms")]
    pub last_renewed_at: Option<i64>,
}

impl SavedLogin {
    /// Tells the saved logins apart. One person has the same user id with every brand, so the brand
    /// is part of it.
    pub fn account_key(&self) -> String {
        sha256_hex(&format!("account:{}:{}", self.brand.as_str(), self.profile))[..24].to_string()
    }
}

impl Brand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nio => "nio",
            Self::Onvo => "onvo",
            Self::Firefly => "firefly",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nio => "蔚来",
            Self::Onvo => "乐道",
            Self::Firefly => "萤火虫",
        }
    }

    /// As in `NIO_BRAND` and on the login page.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "nio" | "蔚来" => Some(Self::Nio),
            "onvo" | "alps" | "乐道" => Some(Self::Onvo),
            "firefly" | "fy" | "萤火虫" => Some(Self::Firefly),
            _ => None,
        }
    }
}

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// `login.userId ? sha256(userId).hex.slice(0, 24) : randomUUID()`
pub fn derive_profile(user_id: &str) -> String {
    if user_id.is_empty() {
        random_uuid()
    } else {
        sha256_hex(user_id)[..24].to_string()
    }
}

/// Whether [`derive_profile`] made this. Without a login the token in the settings reads under other
/// names, which belong to no account.
pub fn is_account_profile(profile: &str) -> bool {
    let hex = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
    match profile.len() {
        24 => hex(profile),
        36 => profile.split('-').count() == 5 && hex(&profile.replace('-', "")),
        _ => false,
    }
}

pub fn vehicle_key(profile: &str, vehicle_id: &str) -> String {
    sha256_hex(&format!("{profile}:{vehicle_id}"))[..24].to_string()
}

pub fn random_uuid() -> String {
    let mut bytes = random_bytes::<16>();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// `crypto.randomUUID().replaceAll('-', '')`
pub fn random_device_id() -> String {
    random_uuid().replace('-', "")
}

/// Mirrors JS `decodeURIComponent`: malformed escapes fail; all valid escapes decode.
pub fn decode_uri_component(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        if i + 2 >= bytes.len() {
            return None;
        }
        let hi = hex_val(bytes[i + 1])?;
        let lo = hex_val(bytes[i + 2])?;
        out.push(hi << 4 | lo);
        i += 3;
    }
    String::from_utf8(out).ok()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn js_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Value::Array(a) => {
            if a.is_empty() {
                0.0
            } else if a.len() == 1 {
                js_number(&a[0])
            } else {
                f64::NAN
            }
        }
        Value::Object(_) => f64::NAN,
    }
}

/// JS `epochMs`: finite and > 0; values below 1e11 are seconds.
fn epoch_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    let n = js_number(value);
    if !n.is_finite() || n <= 0.0 {
        return None;
    }
    let ms = if n < 1e11 { n * 1000.0 } else { n };
    Some(ms as i64)
}

fn coalesce<'a>(map: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    for key in keys {
        if let Some(value) = map.get(*key) {
            if !value.is_null() {
                return Some(value);
            }
        }
    }
    None
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| match v {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn valid_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    let mut body_len = bytes.len();
    let mut padding = 0;
    while body_len > 0 && bytes[body_len - 1] == b'=' && padding < 3 {
        body_len -= 1;
        padding += 1;
    }
    if padding > 2 || !(16..=8192).contains(&body_len) {
        return false;
    }
    bytes[..body_len]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'~' | b'+' | b'/' | b'-'))
}

fn decode_jwt_payload(part: &str) -> Option<Value> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let trimmed = part.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(trimmed).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Parse the `nio-account-info` cookie value written by nio.cn.
pub fn parse_web_login(value: &str, cookie_expiry: Option<f64>) -> Option<WebLogin> {
    let decoded = decode_uri_component(value)?;
    let parsed: Value = serde_json::from_str(&decoded).ok()?;
    let info = parsed.as_object()?;

    let token = coalesce(info, &["access_token", "accessToken", "token"])?;
    let token = token.as_str()?;
    if !valid_token(token) {
        return None;
    }

    let mut expires_at = epoch_ms(coalesce(info, &["expires_at", "expire_time", "expiresAt"]));
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() == 3 {
        if let Some(payload) = decode_jwt_payload(parts[1]) {
            if let Some(exp) = payload.as_object().and_then(|o| o.get("exp")) {
                if let Some(ms) = epoch_ms(Some(exp)) {
                    expires_at = Some(ms);
                }
            }
        }
    }
    let end = cookie_expiry.and_then(|n| {
        if !n.is_finite() || n <= 0.0 {
            return None;
        }
        Some((if n < 1e11 { n * 1000.0 } else { n }) as i64)
    });
    if let Some(end) = end {
        if expires_at.is_none_or(|current| end < current) {
            expires_at = Some(end);
        }
    }

    let user_id = js_string(coalesce(info, &["user_id", "userId", "account_id"]));
    Some(WebLogin {
        token: token.to_string(),
        expires_at,
        user_id,
        partition: None,
    })
}

/// Mirrors `NioSession.connect` merge behavior with an injected device id and profile.
pub fn connect_login(
    current: Option<&SavedLogin>,
    login: &WebLogin,
    device_id: String,
    profile: String,
) -> SavedLogin {
    let same = if !login.user_id.is_empty() {
        current.is_some_and(|c| c.user_id == login.user_id)
    } else {
        current.is_some_and(|c| c.token == login.token)
    };
    let prior = if same { current } else { None };
    SavedLogin {
        token: login.token.clone(),
        expires_at: login.expires_at,
        user_id: login.user_id.clone(),
        partition: login.partition,
        device_id,
        profile,
        cars: prior.map(|c| c.cars.clone()).unwrap_or_default(),
        vehicle_id: prior.and_then(|c| c.vehicle_id.clone()),
        brand: prior.map(|c| c.brand).unwrap_or_default(),
        last_renewed_at: prior.and_then(|c| c.last_renewed_at),
    }
}
