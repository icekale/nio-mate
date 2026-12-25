//! Login / hidden-renewal window subsystem.
//!
//! - Labels `login-a` / `login-b`, pinned to fixed isolated WKWebsiteDataStore profiles.
//! - Interactive: 1200x825, visible, 5 min deadline, no settle timer.
//! - Hidden renewal: 1200x825, hidden + unfocused, 30 s deadline, 8 s settle read after page load.
//! - Navigation guard: production = https only + host matching `(^|\.)nio\.(cn|com)$`.
//!   Synthetic autotests pass `test_origin = Some(http://127.0.0.1:<port>)`, which switches the
//!   guard to exact loopback origin (so disallowed targets are still blocked at runtime).
//! - Popups denied (`on_new_window` -> Deny), downloads denied (`on_download` -> false),
//!   permission requests denied (`on_permission_request` -> Deny).
//! - Observation method: poll `WKHTTPCookieStore.getAllCookies` every 250 ms while the window is
//!   open, then apply the Electron `readLogin` filter + expiry + unchanged filters. The
//!   `WKHTTPCookieStoreObserver` alternative is documented in notes/tauri-api.md §5.6; polling was
//!   chosen for the POC because it yields full cookie snapshots (no per-cookie cause/removed info
//!   from the observer) and gives deterministic, testable timing.
//! - Debug-only diagnostics (compiled out of release; default behavior unchanged; hidden renewal
//!   windows unaffected): `POC_OPEN_DEVTOOLS=1` opens the native Web Inspector for a visible
//!   interactive login window, and `POC_HOLD_OPEN=1` keeps that window open after cookie capture
//!   so the full `nio-account-info` value can be read in Web Inspector (REPORT §6.8). On manual
//!   close (or the interactive deadline) the held capture is finalized as a normal
//!   `cookie-change` outcome; the full token stays in memory only.
//! - No initialization scripts, no shims, no capability: login windows are unlisted.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionResponse};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

use crate::account::RedactedLogin;
use crate::cookie::{self, CookieSnapshot, StoreKind, MIN_MACOS_MAJOR_FOR_DATA_STORE};
use crate::parse_web_login::{read_login, WebLogin};
use crate::state::{ActiveLogin, AppState, LoginEvent, LoginOutcome, PageLoadRecord, WindowCounters};
use crate::util;

pub const SITE_URL: &str = "https://www.nio.cn/";
pub const LOGIN_TITLE: &str = "蔚来官网登录 · www.nio.cn";
pub const LOGIN_WIDTH: f64 = 1200.0;
pub const LOGIN_HEIGHT: f64 = 825.0;
pub const INTERACTIVE_DEADLINE_MS: u64 = 300_000;
pub const HIDDEN_DEADLINE_MS: u64 = 30_000;
pub const SETTLE_MS: u64 = 8_000;
pub const POLL_MS: u64 = 250;

/// Host predicate from electron/nio-account.ts: `/(^|\.)nio\.(cn|com)$/`.
pub fn is_nio_host(host: &str) -> bool {
    if host == "nio.cn" || host == "nio.com" {
        return true;
    }
    for suffix in [".nio.cn", ".nio.com"] {
        if let Some(prefix) = host.strip_suffix(suffix) {
            if !prefix.is_empty() {
                return true;
            }
        }
    }
    false
}

/// Production guard: `https:` and host matching `(^|\.)nio\.(cn|com)$`.
/// Synthetic test override: exact same scheme/host/port as `test_origin` (loopback only).
pub fn login_nav_allowed(url: &Url, test_origin: Option<&Url>) -> bool {
    if let Some(origin) = test_origin {
        return url.scheme() == origin.scheme()
            && url.host_str() == origin.host_str()
            && url.port_or_known_default() == origin.port_or_known_default();
    }
    url.scheme() == "https" && url.host_str().map(is_nio_host).unwrap_or(false)
}

#[derive(Clone)]
pub struct LoginConfig {
    pub account: StoreKind,
    pub hidden: bool,
    pub url: Url,
    pub test_origin: Option<Url>,
    pub prior: Option<WebLogin>,
    pub deadline: Duration,
    pub settle: Duration,
    pub poll_interval: Duration,
    pub show: bool,
    pub title: String,
}

impl LoginConfig {
    pub fn interactive(account: StoreKind, url: Url, test_origin: Option<Url>, show: bool) -> Self {
        LoginConfig {
            account,
            hidden: false,
            url,
            test_origin,
            prior: None,
            deadline: Duration::from_millis(INTERACTIVE_DEADLINE_MS),
            settle: Duration::from_millis(SETTLE_MS),
            poll_interval: Duration::from_millis(POLL_MS),
            show,
            title: LOGIN_TITLE.to_string(),
        }
    }

    pub fn hidden_renewal(
        account: StoreKind,
        url: Url,
        test_origin: Option<Url>,
        prior: WebLogin,
        show: bool,
    ) -> Self {
        LoginConfig {
            account,
            hidden: true,
            url,
            test_origin,
            prior: Some(prior),
            deadline: Duration::from_millis(HIDDEN_DEADLINE_MS),
            settle: Duration::from_millis(SETTLE_MS),
            poll_interval: Duration::from_millis(POLL_MS),
            show,
            title: LOGIN_TITLE.to_string(),
        }
    }

    /// Interactive login windows are visible + focused only when the caller asks for a visible
    /// window; hidden renewal windows are always hidden (`hidden == true` wins over `show`).
    pub fn visible_and_focused(&self) -> bool {
        self.show && !self.hidden
    }
}

#[derive(Clone, Default)]
pub struct CounterHandles {
    nav_allowed: Arc<AtomicUsize>,
    nav_blocked: Arc<AtomicUsize>,
    new_window_denied: Arc<AtomicUsize>,
    download_denied: Arc<AtomicUsize>,
    permission_denied: Arc<AtomicUsize>,
    last_blocked_url: Arc<Mutex<Option<String>>>,
}

impl CounterHandles {
    pub fn snapshot(&self) -> WindowCounters {
        WindowCounters {
            nav_allowed: self.nav_allowed.load(Ordering::SeqCst),
            nav_blocked: self.nav_blocked.load(Ordering::SeqCst),
            new_window_denied: self.new_window_denied.load(Ordering::SeqCst),
            download_denied: self.download_denied.load(Ordering::SeqCst),
            permission_denied: self.permission_denied.load(Ordering::SeqCst),
        }
    }

    pub fn last_blocked(&self) -> Option<String> {
        self.last_blocked_url.lock().unwrap().clone()
    }
}

/// Electron `onCookie` filter (non-removed, parseable, not expired, changed vs prior).
pub fn qualifying_login(cookies: &[CookieSnapshot], prior: Option<&WebLogin>) -> Option<WebLogin> {
    let now = util::now_ms();
    for c in cookies {
        let Some(login) = read_login(&c.name, &c.domain, &c.value, c.expires_at) else {
            continue;
        };
        if let Some(exp) = login.expires_at {
            if exp <= now {
                continue;
            }
        }
        if let Some(p) = prior {
            if login.token == p.token && login.expires_at == p.expires_at {
                continue;
            }
        }
        return Some(login);
    }
    None
}

/// Controller-level classification of a hidden-renewal result against the prior login, using
/// the same predicates as Electron `NioSession.refresh` (`scripts/nio-session.ts`):
/// `rotated = login.token !== prior.token`, `extended = prior.expiresAt && (login.expiresAt ?? 0) >
/// prior.expiresAt`. Rotation wins over extension. `missing` means no parseable login was read.
///
/// This only labels the outcome. The account-level consequences (`官网暂未签发新凭据` /
/// `官网会话需要重新登录`, `lastRenewedAt`, the `rejected` flag) belong to `NioSession` and are not
/// implemented in the POC.
pub fn classify_renewal(prior: &WebLogin, login: Option<&WebLogin>) -> &'static str {
    let Some(login) = login else {
        return "missing";
    };
    if login.token != prior.token {
        return "rotated";
    }
    match prior.expires_at {
        Some(prior_exp) if prior_exp != 0.0 && login.expires_at.unwrap_or(0.0) > prior_exp => "extended",
        _ => "unchanged",
    }
}

/// Gate for the debug-only Web Inspector hook (`POC_OPEN_DEVTOOLS=1`): only a visible
/// interactive login window opens the inspector; hidden renewal and hidden autotest windows never
/// do, even when the variable is set. The release build has no devtools code path.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn devtools_hook_requested(cfg: &LoginConfig, env_value: Option<&str>) -> bool {
    cfg.visible_and_focused() && env_value == Some("1")
}

/// Gate for the debug-only hold-open hook (`POC_HOLD_OPEN=1`): only a visible interactive login
/// window is held open after cookie capture; hidden renewal and hidden autotest windows never are,
/// even when the variable is set. The release build has no hold-open code path (the controller
/// always finalizes on capture).
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn hold_open_requested(cfg: &LoginConfig, env_value: Option<&str>) -> bool {
    cfg.visible_and_focused() && env_value == Some("1")
}

/// Debug-only read of the hold-open env var. Release builds compile the env lookup out entirely
/// (only diagnostic text strings mention the variable name), so the env var has no effect there.
#[cfg(debug_assertions)]
pub fn hold_open_env_value() -> Option<String> {
    std::env::var("POC_HOLD_OPEN").ok()
}

/// True when the debug-only hold-open hook applies to this login window (release: always false).
fn hold_open_active(cfg: &LoginConfig) -> bool {
    #[cfg(debug_assertions)]
    {
        hold_open_requested(cfg, hold_open_env_value().as_deref())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = cfg;
        false
    }
}

/// Build the login webview window (label login-a/login-b, isolated profile, strict hooks).
/// Returns the window, the event sender (for WindowDestroyed routing), the receiver, and counters.
pub fn build_login_window(
    app: &AppHandle,
    cfg: &LoginConfig,
) -> Result<(tauri::WebviewWindow, mpsc::Sender<LoginEvent>, mpsc::Receiver<LoginEvent>, CounterHandles), String> {
    let label = cfg.account.login_label().to_string();
    let (tx, rx) = mpsc::channel::<LoginEvent>();
    let counters = CounterHandles::default();
    let test_origin = cfg.test_origin.clone();
    let c_nav = counters.clone();
    let c_new = counters.clone();
    let c_dl = counters.clone();
    let c_perm = counters.clone();
    let tx_page = tx.clone();

    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(cfg.url.clone()))
        .title(cfg.title.clone())
        .inner_size(LOGIN_WIDTH, LOGIN_HEIGHT)
        .visible(cfg.visible_and_focused())
        .focused(cfg.visible_and_focused())
        .profile_identifier(cfg.account.uuid_bytes())
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .on_navigation(move |url| {
            let allowed = login_nav_allowed(url, test_origin.as_ref());
            if allowed {
                c_nav.nav_allowed.fetch_add(1, Ordering::SeqCst);
            } else {
                c_nav.nav_blocked.fetch_add(1, Ordering::SeqCst);
                *c_nav.last_blocked_url.lock().unwrap() = Some(url.to_string());
            }
            allowed
        })
        .on_new_window(move |_url, _features| {
            c_new.new_window_denied.fetch_add(1, Ordering::SeqCst);
            NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| {
            if matches!(event, DownloadEvent::Requested { .. }) {
                c_dl.download_denied.fetch_add(1, Ordering::SeqCst);
            }
            false
        })
        .on_permission_request(move |_webview, _kind| {
            c_perm.permission_denied.fetch_add(1, Ordering::SeqCst);
            PermissionResponse::Deny
        })
        .on_page_load(move |_window, payload| {
            let event = match payload.event() {
                PageLoadEvent::Started => "started",
                PageLoadEvent::Finished => "finished",
            };
            let _ = tx_page.send(LoginEvent::PageLoad {
                event: event.to_string(),
                url: payload.url().to_string(),
                at_ms: util::now_ms(),
            });
        });

    let window = builder
        .build()
        .map_err(|e| format!("build login window '{label}': {e}"))?;
    // Debug-only diagnostic hook (REPORT §6.2.2): with POC_OPEN_DEVTOOLS=1 a debug build opens
    // the native Web Inspector window for this login window. It does not add a capability, a
    // shim or any initialization script, and the release build has no devtools feature. A
    // hidden renewal window never opens the inspector, even when the variable is set.
    #[cfg(debug_assertions)]
    if devtools_hook_requested(cfg, std::env::var("POC_OPEN_DEVTOOLS").ok().as_deref()) {
        window.open_devtools();
    }
    Ok((window, tx, rx, counters))
}

/// Launch a login / hidden renewal window and return the controller thread handle. The thread
/// finishes with a `LoginOutcome` and updates `AppState` (active -> last/history/saved).
pub fn launch_login(
    app: AppHandle,
    state: Arc<AppState>,
    cfg: LoginConfig,
) -> Result<JoinHandle<LoginOutcome>, String> {
    if util::macos_major_version() < MIN_MACOS_MAJOR_FOR_DATA_STORE {
        return Err(format!(
            "WKWebsiteDataStore(forIdentifier:) requires macOS {}.0+; detected {}",
            MIN_MACOS_MAJOR_FOR_DATA_STORE,
            util::macos_version()
        ));
    }
    let label = cfg.account.login_label().to_string();
    if app.get_webview_window(&label).is_some() {
        return Err(format!("login window '{label}' is already open"));
    }
    let started = Instant::now();
    let started_ms = util::now_ms();
    let hold_open = hold_open_active(&cfg);
    state.begin_active(ActiveLogin {
        account: cfg.account.key().to_string(),
        hidden: cfg.hidden,
        label: label.clone(),
        url: cfg.url.to_string(),
        started_ms,
        elapsed_ms: 0.0,
        deadline_ms: cfg.deadline.as_millis() as f64,
        page_loads: Vec::new(),
        counters: WindowCounters::default(),
        hold_open,
        capture_held: false,
    });

    let (window, tx, rx, counters) = match build_login_window(&app, &cfg) {
        Ok(v) => v,
        Err(e) => {
            let outcome = LoginOutcome {
                ok: false,
                at_ms: util::now_ms(),
                elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                method: "window-error".into(),
                error: Some(format!("无法创建登录窗口: {e}")),
                login: None,
                page_loads: Vec::new(),
                counters: WindowCounters::default(),
                window_label: label.clone(),
                hidden: cfg.hidden,
                account: cfg.account.key().to_string(),
                renewal_change: None,
            };
            state.finish_login(outcome, None);
            return Err(e);
        }
    };
    state.register_route(&label, tx);
    let _ = window;

    let app2 = app.clone();
    let state2 = state.clone();
    let cfg2 = cfg.clone();
    std::thread::Builder::new()
        .name(format!("poc-{label}"))
        .spawn(move || run_controller(app2, state2, cfg2, rx, counters, started))
        .map_err(|e| {
            state.unregister_route(&label);
            format!("spawn login controller: {e}")
        })
}

/// Request cancellation of the active login window for `account` (destroys the window; the
/// controller resolves with method "closed").
pub fn cancel_login(app: &AppHandle, state: &Arc<AppState>, account: StoreKind) -> bool {
    let label = account.login_label();
    let is_active = state.logins.lock().unwrap().active.contains_key(account.key());
    if !is_active {
        return false;
    }
    let mut destroyed = false;
    if let Some(w) = app.get_webview_window(label) {
        destroyed = w.destroy().is_ok();
    }
    if !destroyed {
        if let Some(tx) = state.route_for(label) {
            let _ = tx.send(LoginEvent::WindowDestroyed { label: label.to_string() });
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn finalize(
    app: &AppHandle,
    state: &Arc<AppState>,
    cfg: &LoginConfig,
    started: Instant,
    page_loads: Vec<PageLoadRecord>,
    counters: &CounterHandles,
    login: Option<WebLogin>,
    error: Option<String>,
    method: &str,
) -> LoginOutcome {
    let label = cfg.account.login_label().to_string();
    // Unregister first so our own destroy() does not bounce back as a WindowDestroyed event.
    state.unregister_route(&label);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.destroy();
    }
    let snap = counters.snapshot();
    state.record_counters(&snap, counters.last_blocked());
    // Hidden renewal only: label the result vs the prior login. A timeout/closed/read-error
    // result carries no login, so it is labelled only when a settle/cookie-change read happened.
    let renewal_change = match (&cfg.prior, cfg.hidden, method) {
        (Some(prior), true, "cookie-change") | (Some(prior), true, "settle") if error.is_none() => {
            Some(classify_renewal(prior, login.as_ref()).to_string())
        }
        _ => None,
    };
    let outcome = LoginOutcome {
        ok: login.is_some(),
        at_ms: util::now_ms(),
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        method: method.to_string(),
        error,
        login: login.as_ref().map(RedactedLogin::from),
        page_loads,
        counters: snap,
        window_label: label,
        hidden: cfg.hidden,
        account: cfg.account.key().to_string(),
        renewal_change,
    };
    state.finish_login(outcome.clone(), login);
    outcome
}

fn run_controller(
    app: AppHandle,
    state: Arc<AppState>,
    cfg: LoginConfig,
    rx: mpsc::Receiver<LoginEvent>,
    counters: CounterHandles,
    started: Instant,
) -> LoginOutcome {
    let label = cfg.account.login_label().to_string();
    let deadline = started + cfg.deadline;
    let mut page_loads: Vec<PageLoadRecord> = Vec::new();
    let mut page_loaded_at: Option<Instant> = None;
    let mut next_poll = Instant::now();
    let mut last_poll_error: Option<String> = None;
    // Debug-only hold-open hook (`POC_HOLD_OPEN=1`; visible interactive windows only, always
    // false in release and for hidden renewal / hidden autotest windows). When active, the first
    // qualifying cookie is captured and the window is kept open for Web Inspector token retrieval
    // instead of finalizing immediately; the held login is finalized when the user closes the
    // window (manual close / cancel) or the interactive deadline expires. While held, polling
    // continues so a rotated cookie replaces the held value.
    let hold_open = hold_open_active(&cfg);
    let mut held_login: Option<WebLogin> = None;

    let refresh_active = |state: &Arc<AppState>, page_loads: &[PageLoadRecord], counters: &CounterHandles| {
        let snap = counters.snapshot();
        state.record_counters(&snap, counters.last_blocked());
        state.update_active(&label, |a| {
            a.elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            a.page_loads = page_loads.to_vec();
            a.counters = snap.clone();
        });
    };

    loop {
        let now = Instant::now();
        if now >= deadline {
            if let Some(login) = held_login.take() {
                // Hold-open: the deadline closes the held window but keeps the captured login.
                return finalize(
                    &app, &state, &cfg, started, page_loads, &counters, Some(login), None,
                    "cookie-change",
                );
            }
            return finalize(
                &app, &state, &cfg, started, page_loads, &counters, None,
                Some("官网响应超时，请稍后重试".into()), "timeout",
            );
        }
        let wait_until = next_poll.min(deadline);
        let wait = wait_until.saturating_duration_since(now).max(Duration::from_millis(1));
        match rx.recv_timeout(wait) {
            Ok(LoginEvent::PageLoad { event, url, at_ms }) => {
                let rec = PageLoadRecord {
                    at_ms,
                    label: label.clone(),
                    event: event.clone(),
                    url,
                };
                state.record_page_load(rec.clone());
                page_loads.push(rec);
                if cfg.hidden && event == "finished" {
                    // Start the settle timer after the page finishes loading (Electron: after loadURL resolves).
                    page_loaded_at = Some(Instant::now());
                }
                refresh_active(&state, &page_loads, &counters);
                continue;
            }
            Ok(LoginEvent::WindowDestroyed { label: closed_label }) => {
                debug_assert_eq!(closed_label, label);
                if let Some(login) = held_login.take() {
                    // Manual close / cancel while a hold-open capture is held: finalize as a
                    // normal cookie-change capture (no cancel error, full token in memory only).
                    return finalize(
                        &app, &state, &cfg, started, page_loads, &counters, Some(login), None,
                        "cookie-change",
                    );
                }
                let err = if cfg.hidden { None } else { Some("已取消登录".to_string()) };
                return finalize(&app, &state, &cfg, started, page_loads, &counters, None, err, "closed");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(login) = held_login.take() {
                    return finalize(
                        &app, &state, &cfg, started, page_loads, &counters, Some(login), None,
                        "cookie-change",
                    );
                }
                let err = if cfg.hidden { None } else { Some("已取消登录".to_string()) };
                return finalize(&app, &state, &cfg, started, page_loads, &counters, None, err, "closed");
            }
        }

        let now = Instant::now();
        if now >= deadline {
            if let Some(login) = held_login.take() {
                return finalize(
                    &app, &state, &cfg, started, page_loads, &counters, Some(login), None,
                    "cookie-change",
                );
            }
            return finalize(
                &app, &state, &cfg, started, page_loads, &counters, None,
                Some("官网响应超时，请稍后重试".into()), "timeout",
            );
        }
        if now >= next_poll {
            next_poll = now + cfg.poll_interval;
            // Poll WKHTTPCookieStore.getAllCookies every 250 ms while the window is open.
            match cookie::read_cookies_sync(&app, cfg.account, Duration::from_secs(3)) {
                Ok(cookies) => {
                    last_poll_error = None;
                    if let Some(login) = qualifying_login(&cookies, cfg.prior.as_ref()) {
                        if hold_open {
                            // Hold the window open after capture: record the latest qualifying
                            // login in `held_login` and mark the active record; do not finalize
                            // or close the window here.
                            held_login = Some(login);
                            state.update_active(&label, |a| a.capture_held = true);
                        } else {
                            return finalize(
                                &app, &state, &cfg, started, page_loads, &counters, Some(login), None,
                                "cookie-change",
                            );
                        }
                    }
                }
                Err(e) => {
                    let _ = &last_poll_error;
                    last_poll_error = Some(e);
                }
            }
            // Hidden renewal settle read: 8 s after page load, first parseable login (no unchanged filter).
            if cfg.hidden {
                if let Some(loaded) = page_loaded_at {
                    if loaded.elapsed() >= cfg.settle {
                        match cookie::read_cookies_sync(&app, cfg.account, Duration::from_secs(3)) {
                            Ok(cookies) => {
                                let login = cookies.iter().find_map(|c| {
                                    read_login(&c.name, &c.domain, &c.value, c.expires_at)
                                });
                                return finalize(
                                    &app, &state, &cfg, started, page_loads, &counters, login, None,
                                    "settle",
                                );
                            }
                            Err(_) => {
                                return finalize(
                                    &app, &state, &cfg, started, page_loads, &counters, None,
                                    Some("读取官网会话失败".into()), "settle",
                                );
                            }
                        }
                    }
                }
            }
            refresh_active(&state, &page_loads, &counters);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_web_login::seed_cookie_value;

    fn u(s: &str) -> Url {
        s.parse().unwrap()
    }

    #[test]
    fn production_nav_guard_matches_electron_examples() {
        for allowed in [
            "https://www.nio.cn/",
            "https://www.nio.cn/login?x=1",
            "https://app.nio.com/",
            "https://gateway-front-external.nio.com/moat/1100518",
            "https://palm.nio.com/static/fm.js",
            "https://foo.nio.cn/",
            "https://nio.cn/",
            "https://nio.com/",
            "https://a.b.nio.com/x",
        ] {
            assert!(login_nav_allowed(&u(allowed), None), "should allow {allowed}");
        }
        for blocked in [
            "http://www.nio.cn/",
            "http://app.nio.com/",
            "https://evil.com/",
            "https://nio.cn.evil.com/",
            "https://evilnio.com/",
            "https://www.nio.cn.evil.com/",
            "https://evil-nio.cn/",
            "https://nio.cnx/",
            "https://xn--nio.cn/",
            "file:///etc/passwd",
            "tauri://localhost/",
            "javascript:alert(1)",
        ] {
            assert!(!login_nav_allowed(&u(blocked), None), "should block {blocked}");
        }
    }

    #[test]
    fn test_origin_guard_allows_only_exact_loopback_origin() {
        let origin = u("http://127.0.0.1:17659");
        assert!(login_nav_allowed(&u("http://127.0.0.1:17659/"), Some(&origin)));
        assert!(login_nav_allowed(&u("http://127.0.0.1:17659/login-set?x=1"), Some(&origin)));
        assert!(!login_nav_allowed(&u("http://127.0.0.1:18000/"), Some(&origin)));
        assert!(!login_nav_allowed(&u("http://127.0.0.1:17659@evil.com/"), Some(&origin)));
        assert!(!login_nav_allowed(&u("https://www.nio.cn/"), Some(&origin)));
        assert!(!login_nav_allowed(&u("https://evil.com/"), Some(&origin)));
        assert!(!login_nav_allowed(&u("http://localhost:17659/"), Some(&origin)));
    }

    #[test]
    fn qualifying_login_filters_expiry_and_unchanged() {
        let now_ms = util::now_ms();
        let future = now_ms + 3_600_000.0;
        let past = now_ms - 3_600_000.0;
        let mk = |token: &str, exp: f64, domain: &str, name: &str| {
            let value = seed_cookie_value(token, None, "u1");
            CookieSnapshot {
                name: name.into(),
                value,
                domain: domain.into(),
                path: "/".into(),
                expires_at: Some(exp / 1000.0),
                secure: true,
                http_only: false,
                same_site: Some("lax".into()),
                session_only: false,
            }
        };
        let token_a = "token-aaaa-0123456789";
        let token_b = "token-bbbb-0123456789";
        // wrong domain / wrong name ignored
        assert!(qualifying_login(&[mk(token_a, future, "app.nio.cn", "nio-account-info")], None).is_none());
        assert!(qualifying_login(&[mk(token_a, future, ".nio.cn", "other")], None).is_none());
        // expired ignored
        assert!(qualifying_login(&[mk(token_a, past, ".nio.cn", "nio-account-info")], None).is_none());
        // accepted domains
        for d in ["nio.cn", ".nio.cn", "www.nio.cn", ".www.nio.cn"] {
            let l = qualifying_login(&[mk(token_a, future, d, "nio-account-info")], None).unwrap();
            assert_eq!(l.token, token_a);
        }
        // unchanged vs prior ignored
        let prior = qualifying_login(&[mk(token_a, future, ".nio.cn", "nio-account-info")], None).unwrap();
        assert!(qualifying_login(&[mk(token_a, future, ".nio.cn", "nio-account-info")], Some(&prior)).is_none());
        // rotated token accepted
        let rotated = qualifying_login(&[mk(token_b, future, ".nio.cn", "nio-account-info")], Some(&prior)).unwrap();
        assert_eq!(rotated.token, token_b);
        // extended expiry accepted
        let extended = qualifying_login(&[mk(token_a, future + 1000.0, ".nio.cn", "nio-account-info")], Some(&prior)).unwrap();
        assert_eq!(extended.expires_at, Some((future + 1000.0).floor()));
        // a removed cookie is simply absent from the snapshot; an empty/remaining set never qualifies
        assert!(qualifying_login(&[], None).is_none());
        assert!(qualifying_login(&[], Some(&prior)).is_none());
    }

    #[test]
    fn classify_renewal_matches_nio_session_refresh_predicates() {
        let mk = |token: &str, exp: Option<f64>| WebLogin {
            token: token.into(),
            expires_at: exp,
            user_id: "u1".into(),
        };
        let prior = mk("token-aaaa-0123456789", Some(1_900_000_000_000.0));
        // no parseable login read back
        assert_eq!(classify_renewal(&prior, None), "missing");
        // same token, same expiry
        assert_eq!(classify_renewal(&prior, Some(&prior.clone())), "unchanged");
        // same token, later expiry
        assert_eq!(
            classify_renewal(&prior, Some(&mk("token-aaaa-0123456789", Some(1_900_000_001_000.0)))),
            "extended"
        );
        // same token, earlier or missing expiry is not an extension
        assert_eq!(
            classify_renewal(&prior, Some(&mk("token-aaaa-0123456789", Some(1_899_999_999_000.0)))),
            "unchanged"
        );
        assert_eq!(classify_renewal(&prior, Some(&mk("token-aaaa-0123456789", None))), "unchanged");
        // different token wins over any expiry relation
        assert_eq!(
            classify_renewal(&prior, Some(&mk("token-bbbb-0123456789", Some(1_900_000_000_000.0)))),
            "rotated"
        );
        assert_eq!(classify_renewal(&prior, Some(&mk("token-bbbb-0123456789", None))), "rotated");
        // prior without expiry: `prior.expiresAt && ...` is falsy, so never "extended"
        let prior_no_exp = mk("token-aaaa-0123456789", None);
        assert_eq!(
            classify_renewal(&prior_no_exp, Some(&mk("token-aaaa-0123456789", Some(1_900_000_000_000.0)))),
            "unchanged"
        );
    }

    #[test]
    fn interactive_visible_and_hidden_renewal_never_visible() {
        let url = u("http://127.0.0.1:17659/login-plain");
        let visible = LoginConfig::interactive(StoreKind::A, url.clone(), None, true);
        assert!(!visible.hidden && visible.show && visible.visible_and_focused());
        let hidden_interactive = LoginConfig::interactive(StoreKind::A, url.clone(), None, false);
        assert!(!hidden_interactive.hidden && !hidden_interactive.visible_and_focused());
        let prior = WebLogin {
            token: "token-aaaa-0123456789".into(),
            expires_at: Some(1_900_000_000_000.0),
            user_id: "u1".into(),
        };
        // Even if `show` were true, a hidden renewal window must stay hidden.
        let renewal = LoginConfig::hidden_renewal(StoreKind::A, url, None, prior, true);
        assert!(renewal.hidden && !renewal.visible_and_focused());
        assert_eq!(
            renewal.deadline,
            Duration::from_millis(HIDDEN_DEADLINE_MS)
        );
        // Debug Web Inspector hook gate: only a visible interactive login window + env=1.
        assert!(devtools_hook_requested(&visible, Some("1")));
        assert!(!devtools_hook_requested(&visible, None));
        assert!(!devtools_hook_requested(&visible, Some("0")));
        assert!(!devtools_hook_requested(&hidden_interactive, Some("1")));
        assert!(!devtools_hook_requested(&renewal, Some("1")));
    }

    #[test]
    fn hold_open_gate_only_visible_interactive_and_env_one() {
        let url = u("http://127.0.0.1:17659/login-plain");
        let visible = LoginConfig::interactive(StoreKind::A, url.clone(), None, true);
        let hidden_interactive = LoginConfig::interactive(StoreKind::A, url.clone(), None, false);
        let prior = WebLogin {
            token: "token-aaaa-0123456789".into(),
            expires_at: Some(1_900_000_000_000.0),
            user_id: "u1".into(),
        };
        let renewal = LoginConfig::hidden_renewal(StoreKind::A, url, None, prior, true);
        // Hold-open requires a visible interactive login window AND the exact value "1".
        assert!(hold_open_requested(&visible, Some("1")));
        assert!(!hold_open_requested(&visible, None));
        assert!(!hold_open_requested(&visible, Some("0")));
        assert!(!hold_open_requested(&visible, Some("true")));
        assert!(!hold_open_requested(&visible, Some("")));
        // Hidden autotest and hidden renewal windows are never held open, even with env=1.
        assert!(!hold_open_requested(&hidden_interactive, Some("1")));
        assert!(!hold_open_requested(&renewal, Some("1")));
    }

    #[test]
    fn constants_match_desktop_spec() {
        assert_eq!(LOGIN_WIDTH, 1200.0);
        assert_eq!(LOGIN_HEIGHT, 825.0);
        assert_eq!(INTERACTIVE_DEADLINE_MS, 300_000);
        assert_eq!(HIDDEN_DEADLINE_MS, 30_000);
        assert_eq!(SETTLE_MS, 8_000);
        assert_eq!(POLL_MS, 250);
        assert_eq!(SITE_URL, "https://www.nio.cn/");
        assert_eq!(LOGIN_TITLE, "蔚来官网登录 · www.nio.cn");
        assert_eq!(StoreKind::A.login_label(), "login-a");
        assert_eq!(StoreKind::B.login_label(), "login-b");
    }
}
