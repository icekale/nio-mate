use crate::crypto::random_bytes;
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const DASH_AUTH_MESSAGE: &str = "nio-mate-web-auth-v1";
pub const DASH_AUTH_COOKIE: &str = "dash_auth";
pub const DASH_VIEW_COOKIE: &str = "dash_view";

/// `HMAC-SHA256(key = webPassword, message = "nio-mate-web-auth-v1")` as lowercase hex.
pub fn dash_auth_token(web_password: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(web_password.as_bytes()).expect("hmac accepts any key");
    mac.update(DASH_AUTH_MESSAGE.as_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn dash_auth_set_cookie(token: &str) -> String {
    format!("{DASH_AUTH_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000")
}

pub fn dash_view_set_cookie(owner: &str) -> String {
    format!("{DASH_VIEW_COOKIE}={owner}; HttpOnly; SameSite=Strict; Path=/; Max-Age=300")
}

/// `randomBytes(32).toString('hex')`
pub fn new_dash_view_owner() -> String {
    let bytes = random_bytes::<32>();
    let mut out = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn cookie_segments(header: &str) -> impl Iterator<Item = &str> {
    header
        .split(';')
        .map(|part| part.trim_start_matches([' ', '\t']))
        .filter(|part| !part.is_empty())
}

/// Mirrors server.ts: split on `/;\s*/`, find the first segment with the given prefix.
fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("{name}=");
    cookie_segments(header)
        .find(|part| part.starts_with(&prefix))
        .map(|part| &part[prefix.len()..])
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn verify_dash_auth(cookie_header: Option<&str>, web_password: &str) -> bool {
    if web_password.trim().is_empty() {
        return true;
    }
    let Some(provided) = cookie_header.and_then(|h| cookie_value(h, DASH_AUTH_COOKIE)) else {
        return false;
    };
    let expected = dash_auth_token(web_password);
    constant_time_eq(provided.as_bytes(), expected.as_bytes())
}

/// `mayView(req)`: owner must exist and the cookie header must contain the exact full segment.
pub fn may_view(cookie_header: Option<&str>, owner: Option<&str>) -> bool {
    let Some(owner) = owner.filter(|o| !o.is_empty()) else {
        return false;
    };
    let Some(header) = cookie_header else {
        return false;
    };
    let exact = format!("{DASH_VIEW_COOKIE}={owner}");
    cookie_segments(header).any(|part| part == exact)
}

pub fn is_valid_dash_view_owner(owner: &str) -> bool {
    owner.len() == 64
        && owner
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
