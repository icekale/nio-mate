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

/// An address of a home network, or of this machine.
pub fn home_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
    }
}

/// Whether this `Host` is how somebody at home names the server: such an address, or a name that
/// only the home network knows. A page elsewhere cannot make a browser send one of these.
pub fn home_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    if let Ok(ip) = name.parse() {
        return home_address(ip);
    }
    let ends = [".local", ".lan", ".home.arpa"];
    !name.is_empty() && (!name.contains('.') || ends.iter().any(|end| name.ends_with(end)))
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

/// The pages of somebody who is not signed in. They load nothing but the icon.
fn gate_page(title: &str, content: &str) -> String {
    const STYLE: &str = r#"body{margin:0;min-height:100vh;display:grid;place-items:center;background:#f5f6f8;color:#151929;font:14px -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif}form{box-sizing:border-box;width:min(390px,calc(100% - 32px));margin:16px 0;background:#fff;border:1px solid rgba(13,25,42,.11);border-radius:14px;padding:24px;box-shadow:0 8px 24px rgba(13,25,42,.08)}h1{margin:0 0 8px;font-size:18px}p{margin:0 0 16px;color:#5a6171;line-height:1.5}input{width:100%;box-sizing:border-box;height:38px;padding:0 10px;border:1px solid rgba(13,25,42,.2);border-radius:8px;font:inherit}button{margin-top:12px;width:100%;height:38px;border:0;border-radius:8px;background:#00676e;color:#fff;font:inherit;font-weight:600;cursor:pointer}.err{color:#b91c1c;margin:10px 0 0}.hint{font-size:12px;margin-top:14px}label{display:block;margin:12px 0 6px}ul{margin:0;padding-left:20px;color:#5a6171;line-height:1.6}li{margin-top:6px;overflow-wrap:anywhere}a{color:#00676e}.warn{padding:10px 12px;border-radius:8px;background:#fdeceb;color:#b91c1c}.later{display:block;margin-top:14px;text-align:center;font-size:13px}"#;
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title} · NIO Mate</title><link rel=\"icon\" href=\"/icon.svg\" type=\"image/svg+xml\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\n<style>{STYLE}</style></head>\n<body>{content}</body></html>"
    )
}

fn problem(error: &str) -> String {
    match error {
        "" => String::new(),
        error => format!("<p class=\"err\" role=\"alert\">{error}</p>"),
    }
}

pub fn login_page(error: &str) -> String {
    let error = problem(error);
    let form = format!(
        r#"<form method="post" action="/auth/login"><h1>NIO Mate</h1><p>请输入访问密码。用谁的密码进来，就按谁的权限显示。</p>
<label for="password">访问密码</label><input id="password" name="password" type="password" autocomplete="current-password" autofocus required>
<button type="submit">进入看板</button>{error}<p class="hint">家庭成员的密码请向管理员要。管理员忘了密码，把 NIO_WEB_PASSWORD 设成一个新的密码，再重新创建容器，就会改成它。</p></form>"#
    );
    gate_page("登录", &form)
}

/// Creates the owner's account. `mounted` is false when the records would go with the container,
/// `optional` where the pages can be used without an account.
pub fn create_page(error: &str, name: &str, mounted: bool, optional: bool) -> String {
    let error = problem(error);
    let name = name.replace('&', "&amp;").replace('<', "&lt;");
    let name = name.replace('>', "&gt;").replace('"', "&quot;");
    let warning = match mounted {
        true => "",
        false => {
            r#"<p class="warn">容器没有挂载 /data，更新或删除容器时，账户和记录都会丢失。请先<a href="https://github.com/icekale/nio-mate#把记录存到容器外" target="_blank" rel="noopener">按说明设置</a>，再创建。</p>"#
        }
    };
    let later = match optional {
        true => r#"<a class="later" href="/auth/later">先跳过，只在这台机器上用</a>"#,
        false => "",
    };
    let form = format!(
        r#"<form method="post" action="/auth/create"><h1>创建账户</h1><p>这是你自己的账户，只存在这台设备上。创建后再登录蔚来、乐道或萤火虫账号，从那里读取数据。</p>{warning}
<label for="name">名字</label><input id="name" name="name" value="{name}" maxlength="20" autocomplete="nickname" autofocus required>
<label for="password">密码（至少 8 位）</label><input id="password" name="password" type="password" minlength="8" autocomplete="new-password" required>
<label for="again">再输入一次</label><input id="again" name="again" type="password" minlength="8" autocomplete="new-password" required>
<button type="submit">创建账户</button>{error}{later}<p class="hint">登录时只问密码。手机和 Mac 应用连接时填的「访问密码」也是它。</p><p class="hint">以前用过，现在却看到这一页？多半是容器没有挂载原来的数据目录，请先检查，不要创建。</p></form>"#
    );
    gate_page("创建账户", &form)
}

/// For devices that cannot create the account.
pub fn no_account_page(recorded: bool) -> String {
    let (why, how) = match recorded {
        true => (
            "里面已经有记录，所以不能从其他设备创建，以免被别人占用。",
            "在部署的机器上打开 http://localhost:17861，那里照常能用，也可以创建账户",
        ),
        false => (
            "从这个地址不能创建，以免被别人占用。",
            "改用局域网地址打开，例如 http://192.168.1.10:17861，然后创建账户",
        ),
    };
    let text = format!(
        "<form><h1>还没有创建账户</h1><p>{why}下面两种办法选一种：</p><ul><li>{how}。</li><li>给容器设置环境变量 NIO_WEB_PASSWORD，再重新创建容器，它就是你的密码。</li></ul><p class=\"hint\">已有的记录不受影响。</p></form>"
    );
    gate_page("还没有创建账户", &text)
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
