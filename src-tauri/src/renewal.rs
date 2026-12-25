//! Desktop renewal provider: a hidden WKWebView loads www.nio.cn with the current
//! `nio-account-info` cookie seeded into an isolated data store, waits for the site to
//! rotate or extend the cookie, then applies the refreshed credential to `nio-mated`.
//!
//! This removes the Node/Playwright browser worker from the desktop renewal path.
//! The login window remains the protocol-login surface; renewal reuses the POC-proven
//! hidden WKWebView approach (30 s deadline, 8 s settle, 250 ms cookie polling).

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_foundation::{
    NSArray, NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName,
    NSHTTPCookiePath, NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
    NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSNumber, NSString, NSUUID,
};
use objc2_web_kit::WKWebsiteDataStore;
use serde_json::{json, Value};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowResponse, PageLoadEvent, PermissionResponse};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

use crate::bridge::{self, AccountStatus};
use crate::state::AppState;

const SITE_URL: &str = "https://www.nio.cn/";
const RENEW_LABEL: &str = "renew";
const COOKIE_NAME: &str = "nio-account-info";
const DEADLINE: Duration = Duration::from_secs(15);
const SETTLE: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(250);
const WINDOW_WIDTH: f64 = 1200.0;
const WINDOW_HEIGHT: f64 = 825.0;

/// Dedicated isolated `WKWebsiteDataStore` identifier for renewal windows.
const RENEW_UUID: [u8; 16] = [
    0x6e, 0x69, 0x6f, 0x2d, 0x6d, 0x61, 0x74, 0x65, 0x2d, 0x72, 0x65, 0x6e, 0x65, 0x77, 0x30, 0x31,
];

static RENEWING: AtomicBool = AtomicBool::new(false);

fn is_nio_host(host: &str) -> bool {
    host == "nio.cn"
        || host == "nio.com"
        || host
            .strip_suffix(".nio.cn")
            .is_some_and(|prefix| !prefix.is_empty())
        || host
            .strip_suffix(".nio.com")
            .is_some_and(|prefix| !prefix.is_empty())
}

fn nav_allowed(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(is_nio_host)
}

fn encode_uri_component(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() * 2);
    for &b in s.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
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

fn seed_cookie_value(token: &str, user_id: &str) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let payload = format!(
        "{{\"access_token\":{},\"token_type\":\"Bearer\",\"type\":\"login\",\"brand\":\"nio\",\"avatar\":\"\",\"nike_name\":\"\",\"account_id\":{}}}",
        q(token),
        q(user_id)
    );
    encode_uri_component(&payload)
}

fn seed_cookie_expiry(expires_at_ms: Option<i64>, now_secs: f64) -> f64 {
    match expires_at_ms {
        Some(ms) if ms > 0 => (ms as f64 / 1000.0).floor(),
        _ => now_secs.floor() + 604_800.0,
    }
}

fn run_on_main<F: FnOnce(MainThreadMarker) + Send + 'static>(
    app: &AppHandle,
    f: F,
) -> Result<(), String> {
    app.run_on_main_thread(move || {
        let mtm = MainThreadMarker::new().expect("run_on_main_thread must run on the main thread");
        f(mtm);
    })
    .map_err(|e| format!("run_on_main_thread: {e}"))
}

fn renew_store(mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    let uuid = NSUUID::from_bytes(RENEW_UUID);
    unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) }
}

fn make_cookie(value: &str, expires_at: f64) -> Option<Retained<NSHTTPCookie>> {
    let props = NSMutableDictionary::<NSHTTPCookiePropertyKey, AnyObject>::new();
    let ns_name = NSString::from_str(COOKIE_NAME);
    let ns_value = NSString::from_str(value);
    let ns_domain = NSString::from_str(".nio.cn");
    let ns_path = NSString::from_str("/");
    let expires = NSDate::dateWithTimeIntervalSince1970(expires_at);
    let secure = NSNumber::numberWithBool(true);
    unsafe {
        props.insert(NSHTTPCookieName, &ns_name);
        props.insert(NSHTTPCookieValue, &ns_value);
        props.insert(NSHTTPCookieDomain, &ns_domain);
        props.insert(NSHTTPCookiePath, &ns_path);
        props.insert(NSHTTPCookieExpires, &expires);
        props.insert(NSHTTPCookieSecure, &secure);
        props.insert(NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteLax);
    }
    unsafe { NSHTTPCookie::cookieWithProperties(&props) }
}

fn inject_cookie(
    app: &AppHandle,
    token: &str,
    user_id: &str,
    expires_at_ms: Option<i64>,
) -> Result<(), String> {
    let value = seed_cookie_value(token, user_id);
    let expires = seed_cookie_expiry(expires_at_ms, crate::util::now_secs());
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    run_on_main(app, move |mtm| {
        let wds = renew_store(mtm);
        let cs = unsafe { wds.httpCookieStore() };
        let Some(cookie) = make_cookie(&value, expires) else {
            if let Some(sender) = tx.lock().unwrap().take() {
                let _ = sender.send(Err("无法构造续期 Cookie".into()));
            }
            return;
        };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let cookie_keep = cookie.clone();
        let block = RcBlock::new(move || {
            let _keep = (&wds_keep, &cs_keep, &cookie_keep);
            if let Some(sender) = tx.lock().unwrap().take() {
                let _ = sender.send(Ok(()));
            }
        });
        unsafe { cs.setCookie_completionHandler(&cookie, Some(&block)) };
    })?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| "写入续期 Cookie 超时".to_string())?
}

fn read_cookies(app: &AppHandle) -> Result<Vec<(String, String, String, Option<f64>)>, String> {
    let (tx, rx) = mpsc::channel::<Vec<(String, String, String, Option<f64>)>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    run_on_main(app, move |mtm| {
        let wds = renew_store(mtm);
        let cs = unsafe { wds.httpCookieStore() };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let on_result = RefCell::new(Some(tx));
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let _keep = (&wds_keep, &cs_keep);
            let arr = unsafe { cookies.as_ref() };
            let out: Vec<_> = arr
                .iter()
                .map(|c| {
                    (
                        c.name().to_string(),
                        c.value().to_string(),
                        c.domain().to_string(),
                        c.expiresDate().map(|d| d.timeIntervalSince1970()),
                    )
                })
                .collect();
            if let Some(sender) = on_result.borrow_mut().take() {
                if let Some(sender) = sender.lock().unwrap().take() {
                    let _ = sender.send(out);
                }
            }
        });
        unsafe { cs.getAllCookies(&block) };
    })?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| "读取续期 Cookie 超时".to_string())
}

fn current_login(app: &AppHandle, prior: &nio_auth::SavedLogin) -> Option<nio_auth::WebLogin> {
    let cookies = read_cookies(app).ok()?;
    for (name, value, domain, expires) in cookies {
        if name != COOKIE_NAME {
            continue;
        }
        let host = domain.trim_start_matches('.');
        if host != "nio.cn" && host != "www.nio.cn" {
            continue;
        }
        let Some(login) = nio_auth::parse_web_login(&value, expires) else {
            continue;
        };
        let now = crate::util::now_ms() as i64;
        if login.expires_at.is_some_and(|exp| exp <= now) {
            continue;
        }
        if !prior.user_id.is_empty() && !login.user_id.is_empty() && login.user_id != prior.user_id
        {
            continue;
        }
        let rotated = login.token != prior.token;
        let extended = prior
            .expires_at
            .is_some_and(|old| login.expires_at.unwrap_or(0) > old);
        if rotated || extended {
            return Some(login);
        }
    }
    None
}

fn prior_account(data_dir: &std::path::Path) -> Result<nio_auth::SavedAccount, String> {
    let store = nio_auth::DockerAccountStore::open(
        data_dir.join("session.enc"),
        data_dir.join("session.key"),
    )
    .map_err(|e| e.to_string())?;
    let account = store
        .read()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "请先登录蔚来账号".to_string())?;
    if matches!(account.result, nio_auth::AccountResult::Reauth) {
        return Err("官网会话需要重新登录".to_string());
    }
    Ok(account)
}

fn destroy_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(RENEW_LABEL) {
        let _ = window.destroy();
    }
}

async fn renew_inner(app: &AppHandle, state: &Arc<AppState>) -> Result<AccountStatus, String> {
    let prior = prior_account(&state.data_dir())?;
    inject_cookie(
        app,
        &prior.login.token,
        &prior.login.user_id,
        prior.login.expires_at,
    )?;
    destroy_window(app);
    let url: Url = SITE_URL
        .parse()
        .map_err(|e| format!("无效的官网地址: {e}"))?;
    // Page-load signal is delivered through a fresh channel owned by this window.
    let (tx, rx) = mpsc::channel::<()>();
    let tx = Arc::new(Mutex::new(tx));
    let page_tx = tx.clone();
    let builder = WebviewWindowBuilder::new(app, RENEW_LABEL, WebviewUrl::External(url))
        .title("会话续期 · www.nio.cn")
        .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .visible(false)
        .focused(false)
        .profile_identifier(RENEW_UUID)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .on_navigation(|target| {
            let allowed = nav_allowed(target);
            if !allowed {
                eprintln!("[desktop] renewal nav blocked: {target}");
            }
            allowed
        })
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .on_download(|_webview, _event| false)
        .on_permission_request(|_webview, _kind| PermissionResponse::Deny)
        .on_page_load(move |_window, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) {
                if let Ok(sender) = page_tx.lock() {
                    let _ = sender.send(());
                }
            }
        });
    builder
        .build()
        .map_err(|e| format!("无法创建续期窗口: {e}"))?;

    let deadline = Instant::now() + DEADLINE;
    let mut finished_at: Option<Instant> = None;
    let mut found = None;
    loop {
        if finished_at.is_none() && rx.try_recv().is_ok() {
            finished_at = Some(Instant::now());
        }
        if let Some(login) = current_login(app, &prior.login) {
            found = Some(login);
            break;
        }
        if let Some(at) = finished_at {
            if at.elapsed() >= SETTLE {
                // One final read after the settle period catches the last cookie write.
                found = current_login(app, &prior.login);
                break;
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(POLL).await;
    }
    destroy_window(app);
    // If the website did not issue a new cookie (e.g. protocol-login tokens are opaque),
    // apply the unchanged login so the daemon still verifies the token and advances nextAt.
    let login = found.unwrap_or_else(|| nio_auth::WebLogin {
        token: prior.login.token.clone(),
        expires_at: prior.login.expires_at,
        user_id: prior.login.user_id.clone(),
        partition: None,
    });
    let body = json!({
        "token": login.token,
        "expiresAt": login.expires_at,
        "userId": login.user_id,
    });
    bridge::post_json(state, "/api/renew/apply", Some(body), &[("x-desktop", "1")]).await?;
    let session = bridge::wait_idle(state, Duration::from_secs(120)).await?;
    let translated = bridge::translate_session(&session);
    let result = session
        .pointer("/session/result")
        .and_then(Value::as_str)
        .unwrap_or("");
    let notice = session.get("notice").and_then(Value::as_str).unwrap_or("");
    if result == "reauth" {
        return Err("官网会话需要重新登录".to_string());
    }
    if !notice.is_empty() {
        return Err(notice.to_string());
    }
    if result == "unchanged" {
        let mut status = translated.status;
        status.message = "官网暂未签发新凭据".to_string();
        return Ok(status);
    }
    Ok(translated.status)
}

/// Runs one hidden-WKWebView renewal and applies it to the local server.
pub async fn renew_now(app: AppHandle, state: Arc<AppState>) -> Result<AccountStatus, String> {
    if RENEWING.swap(true, Ordering::SeqCst) {
        return Err("正在更新会话，请稍后重试".to_string());
    }
    let result = renew_inner(&app, &state).await;
    RENEWING.store(false, Ordering::SeqCst);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_guard_allows_only_https_nio_hosts() {
        assert!(nav_allowed(&"https://www.nio.cn/".parse().unwrap()));
        assert!(nav_allowed(&"https://nio.cn/".parse().unwrap()));
        assert!(nav_allowed(&"https://app.nio.com/x".parse().unwrap()));
        assert!(!nav_allowed(&"http://www.nio.cn/".parse().unwrap()));
        assert!(!nav_allowed(
            &"https://www.nio.cn.evil.com/".parse().unwrap()
        ));
        assert!(!nav_allowed(&"https://evil.com/".parse().unwrap()));
    }

    #[test]
    fn seed_cookie_round_trips_through_nio_auth_parser() {
        let value = seed_cookie_value("token-1234567890123456", "user-1");
        let login = nio_auth::parse_web_login(&value, None).expect("seed cookie parses");
        assert_eq!(login.token, "token-1234567890123456");
        assert_eq!(login.user_id, "user-1");
    }

    #[test]
    fn seed_cookie_expiry_uses_ms_or_one_week() {
        assert_eq!(
            seed_cookie_expiry(Some(1_900_000_000_000), 0.0),
            1_900_000_000.0
        );
        assert_eq!(seed_cookie_expiry(None, 100.0), 604_900.0);
    }
}

/// Proactive auto-renewal loop: when the session's `nextAt` is due (10 min before
/// expiry, or the 5 min retry backoff), run the hidden-WKWebView provider.
pub fn spawn_scheduler(app: AppHandle, state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let mut last_attempt = Instant::now() - Duration::from_secs(300);
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if state.is_quitting() {
                break;
            }
            if RENEWING.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(body) = bridge::get_json(&state, "/api/session").await else {
                continue;
            };
            if body.get("phase").and_then(Value::as_str).unwrap_or("idle") != "idle" {
                continue;
            }
            let Some(session) = body.get("session").filter(|v| v.is_object()) else {
                continue;
            };
            let result = session.get("result").and_then(Value::as_str).unwrap_or("");
            if result == "reauth" {
                continue;
            }
            let next_at = session
                .get("nextAt")
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX);
            if bridge::now_epoch_ms() < next_at {
                continue;
            }
            if last_attempt.elapsed() < Duration::from_secs(300) {
                continue;
            }
            last_attempt = Instant::now();
            match renew_now(app.clone(), state.clone()).await {
                Ok(_) => {
                    state.push_main_event(json!({ "type": "dataUpdated" }));
                    state.push_tray_event(json!({ "type": "refresh" }));
                }
                Err(err) => eprintln!("[desktop] auto renewal failed: {err}"),
            }
        }
    });
}
