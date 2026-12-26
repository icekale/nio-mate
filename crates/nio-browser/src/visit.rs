//! Visits the official website, either to see whether the saved login is still good or to let the
//! user log in on the page itself.

use crate::chromium::find_browser;
use crate::page::{is_nio_host, Page};
use nio_auth::{parse_web_login, SiteLogin};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SITE: &str = "https://www.nio.cn/";
const SCREEN: (u32, u32) = (1080, 760);
/// The login form in the middle of the screen is all that `/screen` shares.
const FORM: (u32, u32) = (544, 600);
const VNC_PORT: u16 = 5900;
const FORM_VISIBLE: &str = "(() => { const e = document.querySelector('#NIOWebLoginSDK .h5-login-wrap'); if (!e) return false; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; })()";
const SIGN_IN: &str = "(() => { const e = document.querySelector('a[class*=\"account-signin\"]'); if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' ? [r.x + r.width / 2, r.y + r.height / 2] : null; })()";

struct Helper(Child);

impl Helper {
    fn start(program: &str, args: &[String]) -> Result<Self, String> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
            .map_err(|err| format!("无法启动 {program}: {err}"))
    }

    /// Waits until `ready`, unless the program ends first.
    fn wait(&mut self, name: &str, ready: impl Fn() -> bool) -> Result<(), String> {
        for _ in 0..100 {
            if ready() {
                return Ok(());
            }
            if let Ok(Some(status)) = self.0.try_wait() {
                return Err(format!("{name} 退出: {status}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(format!("{name} 启动超时"))
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn origin_host(origin: &str) -> Option<String> {
    let url = url::Url::parse(origin).ok()?;
    url.host_str()
        .filter(|host| url.scheme() == "https" && is_nio_host(host))
        .map(str::to_string)
}

/// Puts the saved cookies and local storage back (Playwright's storage state format, which earlier
/// versions saved as well).
fn restore(page: &mut Page, state: &Value) -> Result<(), String> {
    for cookie in list(state, "cookies") {
        let mut cookie = cookie.clone();
        if let Some(fields) = cookie.as_object_mut() {
            fields.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "name"
                        | "value"
                        | "domain"
                        | "path"
                        | "expires"
                        | "httpOnly"
                        | "secure"
                        | "sameSite"
                )
            });
            // -1 marks a cookie that ends with the browser.
            if fields
                .get("expires")
                .and_then(Value::as_f64)
                .is_none_or(|at| at <= 0.0)
            {
                fields.remove("expires");
            }
        }
        // One cookie the browser refuses must not lose the others.
        let _ = page.set_cookie(cookie);
    }
    for saved in list(state, "origins") {
        let origin = saved["origin"].as_str().unwrap_or("");
        let items: Vec<_> = list(saved, "localStorage")
            .map(|item| json!([item["name"], item["value"]]))
            .collect();
        if items.is_empty() || origin_host(origin).is_none() {
            continue;
        }
        let script = format!(
            "for (const [name, value] of {}) localStorage.setItem(name, value); true",
            json!(items)
        );
        page.on_empty_page(origin, &script)?;
    }
    Ok(())
}

/// The website's login cookie together with everything needed to restore it later.
fn read_login(page: &mut Page, prior: &Value) -> Result<Option<SiteLogin>, String> {
    let cookies: Vec<Value> = page
        .cookies()?
        .into_iter()
        .filter(|cookie| {
            let domain = cookie["domain"].as_str().unwrap_or("");
            is_nio_host(domain.trim_start_matches('.')) && cookie.get("partitionKey").is_none()
        })
        .map(|cookie| {
            json!({
                "name": cookie["name"], "value": cookie["value"], "domain": cookie["domain"],
                "path": cookie["path"], "expires": cookie["expires"],
                "httpOnly": cookie["httpOnly"], "secure": cookie["secure"],
                "sameSite": cookie["sameSite"].as_str().unwrap_or("Lax"),
            })
        })
        .collect();
    let login = cookies.iter().find_map(|cookie| {
        let domain = cookie["domain"].as_str()?.trim_start_matches('.');
        if cookie["name"] != "nio-account-info" || !matches!(domain, "nio.cn" | "www.nio.cn") {
            return None;
        }
        parse_web_login(cookie["value"].as_str()?, cookie["expires"].as_f64())
            .filter(|login| login.expires_at.is_none_or(|at| at > now_ms()))
    });
    let Some(login) = login else {
        return Ok(None);
    };
    let stored = page.evaluate("[location.origin, Object.entries(localStorage)]")?;
    let current = stored[0].as_str().unwrap_or("").to_string();
    let mut origins: Vec<Value> = list(prior, "origins")
        .filter(|saved| {
            let origin = saved["origin"].as_str().unwrap_or("");
            origin != current && origin_host(origin).is_some()
        })
        .cloned()
        .collect();
    let items: Vec<Value> = stored[1]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| json!({"name": item[0], "value": item[1]}))
        .collect();
    if !items.is_empty() && origin_host(&current).is_some() {
        origins.push(json!({"origin": current, "localStorage": items}));
    }
    Ok(Some(SiteLogin {
        login,
        state: json!({"cookies": cookies, "origins": origins}),
    }))
}

/// Shares the login form on port 5900 and waits until the user is done with it.
fn log_in(
    page: &mut Page,
    display: &str,
    on_ready: impl FnOnce(),
) -> Result<Option<SiteLogin>, String> {
    let deadline = Instant::now() + Duration::from_secs(24);
    while page.evaluate(FORM_VISIBLE)? != true {
        if Instant::now() > deadline {
            return Err("官网没有打开登录表单".to_string());
        }
        let place = page.wait_for(SIGN_IN, Duration::from_secs(12), "登录入口")?;
        page.run_for(Duration::from_millis(150))?;
        if page.evaluate(SIGN_IN)? != place {
            continue; // still moving
        }
        let at = |i: usize| place[i].as_f64().unwrap_or(0.0);
        page.click(at(0), at(1))?;
        let _ = page.wait_for(FORM_VISIBLE, Duration::from_secs(6), "登录表单");
    }
    // Keep the first-party form and challenge in their original context and hide the rest.
    page.evaluate(
        "document.head.append(Object.assign(document.createElement('style'), { textContent: '#__next { visibility: hidden !important; } #NIOWebLoginSDK .h5-login-wrap { background: white !important; }' })); true",
    )?;
    let clip = format!(
        "{}x{}+{}+{}",
        FORM.0,
        FORM.1,
        (SCREEN.0 - FORM.0) / 2,
        (SCREEN.1 - FORM.1) / 2
    );
    let port = VNC_PORT.to_string();
    let args: Vec<String> = [
        "-display",
        display,
        "-listen",
        "127.0.0.1",
        "-no6",
        "-rfbport",
        &port,
        "-forever",
        "-clip",
        &clip,
        "-nopw",
        "-nosel",
        "-noremote",
        "-quiet",
        "-nocursor",
    ]
    .map(str::to_string)
    .to_vec();
    let mut vnc = Helper::start("x11vnc", &args)?;
    vnc.wait("x11vnc", || {
        TcpStream::connect(("127.0.0.1", VNC_PORT)).is_ok()
    })?;
    on_ready();

    let mut hidden_since: Option<Instant> = None;
    loop {
        if let Some(login) = read_login(page, &Value::Null)? {
            page.run_for(Duration::from_millis(650))?;
            return Ok(read_login(page, &Value::Null)?.or(Some(login)));
        }
        // A successful login can dismiss the form shortly before its cookie arrives.
        if page.evaluate(FORM_VISIBLE).is_ok_and(|shown| shown == true) {
            hidden_since = None;
        } else if hidden_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
            return Ok(None);
        }
        page.run_for(Duration::from_millis(750))?;
    }
}

/// With a saved `state`, returns the login the website still accepts, if any. Without one, opens
/// the login form and calls `on_ready` once it can be shown.
pub fn visit(
    state: Option<&Value>,
    display: u32,
    runtime_dir: &Path,
    on_ready: impl FnOnce(),
) -> Result<Option<SiteLogin>, String> {
    let program = find_browser().ok_or("未找到 Chromium")?;
    let name = format!(":{display}");
    let screen = format!("{}x{}x24", SCREEN.0, SCREEN.1);
    let args = [&name, "-screen", "0", &screen, "-nolisten", "tcp"].map(str::to_string);
    let mut xvfb = Helper::start("Xvfb", &args)?;
    let socket = runtime_dir.join(format!(".X11-unix/X{display}"));
    xvfb.wait("Xvfb", || socket.exists())?;
    std::env::set_var("DISPLAY", &name);

    let mut page = Page::open(
        &program,
        &[
            "--enable-automation",
            "--kiosk",
            "--window-position=0,0",
            &format!("--window-size={},{}", SCREEN.0, SCREEN.1),
            "--disable-gpu",
            "--disable-features=Translate",
        ],
    )?;
    page.emulate(None)?;
    page.guard_requests()?;
    if let Some(state) = state {
        restore(&mut page, state)?;
    }
    let status = page.navigate(SITE)?;
    if !status.is_some_and(|code| (200..300).contains(&code)) {
        return Err(format!("官网暂不可用（{}）", status.unwrap_or(0)));
    }
    let Some(state) = state else {
        return log_in(&mut page, &name, on_ready);
    };
    page.wait_for(
        "!!document.querySelector('header, [class*=\"n-header\"]')",
        Duration::from_secs(15),
        "官网页面",
    )?;
    // Let the page finish its own check of the account.
    page.run_for(Duration::from_millis(8500))?;
    read_login(&mut page, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a browser, but no network: every page it opens is answered locally.
    #[test]
    fn a_saved_login_survives_being_restored_and_read_again() {
        let Some(program) = find_browser() else {
            eprintln!("没有浏览器，跳过");
            return;
        };
        let cookie = |name: &str, value: &str, domain: &str| {
            json!({
                "name": name, "value": value, "domain": domain, "path": "/",
                "expires": 1_900_000_000, "httpOnly": true, "secure": true, "sameSite": "Lax",
            })
        };
        let account = "%7B%22token%22%3A%22made-up-token-0001%22%2C%22user_id%22%3A%22u-1%22%7D";
        let storage = |origin: &str, value: &str| json!({"origin": origin, "localStorage": [{"name": "k", "value": value}]});
        let state = json!({
            "cookies": [
                cookie("nio-account-info", account, "www.nio.cn"),
                cookie("other", "1", ".nio.com"),
            ],
            "origins": [storage("https://app.nio.com", "a"), storage("https://www.nio.cn", "b\"'")],
        });
        let mut page = Page::open(&program, &["--headless"]).unwrap();
        page.guard_requests().unwrap();
        assert_eq!(read_login(&mut page, &Value::Null).unwrap(), None);
        restore(&mut page, &state).unwrap();
        let site = read_login(&mut page, &state).unwrap().unwrap();
        assert_eq!(site.login.token, "made-up-token-0001");
        assert_eq!(site.login.user_id, "u-1");
        assert_eq!(site.state["origins"], state["origins"]);
        let mut cookies = site.state["cookies"].as_array().unwrap().clone();
        cookies.sort_by_key(|cookie| cookie["name"].to_string());
        for (read, saved) in cookies.iter().zip(state["cookies"].as_array().unwrap()) {
            for key in [
                "name", "value", "domain", "path", "httpOnly", "secure", "sameSite",
            ] {
                assert_eq!(read[key], saved[key], "{key}");
            }
        }
    }
}
