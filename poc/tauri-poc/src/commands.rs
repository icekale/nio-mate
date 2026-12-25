//! Tauri commands (app ACL manifest in build.rs + permissions/default.toml) and shared window
//! builders. Every command here runs on a worker thread (async fn) so blocking on main-thread
//! WKWebView callbacks can never deadlock the UI thread.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, State, Url, WebviewWindow, WebviewWindowBuilder};

use crate::account::RedactedLogin;
use crate::cookie::{self, StoreKind};
use crate::login::{self, LoginConfig};
use crate::parse_web_login::{read_login, token_valid, LOGIN_COOKIE_NAME};
use crate::server::{self, ServerHandle};
use crate::state::{cookie_to_json, AppState};

pub const MAIN_LABEL: &str = "main";
pub const CUSTOM_LABEL: &str = "custom";

/// Start the loopback HTTP server (17659 preferred; OS-assigned fallback on EADDRINUSE or when
/// POC_FORCE_PORT_FALLBACK=1) and store the handle in app state.
pub fn start_server(state: &Arc<AppState>) -> Result<ServerHandle, String> {
    let force_fallback = std::env::var("POC_FORCE_PORT_FALLBACK")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let handle = server::start(server::PREFERRED_PORT, force_fallback)
        .map_err(|e| format!("local server bind failed: {e}"))?;
    state.set_server(handle.clone());
    Ok(handle)
}

/// Main window: `WebviewUrl::External(http://127.0.0.1:<bound port>/)`. Granted by the
/// compile-time capability `local-http-main-panel` (windows: main, panel; remote
/// `http://127.0.0.1:*`). Navigation is restricted to the exact local origin.
pub fn create_main_window(app: &AppHandle, port: u16, show: bool) -> Result<WebviewWindow, String> {
    let url: Url = format!("http://127.0.0.1:{port}/")
        .parse()
        .map_err(|e| format!("invalid main url: {e}"))?;
    WebviewWindowBuilder::new(app, MAIN_LABEL, tauri::WebviewUrl::External(url))
        .title("NIO Mate Tauri POC — Login & Origin Harness")
        .inner_size(1180.0, 860.0)
        .min_inner_size(960.0, 640.0)
        .visible(show)
        .focused(show)
        .on_navigation(move |u| {
            u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() == Some(port)
        })
        .on_new_window(|_u, _f| tauri::webview::NewWindowResponse::Deny)
        .build()
        .map_err(|e| format!("build main window: {e}"))
}

/// Custom-protocol comparison window: `WebviewUrl::App("custom.html")` -> `tauri://localhost`.
/// Granted by the compile-time capability `local-custom-protocol` (windows: custom; local).
pub fn create_custom_window(app: &AppHandle, show: bool) -> Result<WebviewWindow, String> {
    WebviewWindowBuilder::new(app, CUSTOM_LABEL, tauri::WebviewUrl::App("custom.html".into()))
        .title("NIO Mate Tauri POC — custom protocol origin test")
        .inner_size(900.0, 720.0)
        .visible(show)
        .focused(false)
        .on_navigation(|u| u.scheme() == "tauri" && u.host_str() == Some("localhost"))
        .on_new_window(|_u, _f| tauri::webview::NewWindowResponse::Deny)
        .build()
        .map_err(|e| format!("build custom window: {e}"))
}

/// Interactive mode: local server + tray icon + hidden panel + visible main window (the control
/// UI / login harness). `POC_TRAY_DEMO=1` skips the main window and shows the panel at the real
/// tray rect after layout — used for a real launch + screenshot.
pub fn start_interactive(app: &AppHandle, state: &Arc<AppState>) -> Result<(), String> {
    let handle = start_server(state)?;
    eprintln!(
        "[poc] local server on {} (preferred {}: used_preferred={})",
        handle.origin, handle.preferred_port, handle.used_preferred
    );
    let tray_demo = std::env::var("POC_TRAY_DEMO")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !tray_demo {
        create_main_window(app, handle.port, true)?;
    }
    crate::tray::setup_tray_and_panel(app, state, handle.port)?;
    if tray_demo {
        crate::tray::spawn_demo_show(app, state);
    }
    Ok(())
}

#[tauri::command]
pub fn ping() -> String {
    "pong".into()
}

/// Called by the control UI (main) and the custom-protocol test page with their self-test results.
/// The calling window label is resolved by Tauri (sender identity), not by the payload.
#[tauri::command]
pub async fn report_origin_test(
    window: WebviewWindow,
    payload: Value,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let label = window.label().to_string();
    state.record_origin_report(&label, payload);
    Ok(json!({ "ok": true, "window": label }))
}

#[tauri::command]
pub async fn get_status(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    let state = state.inner().clone();
    Ok(state.status_snapshot(&app))
}

/// Start an interactive login window (visible, 5 min deadline) or a hidden renewal window
/// (hidden, 30 s deadline, 8 s settle) for account A or B against https://www.nio.cn/.
#[tauri::command]
pub async fn login_start(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    account: String,
    hidden: bool,
) -> Result<Value, String> {
    let store = StoreKind::parse(&account)
        .ok_or_else(|| format!("unknown account '{account}' (expected a or b)"))?;
    let site: Url = login::SITE_URL.parse().map_err(|e| format!("site url: {e}"))?;
    let state = state.inner().clone();
    let cfg = if hidden {
        let prior = state.saved_login(store.key()).ok_or_else(|| {
            "没有可续期的会话：请先登录该账号或注入测试 token".to_string()
        })?;
        LoginConfig::hidden_renewal(store, site, None, prior, false)
    } else {
        LoginConfig::interactive(store, site, None, true)
    };
    let label = store.login_label().to_string();
    login::launch_login(app, state, cfg)?;
    Ok(json!({ "started": true, "account": store.key(), "hidden": hidden, "label": label }))
}

#[tauri::command]
pub async fn login_cancel(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    account: String,
) -> Result<Value, String> {
    let store = StoreKind::parse(&account)
        .ok_or_else(|| format!("unknown account '{account}'"))?;
    let state = state.inner().clone();
    let cancelled = login::cancel_login(&app, &state, store);
    Ok(json!({ "cancelled": cancelled, "account": store.key() }))
}

/// Inject a `nio-account-info` cookie (Electron seedSiteCookie parity) into store A or B via
/// WKHTTPCookieStore.setCookie and return the readback (token redacted).
#[tauri::command]
pub async fn inject_token(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    account: String,
    token: String,
    user_id: String,
    expires_at: Option<f64>,
) -> Result<Value, String> {
    let store = StoreKind::parse(&account)
        .ok_or_else(|| format!("unknown account '{account}'"))?;
    let token = token.trim().to_string();
    if !token_valid(&token) {
        return Err("token 不符合 ^[\\w.~+/-]{16,8192}={0,2}$".into());
    }
    if let Some(v) = expires_at {
        if !v.is_finite() || v <= 0.0 {
            return Err("expiresAt must be a positive epoch-ms number or null".into());
        }
    }
    let state = state.inner().clone();
    let injected = cookie::inject_site_cookie_sync(
        &app,
        store,
        &token,
        None,
        &user_id,
        expires_at,
        Duration::from_secs(5),
    )?;
    // WebKit flushes a custom store to disk and reloads it asynchronously when no webview is
    // attached (~2 s observed), so poll for the readback instead of assuming immediate visibility.
    let t0 = std::time::Instant::now();
    let mut found = None;
    let deadline = t0 + Duration::from_secs(8);
    loop {
        let cookies = cookie::read_cookies_sync(&app, store, Duration::from_secs(3))?;
        if let Some(c) = cookies.iter().find(|c| c.name == LOGIN_COOKIE_NAME) {
            found = Some(c.clone());
            break;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let visible_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let parsed = found
        .as_ref()
        .and_then(|c| read_login(&c.name, &c.domain, &c.value, c.expires_at));
    if let Some(login) = parsed.clone() {
        state.set_saved_login(store.key(), login);
    }
    Ok(json!({
        "injected": true,
        "store": store.key(),
        "uuid": store.uuid_str(),
        "cookie": injected,
        "readback": found.as_ref().map(cookie_to_json),
        "visible_after_ms": visible_ms,
        "parsed": parsed.as_ref().map(RedactedLogin::from),
    }))
}

/// Clear ONE store (cookies + all website data types via fetchDataRecords/removeData, plus
/// deleteCookie for any leftovers) and verify it is empty. Other stores are untouched.
#[tauri::command]
pub async fn clear_store(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    account: String,
) -> Result<Value, String> {
    let store = StoreKind::parse(&account)
        .ok_or_else(|| format!("unknown account '{account}'"))?;
    let state = state.inner().clone();
    let report = cookie::clear_store_sync(&app, store, Duration::from_secs(10))?;
    state.clear_saved_login(store.key());
    Ok(json!({
        "cleared": report.remaining_cookies.is_empty(),
        "store": store.key(),
        "uuid": store.uuid_str(),
        "removed_records": report.removed_records.len(),
        "removed_record_names": report.removed_records.iter().map(|r| r.display_name.clone()).collect::<Vec<_>>(),
        "deleted_cookies": report.deleted_cookies,
        "remaining_cookies": report.remaining_cookies.len(),
        "remaining_records": report.remaining_records.len(),
    }))
}
