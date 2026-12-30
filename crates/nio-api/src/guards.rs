use nio_auth::{dash_auth_token, verify_dash_auth};
use std::collections::HashMap;
use std::net::IpAddr;

pub const PORT: u16 = 17861;
pub const AUTH_FAILURE_LIMIT: u32 = 10;
pub const AUTH_FAILURE_LIMIT_ALL_VISITORS: u32 = 100;
pub const AUTH_FAILURE_WINDOW_MS: i64 = 10 * 60_000;

pub fn same_origin(host: Option<&str>, origin: Option<&str>) -> bool {
    let Some(host) = host.filter(|h| !h.is_empty()) else {
        return false;
    };
    match origin {
        None => true,
        Some(origin) => origin == format!("http://{host}") || origin == format!("https://{host}"),
    }
}

/// Mirrors `localRequest(req)` from `apps/session/server.ts`.
pub fn local_request(
    host: Option<&str>,
    origin: Option<&str>,
    method: &str,
    url: &str,
    sec_fetch_mode: Option<&str>,
    sec_fetch_site: Option<&str>,
    auth_required: bool,
) -> bool {
    local_request_for_port(
        host,
        origin,
        method,
        url,
        sec_fetch_mode,
        sec_fetch_site,
        auth_required,
        PORT,
    )
}

/// Same guard as [`local_request`], allowing the desktop daemon to bind a different loopback port.
#[allow(clippy::too_many_arguments)]
pub fn local_request_for_port(
    host: Option<&str>,
    origin: Option<&str>,
    method: &str,
    url: &str,
    sec_fetch_mode: Option<&str>,
    sec_fetch_site: Option<&str>,
    auth_required: bool,
    port: u16,
) -> bool {
    if !auth_required {
        let expected = format!("127.0.0.1:{port}");
        let expected_localhost = format!("localhost:{port}");
        let host = host.unwrap_or("");
        if host != expected && host != expected_localhost {
            return false;
        }
        if let Some(origin) = origin {
            if origin != format!("http://{host}") {
                return false;
            }
        }
    } else {
        if host.unwrap_or("").is_empty() || !same_origin(host, origin) {
            return false;
        }
    }
    if method == "GET" && url == "/" && sec_fetch_mode == Some("navigate") {
        return true;
    }
    matches!(
        sec_fetch_site,
        None | Some("") | Some("none") | Some("same-origin")
    )
}

pub fn password_matches(input: &str, expected: &str) -> bool {
    let a = input.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn may_access(cookie_header: Option<&str>, web_password: &str) -> bool {
    if web_password.trim().is_empty() {
        return true;
    }
    verify_dash_auth(cookie_header, web_password)
}

pub fn cookie_header_value<'a>(cookie_header: Option<&'a str>, name: &str) -> Option<&'a str> {
    let prefix = format!("{name}=");
    cookie_header?
        .split(';')
        .map(|part| part.trim_start_matches([' ', '\t']))
        .find_map(|part| part.strip_prefix(&prefix))
}

#[derive(Debug, Default)]
pub struct AuthFailures {
    entries: HashMap<String, (u32, i64)>,
}

/// Who is signing in: the address that connected and, behind Cloudflare Tunnel, the visitor it
/// names. Otherwise one stranger's guesses would lock out everybody else on the tunnel.
pub fn login_client(address: &str, visitor: Option<&str>) -> String {
    match visitor.and_then(|visitor| visitor.trim().parse().ok()) {
        Some(IpAddr::V4(visitor)) => format!("{address} {visitor}"),
        // One household has a whole /64 of these to choose from.
        Some(IpAddr::V6(visitor)) => format!("{address} {:x?}", &visitor.segments()[..4]),
        None => address.to_string(),
    }
}

/// Anyone could name a new visitor with every guess, so together they have a limit as well.
fn all_visitors(client: &str) -> Option<String> {
    client
        .split_once(' ')
        .map(|(address, _)| format!("{address} *"))
}

impl AuthFailures {
    pub fn retry_after(&self, client: &str, now: i64) -> Option<u64> {
        let wait = |key: &str, limit: u32| {
            let (count, reset_at) = self.entries.get(key)?;
            (*reset_at > now && *count >= limit).then(|| ((*reset_at - now) as u64).div_ceil(1000))
        };
        wait(client, AUTH_FAILURE_LIMIT)
            .or_else(|| wait(&all_visitors(client)?, AUTH_FAILURE_LIMIT_ALL_VISITORS))
    }

    /// Counted before the password is checked, or many guesses sent at once would all pass.
    pub fn record_attempt(&mut self, client: &str, now: i64) {
        self.entries.retain(|_, (_, reset_at)| *reset_at > now);
        for key in [Some(client.to_string()), all_visitors(client)] {
            let Some(key) = key else { continue };
            let entry = self
                .entries
                .entry(key)
                .or_insert((0, now + AUTH_FAILURE_WINDOW_MS));
            entry.0 += 1;
        }
    }

    /// A visitor got in: that was no guess, but earlier ones may have been for another password.
    pub fn forgive_one(&mut self, client: &str) {
        for key in [Some(client.to_string()), all_visitors(client)] {
            if let Some((count, _)) = key.and_then(|key| self.entries.get_mut(&key)) {
                *count = count.saturating_sub(1);
            }
        }
    }

    pub fn clear(&mut self, client: &str) {
        self.forgive_one(client);
        self.entries.remove(client);
    }
}

pub fn login_page(error: &str) -> String {
    let error_html = if error.is_empty() {
        String::new()
    } else {
        format!("<p class=\"err\" role=\"alert\">{error}</p>")
    };
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>登录 · NIO Mate</title><link rel=\"icon\" href=\"/icon.svg\" type=\"image/svg+xml\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\n<style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#f5f6f8;color:#151929;font:14px -apple-system,BlinkMacSystemFont,\"PingFang SC\",sans-serif}}form{{width:min(340px,calc(100% - 32px));background:#fff;border:1px solid rgba(13,25,42,.11);border-radius:14px;padding:24px;box-shadow:0 8px 24px rgba(13,25,42,.08)}}h1{{margin:0 0 8px;font-size:18px}}p{{margin:0 0 16px;color:#5a6171;line-height:1.5}}input{{width:100%;box-sizing:border-box;height:38px;padding:0 10px;border:1px solid rgba(13,25,42,.2);border-radius:8px;font:inherit}}button{{margin-top:12px;width:100%;height:38px;border:0;border-radius:8px;background:#00676e;color:#fff;font:inherit;font-weight:600;cursor:pointer}}.err{{color:#b91c1c;margin:10px 0 0}}.hint{{font-size:12px;margin-top:14px}}</style></head>\n<body><form method=\"post\" action=\"/auth/login\"><h1>NIO Mate</h1><p>此看板已启用访问保护，请输入访问密码。</p>\n<label for=\"password\">访问密码</label><input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" autofocus required>\n<button type=\"submit\">进入看板</button>{error_html}<p class=\"hint\">管理员的密码是部署时设置的 NIO_WEB_PASSWORD，访客的密码请向管理员要。</p></form></body></html>"
    )
}

pub fn login_csp() -> &'static str {
    "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
}

pub fn page_csp(host_header: &str) -> String {
    format!(
        "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://*.is.autonavi.com https://*.126.net https://*.163.com; script-src 'self' https://*.126.net https://*.163.com; frame-src 'self' https://*.126.net https://*.163.com; connect-src 'self' ws://{host_header} wss://{host_header} https://*.126.net https://*.163.com"
    )
}

/// The menu-bar panel plays NIO Radio, and its desktop widget shows the covers.
pub fn tray_csp() -> &'static str {
    "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https://*.nio.com; media-src https://*.nio.com; connect-src 'self' https://gateway-front-external.nio.com"
}

pub fn module_csp() -> &'static str {
    "default-src 'self'; base-uri 'none'; frame-ancestors 'self'; form-action 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://*.is.autonavi.com; connect-src 'self'"
}

pub fn auth_cookie_header(web_password: &str) -> String {
    nio_auth::dash_auth_set_cookie(&dash_auth_token(web_password))
}
