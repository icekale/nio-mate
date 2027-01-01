use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};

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

/// Whether a proxy handed this request on; then the address that connected says nothing.
/// One that adds nothing cannot be told from somebody at this machine.
pub fn proxied<'a>(mut headers: impl Iterator<Item = &'a str>) -> bool {
    headers.any(|name| {
        name.starts_with("x-forwarded-")
            || matches!(name, "forwarded" | "via" | "x-real-ip" | "cf-connecting-ip")
    })
}

/// Whether a connection can come from the computer this runs on. Anyone can send `Host: localhost`,
/// so that alone does not tell. In a container such a connection comes from the gateway of its
/// network, or from its own address.
pub fn from_this_machine(address: IpAddr) -> bool {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let address = address.to_canonical();
    let gateway = || {
        let (routes, v6) = (read("/proc/net/route"), read("/proc/net/ipv6_route"));
        gateway_behind(address, &routes, &v6).is_some_and(|interface| {
            let about = |file: &str| read(&format!("/sys/class/net/{interface}/{file}"));
            is_linked(&about("ifindex"), &about("iflink"))
        })
    };
    address.is_loopback()
        || is_own(address)
        || gateway()
        || hides_addresses(&read("/proc/sys/kernel/osrelease"))
}

/// What is sent to an address of this machine also leaves from it. Nothing is sent here.
fn is_own(address: IpAddr) -> bool {
    let any: IpAddr = match address {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let from = UdpSocket::bind((any, 0)).and_then(|socket| {
        socket.connect((address, 9))?;
        socket.local_addr()
    });
    from.is_ok_and(|from| from.ip() == address)
}

/// The network interface with this gateway, from the two lists of routes of Linux.
pub fn gateway_behind(address: IpAddr, routes: &str, routes_v6: &str) -> Option<String> {
    let field = |line: &str, n: usize| line.split_whitespace().nth(n).map(str::to_string);
    match address {
        _ if address.is_unspecified() => None,
        // In the order of the processor.
        IpAddr::V4(address) => routes.lines().find_map(|line| {
            let gateway = u32::from_str_radix(&field(line, 2)?, 16).ok()?;
            (gateway.to_ne_bytes() == address.octets()).then(|| field(line, 0))?
        }),
        IpAddr::V6(address) => routes_v6.lines().find_map(|line| {
            let gateway = format!("{:032x}", u128::from(address));
            (field(line, 4)? == gateway).then(|| field(line, 9))?
        }),
    }
}

/// Whether this network interface is one end of a link to somewhere else, as in a container. With
/// the network of the computer itself the gateway is the router at home.
pub fn is_linked(index: &str, link: &str) -> bool {
    !index.trim().is_empty() && index.trim() != link.trim()
}

/// Docker Desktop gives every connection an address of its own, whoever it is from, and not always
/// the same one. Nothing can be told apart there.
pub fn hides_addresses(kernel: &str) -> bool {
    let kernel = kernel.to_lowercase();
    kernel.contains("linuxkit") || kernel.contains("microsoft")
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

/// The only files that somebody who is not signed in gets.
pub fn gate_file(path: &str) -> bool {
    matches!(
        path,
        "/icon.svg" | "/apple-touch-icon.png" | "/manifest.webmanifest" | "/road.svg"
    )
}

/// The pages of somebody who is not signed in. They have the picture of the page that connects an
/// account (`apps/web/style.css`) and load nothing but [`gate_file`]. With `lock` the picture fills
/// the page and the content is in its sky, otherwise it is next to the picture.
fn gate_page(title: &str, lock: bool, content: &str, english: bool) -> String {
    const STYLE: &str = r#"
:root{color-scheme:light;--page:#fff;--text:#151929;--soft:#5a6171;--line:#d9dee5;--field:#fff;--action:#00676e;--press:#00545a;--link:#005e69;--bad:#c53534;--bad-soft:#fdeceb}
@media(prefers-color-scheme:dark){:root{color-scheme:dark;--page:#14171d;--text:#eef0f4;--soft:#a9b0bd;--line:#343a45;--field:#1c2027;--action:#007a82;--press:#00868f;--link:#6fd3d6;--bad:#ff9b98;--bad-soft:#3d2224}}
*{box-sizing:border-box}
body{position:relative;margin:0;min-height:100vh;min-height:100svh;display:grid;grid-template-columns:1fr clamp(440px,36vw,600px);background:var(--page);color:var(--text);font:15px/1.6 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,"PingFang SC","Microsoft YaHei",sans-serif;-webkit-font-smoothing:antialiased}
.scene{position:relative;background:#14213d}
.scene img{position:absolute;width:100%;height:100%;object-fit:cover;object-position:50% 100%}
.brand{position:absolute;top:40px;left:48px;display:flex;align-items:center;gap:14px;color:#fff;font-size:20px;font-weight:500}
.brand svg{width:31px}
form{width:min(340px,100% - 48px);margin:auto;padding:40px 0}
h1{margin:0 0 12px;font-size:26px;font-weight:600;line-height:1.4}
p{margin:0 0 16px;color:var(--soft)}
label{display:block;margin:16px 0 6px;font-size:14px}
input{width:100%;height:48px;padding:0 15px;border:1px solid var(--line);border-radius:10px;background:var(--field);color:inherit;font:inherit}
input:focus{outline:0;border-color:var(--action);box-shadow:0 0 0 1px var(--action)}
button{width:100%;min-height:48px;margin-top:20px;border:0;border-radius:10px;background:var(--action);color:#fff;font:inherit;font-weight:500;cursor:pointer}
button:hover,button:active{background:var(--press)}
button:focus-visible,a:focus-visible,summary:focus-visible{outline:2px solid var(--link);outline-offset:4px}
a{color:var(--link)}
ul{margin:0 0 16px;padding-left:20px;color:var(--soft)}
li{margin-top:8px;overflow-wrap:anywhere}
.err{margin:12px 0 0;color:var(--bad)}
.warn{padding:12px 15px;border-radius:10px;background:var(--bad-soft);color:var(--bad)}
.hint{margin:16px 0 0;font-size:13px}
.later{display:block;margin-top:16px;font-size:14px;text-align:center}
.lock{--link:#fff;--bad:#fff;display:block;padding-top:max(24px,47svh - 7.6em);background:#14213d;color:#fff;font-size:clamp(16px,1.6svh,22px)}
.lock .scene{position:fixed;inset:0;height:max(100%,760px);overflow:hidden;background:linear-gradient(#0c1528,#14213d 34%)}
.lock .scene img{top:33.4%;left:50%;width:max(100%,289svh,2197px);height:auto;transform:translateX(-50%)}
.lock .brand{position:relative;top:0;left:0;flex-direction:column;width:fit-content;margin:0 auto;gap:.4em;font-size:1.3em;line-height:1.4}
.lock .brand svg{width:3em}
.lock form{position:relative;width:min(24em,100% - 48px);margin:0 auto;padding:1.9em 0 40px;text-align:center}
.row{display:flex;padding:.34em;border-radius:.85em;background:#fff}
.row:focus-within{box-shadow:0 0 0 4px #ffffff47}
.row.bad{box-shadow:0 0 0 4px #ff6f61}
.row input{flex:1;min-width:0;height:3em;padding:0 .9em;border:0;box-shadow:none;background:none;color:#14213d;font-size:max(16px,1em);color-scheme:light}
.row input::placeholder{color:#5a6171;opacity:1}
.row button{width:auto;min-height:0;margin:0;padding:0 1.4em;border-radius:.6em;background:#ffad33;color:#14213d;font-weight:600}
.row button:hover,.row button:active{background:#ffbe5c}
.line{display:flex;flex-wrap:wrap;justify-content:center;align-items:baseline;gap:0 1em;margin-top:.8em;font-size:.94em}
.line .err{margin:0;font-weight:600}
details[open]{flex-basis:100%}
summary{width:fit-content;min-height:32px;margin:0 auto;padding:4px;list-style:none;text-decoration:underline;text-decoration-color:#ffffff73;text-underline-offset:4px;cursor:pointer}
summary::-webkit-details-marker{display:none}
details div{margin-top:4px;padding:12px 16px;border-radius:12px;background:#0d1730e6;text-align:left}
details p{margin:0;color:#dfe5f1;overflow-wrap:anywhere}
details p+p{margin-top:6px}
@media(min-width:1800px) and (min-height:1100px){
body{grid-template-columns:1fr 720px}
body:not(.lock) :is(.brand,form){zoom:1.25}
}
@media(max-width:760px){
body{grid-template-columns:1fr;grid-template-rows:clamp(120px,24svh,220px) 1fr}
.brand{top:24px;left:24px;gap:10px;font-size:17px}
.brand svg{width:26px}
form{margin:0 auto;padding:26px 0 24px}
h1{margin-bottom:8px;font-size:22px}
label{margin-top:14px}
.lock .scene img{transform:translateX(-50.8%)}
}"#;
    const LOGO: &str = r##"<svg viewBox="9 13 47 42" aria-hidden="true"><path d="M14 49V18L32 37L50 18V32" fill="none" stroke="currentColor" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="50" cy="48.5" r="5.6" fill="#ffad33"/></svg>"##;
    let look = if lock { " class=\"lock\"" } else { "" };
    // What browsers on phones paint above the page: the top of the sky.
    let sky = if lock { "#0c1528" } else { "#14213d" };
    let lang = if english { "en" } else { "zh-CN" };
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"theme-color\" content=\"{sky}\"><title>{title} · NIO Mate</title><link rel=\"icon\" href=\"/icon.svg\" type=\"image/svg+xml\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\"><link rel=\"manifest\" href=\"/manifest.webmanifest\"><meta name=\"apple-mobile-web-app-capable\" content=\"yes\"><meta name=\"apple-mobile-web-app-title\" content=\"NIO Mate\">\n<style>{STYLE}</style></head>\n<body{look}><div class=\"scene\"><img src=\"/road.svg\" alt=\"\"></div><div class=\"brand\">{LOGO}NIO Mate</div>\n{content}</body></html>"
    )
}

fn problem(error: &str) -> String {
    match error {
        "" => String::new(),
        error => format!("<p class=\"err\" role=\"alert\">{error}</p>"),
    }
}

/// What the page has chosen, which it keeps in a cookie for these pages; otherwise the browser's first
/// language. A program that names none gets Chinese.
pub fn speaks_english(chosen: Option<&str>, accepted: Option<&str>) -> bool {
    match chosen {
        Some("zh") => false,
        Some("en") => true,
        _ => {
            let first = accepted.unwrap_or("").split(',').next().unwrap_or("");
            let first = first.trim().to_ascii_lowercase();
            !first.is_empty() && first != "*" && !first.starts_with("zh")
        }
    }
}

pub fn login_page(error: &str, english: bool) -> String {
    let row = if error.is_empty() { "row" } else { "row bad" };
    let error = problem(error);
    if english {
        let form = format!(
            r#"<form method="post" action="/auth/login"><div class="{row}"><input id="password" name="password" type="password" placeholder="Access password" aria-label="Access password" autocomplete="current-password" autofocus required><button type="submit">Open</button></div>
<div class="line">{error}<details><summary>Forgot the password</summary><div><p>Household members: ask the administrator for a new one.</p><p>Administrator: set the environment variable NIO_WEB_PASSWORD of the container to a new password and create the container again. Records are not affected.</p></div></details></div></form>"#
        );
        return gate_page("Sign in", true, &form, true);
    }
    let form = format!(
        r#"<form method="post" action="/auth/login"><div class="{row}"><input id="password" name="password" type="password" placeholder="访问密码" aria-label="访问密码" autocomplete="current-password" autofocus required><button type="submit">进入</button></div>
<div class="line">{error}<details><summary>忘了密码</summary><div><p>家庭成员：请管理员重设。</p><p>管理员：把容器的环境变量 NIO_WEB_PASSWORD 换成新密码，再重新创建容器。记录不受影响。</p></div></details></div></form>"#
    );
    gate_page("登录", true, &form, false)
}

/// Creates the owner's account. `mounted` is false when the records would go with the container,
/// `optional` where the pages can be used without an account.
pub fn create_page(
    error: &str,
    name: &str,
    mounted: bool,
    optional: bool,
    english: bool,
) -> String {
    let error = problem(error);
    let name = name.replace('&', "&amp;").replace('<', "&lt;");
    let name = name.replace('>', "&gt;").replace('"', "&quot;");
    if english {
        let warning = match mounted {
            true => "",
            false => {
                r#"<p class="warn">The container has no /data volume, so the account and all records are lost when it is updated or deleted. Please <a href="https://github.com/icekale/nio-mate/blob/main/README.en.md#keep-records-outside-the-container" target="_blank" rel="noopener">set it up as described</a> before creating the account.</p>"#
            }
        };
        let later = match optional {
            true => {
                r#"<a class="later" href="/auth/later">Skip for now and only use it on this machine</a>"#
            }
            false => "",
        };
        let form = format!(
            r#"<form method="post" action="/auth/create"><h1>Create your account</h1><p>This is your own account and only exists on this device. Afterwards, sign in to your NIO, ONVO or Firefly account to read your data from there.</p>{warning}
<label for="name">Name</label><input id="name" name="name" value="{name}" maxlength="20" autocomplete="nickname" autofocus required>
<label for="password">Password (at least 8 characters)</label><input id="password" name="password" type="password" minlength="8" autocomplete="new-password" required>
<label for="again">Repeat the password</label><input id="again" name="again" type="password" minlength="8" autocomplete="new-password" required>
<button type="submit">Create account</button>{error}{later}<p class="hint">Signing in only asks for the password. It is also the "access password" for connecting the phone and Mac apps.</p><p class="hint">Used NIO Mate before and now see this page? The container probably does not have the original data folder mounted. Check that first instead of creating an account.</p></form>"#
        );
        return gate_page("Create your account", false, &form, true);
    }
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
    gate_page("创建账户", false, &form, false)
}

/// For devices that cannot create the account.
pub fn no_account_page(recorded: bool, english: bool) -> String {
    if english {
        let (why, how) = match recorded {
            true => (
                "There are records here already, so the account can't be created from another device, where somebody else might take it.",
                "Open http://localhost:17861 on the machine it runs on. Everything works there, and you can create the account. If you did that and still see this page, use the second way",
            ),
            false => (
                "The account can't be created from this address, where somebody else might take it.",
                "Open it with an address of your local network, such as http://192.168.1.10:17861, and create the account there",
            ),
        };
        let text = format!(
            "<form><h1>No account yet</h1><p>{why} There are two ways:</p><ul><li>{how}.</li><li>Set the environment variable NIO_WEB_PASSWORD of the container and create the container again. It is then your password.</li></ul><p class=\"hint\">Existing records are not affected.</p></form>"
        );
        return gate_page("No account yet", false, &text, true);
    }
    let (why, how) = match recorded {
        true => (
            "里面已经有记录，所以不能从其他设备创建，以免被别人占用。",
            "在部署的机器上打开 http://localhost:17861，那里照常能用，也可以创建账户。已经这样打开了，还是看到这一页，就用第二种",
        ),
        false => (
            "从这个地址不能创建，以免被别人占用。",
            "改用局域网地址打开，例如 http://192.168.1.10:17861，然后创建账户",
        ),
    };
    let text = format!(
        "<form><h1>还没有创建账户</h1><p>{why}下面两种办法选一种：</p><ul><li>{how}。</li><li>给容器设置环境变量 NIO_WEB_PASSWORD，再重新创建容器，它就是你的密码。</li></ul><p class=\"hint\">已有的记录不受影响。</p></form>"
    );
    gate_page("还没有创建账户", false, &text, false)
}

pub fn login_csp() -> &'static str {
    "default-src 'none'; img-src 'self'; manifest-src 'self'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_before_the_login_speak_the_language_of_the_browser() {
        for (chosen, accepted, english) in [
            (None, None, false),
            (None, Some("zh-CN,zh;q=0.9,en;q=0.8"), false),
            (None, Some("en-US,en;q=0.9"), true),
            (None, Some("de-DE,de;q=0.9,zh;q=0.8"), true),
            (None, Some("*"), false),
            (Some("zh"), Some("en-US"), false),
            (Some("en"), Some("zh-CN"), true),
        ] {
            assert_eq!(speaks_english(chosen, accepted), english, "{accepted:?}");
        }
        let chinese = |text: &str| text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let pages = |english: bool| {
            [
                login_page("", english),
                create_page("", "", false, true, english),
                no_account_page(true, english),
                no_account_page(false, english),
            ]
        };
        for page in pages(true) {
            assert!(!chinese(&page) && page.contains("lang=\"en\""), "{page}");
        }
        for page in pages(false) {
            assert!(chinese(&page) && page.contains("lang=\"zh-CN\""));
        }
    }
}
