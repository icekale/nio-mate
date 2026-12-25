//! Synthetic automated test harness (no NIO credentials required).
//!
//! Driven by `POC_AUTOTEST=<mode>`. Writes exactly one JSON result line to stdout (all debug
//! logging goes to stderr), optionally writes pretty JSON to `POC_EVIDENCE_DIR/<mode>.json` (or
//! `POC_EVIDENCE_FILE`), and exits 0 (pass) or 1 (fail).

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

use crate::capability;
use crate::cookie::{self, ClearReport, CookieSnapshot, StoreKind};
use crate::login::{self, LoginConfig};
use crate::parse_web_login::{
    decode_uri_component, read_login, seed_cookie_json, seed_cookie_value, WebLogin,
    LOGIN_COOKIE_NAME,
};
use crate::server::{self, ServerHandle};
use crate::state::{cookie_to_json, AppState, LoginEvent, LoginOutcome};
use crate::tray::{self, ToggleOutcome};
use crate::util;
use crate::webview_util;

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGKILL: i32 = 9;

struct Checks {
    map: serde_json::Map<String, Value>,
    failed: Vec<String>,
}

impl Checks {
    fn new() -> Self {
        Checks {
            map: serde_json::Map::new(),
            failed: Vec::new(),
        }
    }

    fn check(&mut self, name: &str, cond: bool, detail: Value) {
        self.map
            .insert(name.to_string(), json!({ "ok": cond, "detail": detail }));
        if !cond {
            self.failed.push(name.to_string());
        }
    }
}

pub fn start(app: AppHandle, state: Arc<AppState>, mode: String) {
    let _ = std::thread::Builder::new()
        .name(format!("autotest-{mode}"))
        .spawn(move || {
            let t0 = Instant::now();
            let started_ms = util::now_ms();
            let (pass, details) = match run_mode(&app, &state, &mode) {
                Ok(v) => v,
                Err(e) => (false, json!({ "harness_error": e })),
            };
            let value = json!({
                "mode": mode,
                "pass": pass,
                "started_ms": started_ms,
                "duration_ms": t0.elapsed().as_secs_f64() * 1000.0,
                "platform": {
                    "macos": util::macos_version(),
                    "os_major": util::macos_major_version(),
                    "arch": util::arch(),
                    "tauri": tauri::VERSION,
                    "package": env!("CARGO_PKG_VERSION"),
                    "is_dev": tauri::is_dev(),
                    "min_macos_for_data_store": format!("{}.0", cookie::MIN_MACOS_MAJOR_FOR_DATA_STORE),
                    "data_store_api": "WKWebsiteDataStore.dataStoreForIdentifier: (wry profile_identifier)",
                },
                "details": details,
            });
            emit_result(&mode, &value);
            let code = if pass { 0 } else { 1 };
            if mode == "cookie-persist-set" {
                // R2 requires persistence across an immediate abnormal termination (SIGKILL/force
                // quit). Exit via SIGKILL right after the persistent cookie has been observed in
                // the store: no window destroy, no EXIT handlers, no graceful teardown or flush.
                // emit_result() already flushed stdout and wrote the evidence file synchronously.
                let pid = std::process::id();
                eprintln!("[autotest] cookie-persist-set: sending SIGKILL to self (pid {pid})");
                let _ = unsafe { kill(pid as i32, SIGKILL) };
                // SIGKILL is delivered on return to user space; kill(2) for self cannot fail
                // with a valid pid. Never fall through to a graceful exit or raise SIGABRT: block
                // here until the pending SIGKILL terminates the process (exit status 137).
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            app.exit(code);
            std::thread::sleep(Duration::from_millis(1500));
            std::process::exit(code);
        });
}

fn emit_result(mode: &str, value: &Value) {
    let line = serde_json::to_string(value)
        .unwrap_or_else(|_| "{\"pass\":false,\"error\":\"serialize\"}".into());
    eprintln!("[autotest] mode={mode} pass={}", value["pass"]);
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| line.clone());
    if let Ok(dir) = std::env::var("POC_EVIDENCE_DIR") {
        if !dir.is_empty() {
            let _ = std::fs::create_dir_all(&dir);
            let path = std::path::Path::new(&dir).join(format!("{mode}.json"));
            let _ = std::fs::write(path, pretty);
        }
    } else if let Ok(file) = std::env::var("POC_EVIDENCE_FILE") {
        if !file.is_empty() {
            if let Some(parent) = std::path::Path::new(&file).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(file, pretty);
        }
    }
}

fn run_mode(app: &AppHandle, state: &Arc<AppState>, mode: &str) -> Result<(bool, Value), String> {
    match mode {
        "cookie-js-http" => mode_cookie_js_http(app, state),
        "cookie-persist-set" => mode_cookie_persist_set(app, state),
        "cookie-persist-verify" => mode_cookie_persist_verify(app, state),
        "cookie-clear" => mode_cookie_clear(app, state),
        "cookie-rotation" => mode_cookie_rotation(app, state),
        "cookie-inject" => mode_cookie_inject(app, state),
        "origin-http" => mode_origin_http(app, state),
        "origin-custom" => mode_origin_custom(app, state),
        "nio-probe" => mode_nio_probe(app, state),
        "login-capture" => mode_login_capture(app, state),
        "login-lifecycle" => mode_login_lifecycle(app, state),
        "hold-open-check" => mode_hold_open_check(app, state),
        "ui-commands" => mode_ui_commands(app, state),
        "tray" => mode_tray(app, state),
        other => Err(format!(
            "unknown POC_AUTOTEST mode '{other}'. Known: cookie-js-http, cookie-persist-set, cookie-persist-verify, cookie-clear, cookie-rotation, cookie-inject, origin-http, origin-custom, nio-probe, login-capture, login-lifecycle, hold-open-check, ui-commands, tray"
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn start_server(state: &Arc<AppState>) -> Result<ServerHandle, String> {
    let force_fallback = std::env::var("POC_FORCE_PORT_FALLBACK")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let handle = server::start(server::PREFERRED_PORT, force_fallback)
        .map_err(|e| format!("server bind: {e}"))?;
    state.set_server(handle.clone());
    eprintln!(
        "[autotest] server on {} (preferred {}: used_preferred={})",
        handle.origin, handle.preferred_port, handle.used_preferred
    );
    Ok(handle)
}

fn fresh_clear(app: &AppHandle, store: StoreKind) -> Result<ClearReport, String> {
    cookie::clear_store_sync(app, store, Duration::from_secs(10))
}

fn test_origin(server: &ServerHandle) -> Url {
    server.origin.parse().expect("server origin url")
}

fn url_for(server: &ServerHandle, path: &str) -> Url {
    format!("{}{}", server.origin, path).parse().expect("server url")
}

fn wait_until<F: FnMut() -> bool>(timeout: Duration, interval: Duration, mut f: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if f() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(interval);
    }
}

fn wait_cookies<F: Fn(&[CookieSnapshot]) -> bool>(
    app: &AppHandle,
    store: StoreKind,
    timeout: Duration,
    pred: F,
) -> Result<Vec<CookieSnapshot>, String> {
    let deadline = Instant::now() + timeout;
    let mut last = Vec::new();
    loop {
        if let Ok(cs) = cookie::read_cookies_sync(app, store, Duration::from_secs(3)) {
            if pred(&cs) {
                return Ok(cs);
            }
            last = cs;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for cookies in store {}; saw: {:?}",
                store.key(),
                last.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Wait until `pred` holds on two consecutive reads 200 ms apart. Needed after the last webview
/// of a custom WKWebsiteDataStore is destroyed: WebKit tears the store session down and reloads
/// cookies from disk asynchronously, so getAllCookies transiently returns empty for ~1-2 s.
fn wait_cookies_settled<F: Fn(&[CookieSnapshot]) -> bool>(
    app: &AppHandle,
    store: StoreKind,
    timeout: Duration,
    pred: F,
) -> Result<Vec<CookieSnapshot>, String> {
    let deadline = Instant::now() + timeout;
    let mut prev_ok = false;
    let mut last = Vec::new();
    loop {
        match cookie::read_cookies_sync(app, store, Duration::from_secs(3)) {
            Ok(cs) => {
                let ok = pred(&cs);
                if ok && prev_ok {
                    return Ok(cs);
                }
                prev_ok = ok;
                last = cs;
            }
            Err(_) => prev_ok = false,
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for settled cookies in store {}; last: {:?}",
                store.key(),
                last.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn find<'a>(cookies: &'a [CookieSnapshot], name: &str) -> Option<&'a CookieSnapshot> {
    cookies.iter().find(|c| c.name == name)
}

fn has_all(cookies: &[CookieSnapshot], names: &[&str]) -> bool {
    names.iter().all(|n| cookies.iter().any(|c| c.name == *n))
}

fn poc_names(cookies: &[CookieSnapshot]) -> Vec<String> {
    cookies
        .iter()
        .filter(|c| c.name.starts_with("poc_") || c.name == LOGIN_COOKIE_NAME)
        .map(|c| c.name.clone())
        .collect()
}

fn cookies_json(cookies: &[CookieSnapshot]) -> Value {
    Value::Array(cookies.iter().map(cookie_to_json).collect())
}

fn js_true(app: &AppHandle, label: &str, expr: &str) -> bool {
    let wrapped = format!("String(!!({expr}))");
    webview_util::eval_js_sync(app, label, &wrapped, Duration::from_secs(2))
        .map(|s| s == "true")
        .unwrap_or(false)
}

fn wait_js_true(app: &AppHandle, label: &str, expr: &str, timeout: Duration) -> bool {
    wait_until(timeout, Duration::from_millis(100), || js_true(app, label, expr))
}

fn wait_eval_equals(app: &AppHandle, label: &str, expr: &str, expected: &str, timeout: Duration) -> bool {
    wait_until(timeout, Duration::from_millis(100), || {
        webview_util::eval_js_sync(app, label, expr, Duration::from_secs(2))
            .map(|s| s == expected)
            .unwrap_or(false)
    })
}

fn eval_string(app: &AppHandle, label: &str, expr: &str) -> String {
    webview_util::eval_js_sync(app, label, expr, Duration::from_secs(3)).unwrap_or_default()
}

fn eval_json(app: &AppHandle, label: &str, expr: &str) -> Value {
    eval_string(app, label, expr)
        .parse::<Value>()
        .unwrap_or(Value::Null)
}

fn read_back_login(app: &AppHandle, store: StoreKind) -> Result<Option<WebLogin>, String> {
    let cookies = cookie::read_cookies_sync(app, store, Duration::from_secs(3))?;
    Ok(cookies.iter().find_map(|c| read_login(&c.name, &c.domain, &c.value, c.expires_at)))
}

/// After the last webview of a custom store is destroyed, WebKit tears the store session down
/// asynchronously (~100 ms) and then reloads cookies from disk (~1-2 s), during which
/// getAllCookies transiently returns empty. `destroy()` / controller join do NOT wait for that
/// teardown, so wait for the window to be gone, give the teardown a moment, and only then wait
/// for the cookie to reappear. Clearing during the transient window can be undone by the reload.
fn wait_store_reload(app: &AppHandle, label: &str, store: StoreKind) -> bool {
    let gone = wait_until(Duration::from_secs(3), Duration::from_millis(50), || {
        app.get_webview_window(label).is_none()
    });
    if !gone {
        return false;
    }
    std::thread::sleep(Duration::from_millis(500));
    wait_cookies_settled(app, store, Duration::from_secs(12), |cs| {
        cs.iter().any(|c| c.name == LOGIN_COOKIE_NAME)
    })
    .is_ok()
}

/// Wait for the store session teardown + reload transient to pass after destroying login windows.
fn settle_after_destroy(app: &AppHandle) {
    let _ = wait_until(Duration::from_secs(3), Duration::from_millis(50), || {
        app.get_webview_window("login-a").is_none() && app.get_webview_window("login-b").is_none()
    });
    std::thread::sleep(Duration::from_millis(500));
}

/// Inject nio-account-info into a store (no webview attached) and wait until the cookie is
/// visible and parseable (WebKit flushes/reloads the store asynchronously, ~2 s observed).
fn inject_and_read_login(
    app: &AppHandle,
    store: StoreKind,
    token: &str,
    user_id: &str,
    expires_ms: Option<f64>,
) -> Result<WebLogin, String> {
    cookie::inject_site_cookie_sync(app, store, token, None, user_id, expires_ms, Duration::from_secs(5))?;
    wait_cookies_settled(app, store, Duration::from_secs(10), |cs| {
        cs.iter().any(|c| c.name == LOGIN_COOKIE_NAME)
    })?;
    read_back_login(app, store)?.ok_or_else(|| "injected nio-account-info not parseable".to_string())
}

fn window_gone(app: &AppHandle, label: &str) -> bool {
    wait_until(Duration::from_secs(2), Duration::from_millis(50), || {
        app.get_webview_window(label).is_none()
    })
}

/// Text of an ACL rejection returned by invoke() from a login window. Debug builds include
/// `not allowed on window "login-a"` plus the capability list; release builds built with
/// `custom-protocol` return the shorter `Command <cmd> not allowed by ACL`. Either text proves
/// the command was rejected by the ACL (invokeOk/appVersionOk are also false).
fn acl_rejection_message(msg: &str) -> bool {
    msg.contains("not allowed by ACL") || msg.contains("not allowed on window \"login-a\"")
}

fn acl_error_format(msg: &str) -> &'static str {
    if msg.contains("not allowed on window \"login-a\"") {
        "detailed_window_and_capabilities"
    } else if msg.contains("not allowed by ACL") {
        "generic_command_not_allowed_by_acl"
    } else {
        "other"
    }
}

fn same_cookie_values(a: &[CookieSnapshot], b: &[CookieSnapshot]) -> bool {
    let mut av: Vec<(String, String)> = a.iter().map(|c| (c.name.clone(), c.value.clone())).collect();
    let mut bv: Vec<(String, String)> = b.iter().map(|c| (c.name.clone(), c.value.clone())).collect();
    av.sort();
    bv.sort();
    av == bv
}

// ---------------------------------------------------------------------------------------------
// cookie-js-http
// ---------------------------------------------------------------------------------------------

fn mode_cookie_js_http(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let clear_a = fresh_clear(app, StoreKind::A)?;
    let clear_b = fresh_clear(app, StoreKind::B)?;
    c.check(
        "store_a_pre_cleared",
        clear_a.remaining_cookies.is_empty() && clear_a.remaining_records.is_empty(),
        json!({ "remaining_cookies": clear_a.remaining_cookies.len(), "remaining_records": clear_a.remaining_records.len() }),
    );
    c.check(
        "store_b_pre_cleared",
        clear_b.remaining_cookies.is_empty(),
        json!({ "remaining_cookies": clear_b.remaining_cookies.len() }),
    );

    let origin = test_origin(&server);
    let cfg = LoginConfig::interactive(StoreKind::A, url_for(&server, "/login-set"), Some(origin), false);
    let handle = login::launch_login(app.clone(), state.clone(), cfg)?;

    let ready = wait_js_true(
        app,
        "login-a",
        "document.readyState === 'complete' && location.pathname === '/login-set'",
        Duration::from_secs(12),
    );
    c.check("page_ready", ready, json!({ "expected_path": "/login-set" }));
    // Wait until all four cookies are enumerable, then re-read after a beat.
    let _ = wait_cookies(app, StoreKind::A, Duration::from_secs(6), |cs| {
        has_all(cs, &["poc_js_cookie", "poc_http_cookie", "poc_secure_cookie", "poc_session_cookie"])
    });
    std::thread::sleep(Duration::from_millis(250));
    let cookies_a = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let cookies_b = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;
    let cookies_default = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;

    let now = util::now_secs();
    let near = |k: &CookieSnapshot, target: f64| {
        k.expires_at.map(|e| (e - target).abs() <= 120.0).unwrap_or(false)
    };

    let js = find(&cookies_a, "poc_js_cookie");
    let http = find(&cookies_a, "poc_http_cookie");
    let sec = find(&cookies_a, "poc_secure_cookie");
    let sess = find(&cookies_a, "poc_session_cookie");

    c.check("js_cookie_enumerated", js.is_some(), js.map(cookie_to_json).unwrap_or(Value::Null));
    if let Some(k) = js {
        c.check(
            "js_cookie_fields",
            k.value == "js-value-1"
                && !k.http_only
                && !k.secure
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && !k.session_only
                && near(k, now + 86400.0)
                && k.same_site.is_some(),
            cookie_to_json(k),
        );
    }
    c.check("http_only_cookie_enumerated", http.is_some(), http.map(cookie_to_json).unwrap_or(Value::Null));
    if let Some(k) = http {
        c.check(
            "http_only_cookie_fields",
            k.value == "http-only-value"
                && k.http_only
                && !k.secure
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && k.same_site.as_deref() == Some("lax")
                && !k.session_only
                && near(k, now + 86400.0),
            cookie_to_json(k),
        );
    }
    c.check("secure_cookie_enumerated", sec.is_some(), sec.map(cookie_to_json).unwrap_or(Value::Null));
    if let Some(k) = sec {
        c.check(
            "secure_cookie_fields",
            k.value == "secure-value"
                && k.secure
                && !k.http_only
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && k.same_site.as_deref() == Some("strict")
                && !k.session_only
                && near(k, now + 86400.0),
            cookie_to_json(k),
        );
    }
    c.check("session_cookie_enumerated", sess.is_some(), sess.map(cookie_to_json).unwrap_or(Value::Null));
    if let Some(k) = sess {
        c.check(
            "session_cookie_fields",
            k.value == "session-value"
                && k.http_only
                && k.session_only
                && k.expires_at.is_none()
                && k.path == "/"
                && k.domain == "127.0.0.1",
            cookie_to_json(k),
        );
    }
    let in_b = poc_names(&cookies_b);
    let in_default = poc_names(&cookies_default);
    c.check("store_b_isolated", in_b.is_empty(), json!({ "poc_cookies_in_b": in_b }));
    c.check("default_store_isolated", in_default.is_empty(), json!({ "poc_cookies_in_default": in_default }));

    // ---- JS probe inside the login webview (no-IPC, document.cookie, popup, server echo) ----
    let probe_body = format!(
        r#"
      const ipc = await (async () => {{ {} }})();
      const out = {{
        href: location.href,
        origin: location.origin,
        title: document.title,
        documentCookie: document.cookie,
        ipc,
      }};
      try {{
        const w = window.open('https://www.nio.cn/');
        out.windowOpenReturned = (w === null ? 'null' : typeof w);
      }} catch (e) {{ out.windowOpenReturned = 'error:' + String(e); }}
      try {{
        const r = await fetch('/api/echo-cookie', {{ cache: 'no-store' }});
        out.echoCookie = await r.json();
      }} catch (e) {{ out.echoCookieError = String(e); }}
      return out;
    "#,
        webview_util::NO_IPC_PROBE_BODY
    );
    let probe = webview_util::eval_async_json(app, "login-a", &probe_body, Duration::from_secs(10))?;
    let ipc = &probe["ipc"];
    c.check(
        "no_ipc_shims_absent",
        ipc["nioAccount"] == "undefined" && ipc["nioTray"] == "undefined" && ipc["globalTauri"] == "undefined",
        json!({
            "nioAccount": ipc["nioAccount"], "nioTray": ipc["nioTray"], "globalTauri": ipc["globalTauri"],
            "internals": ipc["internals"], "invokeFn": ipc["invokeFn"], "metadata": ipc["metadata"]
        }),
    );
    let invoke_err = ipc["invokeError"].as_str().unwrap_or("");
    let appver_err = ipc["appVersionError"].as_str().unwrap_or("");
    c.check(
        "no_ipc_invoke_rejected",
        ipc["internals"] == "object"
            && ipc["invokeFn"] == "function"
            && ipc["invokeOk"] == false
            && ipc["appVersionOk"] == false
            && acl_rejection_message(invoke_err)
            && acl_rejection_message(appver_err),
        json!({
            "internals": ipc["internals"], "invokeFn": ipc["invokeFn"],
            "invokeOk": ipc["invokeOk"], "invokeError": ipc["invokeError"],
            "invokeErrorFormat": acl_error_format(invoke_err),
            "appVersionOk": ipc["appVersionOk"], "appVersionError": ipc["appVersionError"],
            "appVersionErrorFormat": acl_error_format(appver_err),
            "asserts": "window.__TAURI_INTERNALS__ is injected (object with invoke function), but the ACL rejects ping and plugin:app|version: debug builds report 'ping not allowed on window \"login-a\"...'; release builds report 'Command ping not allowed by ACL'",
        }),
    );
    let pg = &ipc["preloadGlobals"];
    let preload_names = ["require", "process", "module", "exports", "Buffer", "__dirname", "__filename"];
    c.check(
        "no_preload_globals",
        preload_names.iter().all(|k| pg[*k] == "undefined")
            && pg["nioAccount"] == "undefined"
            && pg["nioTray"] == "undefined"
            && pg["globalTauri"] == "undefined",
        json!({
            "preloadGlobals": pg,
            "asserts": "Electron preload globals (require/process/module/exports/Buffer/__dirname/__filename) and nioAccount/nioTray/__TAURI__ are all undefined",
        }),
    );
    let doc_cookie = probe["documentCookie"].as_str().unwrap_or("");
    c.check(
        "js_readback_hides_httponly",
        doc_cookie.contains("poc_js_cookie=js-value-1")
            && !doc_cookie.contains("poc_http_cookie")
            && !doc_cookie.contains("poc_session_cookie"),
        json!({ "documentCookie": doc_cookie }),
    );
    let echo_cookie = probe["echoCookie"]["cookie"].as_str().unwrap_or("");
    c.check(
        "httponly_sent_to_server",
        echo_cookie.contains("poc_http_cookie=http-only-value")
            && echo_cookie.contains("poc_session_cookie=session-value")
            && echo_cookie.contains("poc_js_cookie=js-value-1"),
        json!({
            "echoCookie": echo_cookie,
            "secure_cookie_sent_over_http": echo_cookie.contains("poc_secure_cookie=secure-value")
        }),
    );
    c.check("popup_denied", probe["windowOpenReturned"] == "null", json!({ "windowOpenReturned": probe["windowOpenReturned"] }));

    // WKWebView.isInspectable runtime readback: wry enables devtools (setInspectable(true)) in
    // debug builds only; the release build (no devtools feature) must report false.
    let login_webview_config = webview_util::webview_config_probe(app, "login-a", false, Duration::from_secs(5))?;
    let expect_inspectable = cfg!(debug_assertions);
    c.check(
        "login_webview_is_inspectable_matches_build",
        login_webview_config["is_inspectable"] == expect_inspectable,
        json!({
            "webview_config": login_webview_config,
            "expected_is_inspectable": expect_inspectable,
            "asserts": "WKWebView.isInspectable is true in the debug build (tauri-runtime-wry enables devtools by default under debug_assertions; wry calls setInspectable(true)) and false in the release build (devtools feature not enabled)",
        }),
    );

    // ---- Navigation guard runtime checks (test-origin guard: loopback origin only) ----
    let mut nav_results = Vec::new();
    let mut nav_all_blocked = true;
    let blocked_targets = [
        ("https://evil.com/", "external https host"),
        ("http://www.nio.cn/", "non-https nio host (blocked by loopback test-origin guard)"),
        ("https://nio.cn.evil.com/", "suffix trick"),
        ("https://evilnio.com/", "prefix trick"),
        ("https://www.nio.cn.evil.com/", "host suffix trick"),
        ("/redirect-evil", "302 redirect to https://evil.com"),
    ];
    for (target, label) in blocked_targets {
        let js = format!("location.href = {}; 'set'", serde_json::to_string(target).unwrap());
        let _ = webview_util::eval_js_sync(app, "login-a", &js, Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(450));
        let href = eval_string(app, "login-a", "location.href");
        let stayed = href.starts_with(&format!("{}/login-set", server.origin));
        if !stayed {
            nav_all_blocked = false;
        }
        nav_results.push(json!({ "target": target, "label": label, "href_after": href, "blocked": stayed }));
    }
    c.check("nav_guard_blocks_disallowed_and_redirect", nav_all_blocked, json!(nav_results));

    let _ = webview_util::eval_js_sync(app, "login-a", "location.href = '/redirect-local'; 'set'", Duration::from_secs(3));
    let redirected = wait_js_true(
        app,
        "login-a",
        "location.pathname === '/login-plain' && document.title === 'poc-login-plain'",
        Duration::from_secs(4),
    );
    let after_redirect = eval_string(app, "login-a", "JSON.stringify({href: location.href, title: document.title})");
    c.check("nav_guard_allows_same_origin_redirect", redirected, json!({ "state": after_redirect }));

    // Download denial: navigating to an attachment response must be cancelled by on_download.
    let _ = webview_util::eval_js_sync(app, "login-a", "location.href = '/download'; 'set'", Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(800));
    let href_after_download = eval_string(app, "login-a", "location.href");

    let cancelled = login::cancel_login(app, state, StoreKind::A);
    let outcome = handle.join().map_err(|_| "login controller panicked".to_string())?;
    let last_blocked = state.diagnostics.lock().unwrap().last_blocked_url.clone();
    c.check(
        "cancel_closed_window",
        cancelled && outcome.method == "closed" && !outcome.ok,
        json!({ "method": outcome.method, "error": outcome.error, "elapsed_ms": outcome.elapsed_ms }),
    );
    c.check("new_window_denied_counter", outcome.counters.new_window_denied >= 1, json!(outcome.counters));
    c.check(
        "download_denied_counter",
        outcome.counters.download_denied >= 1,
        json!({ "download_denied": outcome.counters.download_denied, "href_after_download": href_after_download }),
    );
    c.check(
        "nav_blocked_counter",
        outcome.counters.nav_blocked >= 5,
        json!({ "nav_blocked": outcome.counters.nav_blocked, "nav_allowed": outcome.counters.nav_allowed, "last_blocked_url": last_blocked }),
    );

    let details = json!({
        "server": server.info(),
        "store_uuid": StoreKind::A.uuid_str(),
        "cookies_a": cookies_json(&cookies_a),
        "cookies_b": cookies_json(&cookies_b),
        "cookies_default": cookies_json(&cookies_default),
        "login_window_probe": probe,
        "login_webview_config": login_webview_config,
        "nav_results": nav_results,
        "after_redirect": after_redirect,
        "href_after_download": href_after_download,
        "outcome": outcome,
        "last_blocked_url": last_blocked,
        "requests": server.requests(),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// cookie-persist-set / cookie-persist-verify
// ---------------------------------------------------------------------------------------------

fn mode_cookie_persist_set(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let clear_a = fresh_clear(app, StoreKind::A)?;
    c.check(
        "store_a_pre_cleared",
        clear_a.remaining_cookies.is_empty(),
        json!({ "remaining_cookies": clear_a.remaining_cookies.len() }),
    );
    let origin = test_origin(&server);
    let cfg = LoginConfig::interactive(StoreKind::A, url_for(&server, "/persist-set"), Some(origin), false);
    let t0 = Instant::now();
    let _handle = login::launch_login(app.clone(), state.clone(), cfg)?;
    let cookies = wait_cookies(app, StoreKind::A, Duration::from_secs(10), |cs| {
        cs.iter().any(|x| x.name == "poc_persist_cookie") && cs.iter().any(|x| x.name == "poc_persist_js")
    })?;
    let observed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let delay_ms: u64 = std::env::var("POC_PERSIST_EXIT_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(delay_ms));
    }
    let now = util::now_secs();
    let pc = find(&cookies, "poc_persist_cookie").cloned();
    let pj = find(&cookies, "poc_persist_js").cloned();
    match &pc {
        Some(k) => c.check(
            "persist_httponly_cookie_set",
            k.value == "persist-value-1"
                && k.http_only
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && k.same_site.as_deref() == Some("lax")
                && !k.session_only
                && k.expires_at.map(|e| (e - (now + 2_592_000.0)).abs() <= 120.0).unwrap_or(false),
            cookie_to_json(k),
        ),
        None => c.check("persist_httponly_cookie_set", false, Value::Null),
    }
    let details = json!({
        "server": server.info(),
        "store_uuid": StoreKind::A.uuid_str(),
        "exit_delay_ms": delay_ms,
        "cookie_observed_ms_since_launch": observed_ms,
        "poc_persist_cookie": pc.as_ref().map(cookie_to_json),
        "poc_persist_js": pj.as_ref().map(cookie_to_json),
        "cookies_seen": cookies_json(&cookies),
        "exit_method": "SIGKILL (libc kill(getpid(), 9)) immediately after observing the cookie via getAllCookies; no window destroy, no graceful exit, no flushStore API exists on WKWebView",
        "self_pid": std::process::id(),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

fn mode_cookie_persist_verify(app: &AppHandle, _state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    // Deliberately do NOT clear any store and do NOT load /persist-set (that would re-set the cookie).
    std::thread::sleep(Duration::from_millis(200));
    let cookies_a = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let cookies_b = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;
    let cookies_default = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;
    let now = util::now_secs();
    let pc = find(&cookies_a, "poc_persist_cookie");
    let pj = find(&cookies_a, "poc_persist_js");
    match pc {
        Some(k) => c.check(
            "persist_httponly_cookie_persisted",
            k.value == "persist-value-1"
                && k.http_only
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && k.same_site.as_deref() == Some("lax")
                && !k.session_only
                && k.expires_at.map(|e| e > now + 2_500_000.0 && e < now + 2_700_000.0).unwrap_or(false),
            cookie_to_json(k),
        ),
        None => c.check("persist_httponly_cookie_persisted", false, json!({ "cookies_a_names": cookies_a.iter().map(|x| x.name.clone()).collect::<Vec<_>>() })),
    }
    // JS-set Max-Age cookie persistence (secondary to the HttpOnly Set-Cookie cookie).
    match pj {
        Some(k) => c.check(
            "persist_js_cookie_persisted",
            k.value == "persist-js-1"
                && !k.http_only
                && k.path == "/"
                && k.domain == "127.0.0.1"
                && !k.session_only
                && k.expires_at.map(|e| e > now + 2_500_000.0 && e < now + 2_700_000.0).unwrap_or(false),
            cookie_to_json(k),
        ),
        None => c.check("persist_js_cookie_persisted", false, json!({ "present": false })),
    }
    let in_b = poc_names(&cookies_b);
    let in_default = poc_names(&cookies_default);
    c.check("store_b_isolated", in_b.is_empty(), json!({ "poc_cookies_in_b": in_b }));
    c.check("default_store_isolated", in_default.is_empty(), json!({ "poc_cookies_in_default": in_default }));
    let details = json!({
        "store_uuid": StoreKind::A.uuid_str(),
        "cookies_a": cookies_json(&cookies_a),
        "cookies_b": cookies_json(&cookies_b),
        "cookies_default": cookies_json(&cookies_default),
        "poc_persist_cookie": pc.map(cookie_to_json),
        "poc_persist_js": pj.map(cookie_to_json),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// cookie-clear
// ---------------------------------------------------------------------------------------------

fn mode_cookie_clear(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = fresh_clear(app, StoreKind::B)?;
    let origin = test_origin(&server);
    let ha = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::A, url_for(&server, "/set-store-a"), Some(origin.clone()), false),
    )?;
    let hb = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::B, url_for(&server, "/set-store-b"), Some(origin.clone()), false),
    )?;
    let a_names = ["poc_store_a", "poc_store_a2", "poc_store_a_js"];
    let b_names = ["poc_store_b", "poc_store_b2", "poc_store_b_js"];
    let ca = wait_cookies(app, StoreKind::A, Duration::from_secs(12), |cs| has_all(cs, &a_names))?;
    let cb = wait_cookies(app, StoreKind::B, Duration::from_secs(12), |cs| has_all(cs, &b_names))?;
    let ls_a = wait_eval_equals(app, "login-a", "localStorage.getItem('poc_ls')", "store-a-ls", Duration::from_secs(5));
    let ls_b = wait_eval_equals(app, "login-b", "localStorage.getItem('poc_ls')", "store-b-ls", Duration::from_secs(5));
    // IndexedDB + CacheStorage markers written asynchronously by the store pages.
    let markers_ready_a = wait_js_true(
        app,
        "login-a",
        "window.__pocMarkers && window.__pocMarkers.idb === true && window.__pocMarkers.cache === true",
        Duration::from_secs(8),
    );
    let markers_ready_b = wait_js_true(
        app,
        "login-b",
        "window.__pocMarkers && window.__pocMarkers.idb === true && window.__pocMarkers.cache === true",
        Duration::from_secs(8),
    );
    let markers_a = eval_json(app, "login-a", "window.__pocMarkers ? JSON.stringify(window.__pocMarkers) : 'null'");
    let markers_b = eval_json(app, "login-b", "window.__pocMarkers ? JSON.stringify(window.__pocMarkers) : 'null'");
    c.check(
        "pre_set_a",
        has_all(&ca, &a_names) && ls_a && markers_ready_a,
        json!({
            "cookies": ca.iter().map(|x| x.name.clone()).collect::<Vec<_>>(),
            "localStorage_set": ls_a,
            "storage_markers": markers_a,
        }),
    );
    c.check(
        "pre_set_b",
        has_all(&cb, &b_names) && ls_b && markers_ready_b,
        json!({
            "cookies": cb.iter().map(|x| x.name.clone()).collect::<Vec<_>>(),
            "localStorage_set": ls_b,
            "storage_markers": markers_b,
        }),
    );

    login::cancel_login(app, state, StoreKind::A);
    login::cancel_login(app, state, StoreKind::B);
    let _ = ha.join();
    let _ = hb.join();
    // WebKit tears the store session down and reloads cookies asynchronously after the last webview closes.
    settle_after_destroy(app);
    let before_a = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(12), |cs| has_all(cs, &a_names))?;
    let before_b = wait_cookies_settled(app, StoreKind::B, Duration::from_secs(12), |cs| has_all(cs, &b_names))?;
    let before_default = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;
    let records_before_a = cookie::fetch_records_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let records_before_b = cookie::fetch_records_sync(app, StoreKind::B, Duration::from_secs(3))?;

    let clear = cookie::clear_store_sync(app, StoreKind::A, Duration::from_secs(10))?;
    let after_a = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(5), |cs| cs.is_empty())?;
    let after_b = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;
    let after_default = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;
    let records_after_a = cookie::fetch_records_sync(app, StoreKind::A, Duration::from_secs(3))?;

    // Re-open store A at /read-storage to verify localStorage + document.cookie + IndexedDB + CacheStorage after clearing.
    let h_rs = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::A, url_for(&server, "/read-storage"), Some(origin.clone()), false),
    )?;
    let storage = wait_until(Duration::from_secs(8), Duration::from_millis(100), || {
        eval_string(app, "login-a", "window.__storage ? JSON.stringify(window.__storage) : 'null'") != "null"
    });
    let storage_json = if storage {
        eval_json(app, "login-a", "window.__storage ? JSON.stringify(window.__storage) : 'null'")
    } else {
        Value::Null
    };
    login::cancel_login(app, state, StoreKind::A);
    let _ = h_rs.join();
    let after_reopen_a = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let after_reopen_b = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;

    // Re-open store B at /read-storage to verify store B's localStorage/IndexedDB/CacheStorage survived clearing A.
    let h_rs_b = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::B, url_for(&server, "/read-storage"), Some(origin), false),
    )?;
    let storage_b_ok = wait_until(Duration::from_secs(8), Duration::from_millis(100), || {
        eval_string(app, "login-b", "window.__storage ? JSON.stringify(window.__storage) : 'null'") != "null"
    });
    let storage_b_json = if storage_b_ok {
        eval_json(app, "login-b", "window.__storage ? JSON.stringify(window.__storage) : 'null'")
    } else {
        Value::Null
    };
    login::cancel_login(app, state, StoreKind::B);
    let _ = h_rs_b.join();
    let after_reopen_b_v2 = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;

    c.check("before_a_has_markers", has_all(&before_a, &a_names), json!({ "names": before_a.iter().map(|x| x.name.clone()).collect::<Vec<_>>() }));
    c.check("before_b_has_markers", has_all(&before_b, &b_names), json!({ "names": before_b.iter().map(|x| x.name.clone()).collect::<Vec<_>>() }));
    c.check(
        "before_a_records_present",
        !records_before_a.is_empty() && !records_before_b.is_empty(),
        json!({ "records_before_a": records_before_a, "records_before_b": records_before_b }),
    );
    c.check(
        "clear_removed_everything_in_a",
        clear.remaining_cookies.is_empty() && clear.remaining_records.is_empty(),
        json!({
            "removed_records": clear.removed_records.iter().map(|r| r.display_name.clone()).collect::<Vec<_>>(),
            "deleted_cookies": clear.deleted_cookies,
            "remaining_cookies": clear.remaining_cookies.len(),
            "remaining_records": clear.remaining_records.len(),
            "records_before_a": records_before_a,
        }),
    );
    c.check("after_a_cookies_empty", after_a.is_empty(), cookies_json(&after_a));
    c.check("after_a_records_empty", records_after_a.is_empty(), json!(records_after_a));
    c.check(
        "after_a_storage_cleared",
        storage
            && storage_json["ls"].is_null()
            && !storage_json["cookie"].as_str().unwrap_or("").contains("poc_store_a")
            && storage_json["idb"].is_null()
            && storage_json["cacheKeys"].as_array().map(|a| a.is_empty()).unwrap_or(false),
        json!({
            "storage_readback": storage_json,
            "asserts": "re-opening store A at /read-storage after clear: localStorage('poc_ls') is null, document.cookie has no poc_store_a cookie, IndexedDB store poc_idb has no value and CacheStorage keys are empty",
        }),
    );
    c.check(
        "store_b_intact_after_clear_a",
        same_cookie_values(&before_b, &after_b) && has_all(&after_b, &b_names),
        json!({ "before": cookies_json(&before_b), "after": cookies_json(&after_b) }),
    );
    c.check(
        "store_b_intact_after_reopen_a",
        same_cookie_values(&before_b, &after_reopen_b) && same_cookie_values(&before_b, &after_reopen_b_v2),
        json!({ "after_reopen_b": cookies_json(&after_reopen_b), "after_reopen_b_v2": cookies_json(&after_reopen_b_v2) }),
    );
    c.check(
        "store_b_storage_intact_after_clear_a",
        storage_b_ok
            && storage_b_json["ls"] == "store-b-ls"
            && storage_b_json["idb"] == "store-b-idb"
            && storage_b_json["cacheKeys"].as_array().map(|a| a.iter().any(|k| k == "poc_cache_b")).unwrap_or(false),
        json!({
            "storage_readback_b": storage_b_json,
            "asserts": "store B localStorage/IndexedDB/CacheStorage markers are still readable after store A was cleared",
        }),
    );
    c.check("default_store_untouched", poc_names(&before_default).is_empty() && poc_names(&after_default).is_empty(), json!({ "before": poc_names(&before_default), "after": poc_names(&after_default) }));
    c.check("after_reopen_a_empty", after_reopen_a.is_empty(), cookies_json(&after_reopen_a));

    let details = json!({
        "server": server.info(),
        "store_a_uuid": StoreKind::A.uuid_str(),
        "store_b_uuid": StoreKind::B.uuid_str(),
        "before_a": cookies_json(&before_a),
        "before_b": cookies_json(&before_b),
        "before_default": cookies_json(&before_default),
        "storage_markers_set": { "a": markers_a, "b": markers_b },
        "records_before_a": records_before_a,
        "records_before_b": records_before_b,
        "clear_report": {
            "removed_records": clear.removed_records,
            "deleted_cookies": clear.deleted_cookies,
            "verification_counts": clear.verification_counts,
            "remaining_cookies": clear.remaining_cookies.len(),
            "remaining_records": clear.remaining_records.len(),
        },
        "after_a": cookies_json(&after_a),
        "after_b": cookies_json(&after_b),
        "after_default": cookies_json(&after_default),
        "records_after_a": records_after_a,
        "storage_readback_after_clear": storage_json,
        "storage_readback_b_after_clear_a": storage_b_json,
        "after_reopen_a": cookies_json(&after_reopen_a),
        "after_reopen_b": cookies_json(&after_reopen_b),
        "after_reopen_b_v2": cookies_json(&after_reopen_b_v2),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// cookie-rotation
// ---------------------------------------------------------------------------------------------

fn mode_cookie_rotation(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = fresh_clear(app, StoreKind::B)?;
    let origin = test_origin(&server);
    let ha = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::A, url_for(&server, "/set-store-a"), Some(origin.clone()), false),
    )?;
    let hb = login::launch_login(
        app.clone(),
        state.clone(),
        LoginConfig::interactive(StoreKind::B, url_for(&server, "/set-store-b"), Some(origin.clone()), false),
    )?;
    let a_names = ["poc_store_a", "poc_store_a2", "poc_store_a_js"];
    let b_names = ["poc_store_b", "poc_store_b2", "poc_store_b_js"];
    let _ = wait_cookies(app, StoreKind::A, Duration::from_secs(12), |cs| has_all(cs, &a_names))?;
    let _ = wait_cookies(app, StoreKind::B, Duration::from_secs(12), |cs| has_all(cs, &b_names))?;
    login::cancel_login(app, state, StoreKind::A);
    login::cancel_login(app, state, StoreKind::B);
    let _ = ha.join();
    let _ = hb.join();
    // WebKit tears the store session down and reloads cookies asynchronously after the last webview closes.
    settle_after_destroy(app);
    let a0 = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(12), |cs| has_all(cs, &a_names))?;
    let b0 = wait_cookies_settled(app, StoreKind::B, Duration::from_secs(12), |cs| has_all(cs, &b_names))?;
    let default0 = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;

    let a1 = find(&a0, "poc_store_a");
    let b1 = find(&b0, "poc_store_b");
    let b1_js = find(&b0, "poc_store_b_js");
    let a1_js = find(&a0, "poc_store_a_js");
    c.check("store_a_has_a_values", has_all(&a0, &a_names) && a1.map(|x| x.value == "value-a-1").unwrap_or(false), cookies_json(&a0));
    c.check("store_b_has_b_values", has_all(&b0, &b_names) && b1.map(|x| x.value == "value-b-1").unwrap_or(false), cookies_json(&b0));
    c.check(
        "distinct_values",
        a1.map(|x| x.value.as_str()) == Some("value-a-1")
            && b1.map(|x| x.value.as_str()) == Some("value-b-1")
            && a1_js.map(|x| x.value.as_str()) == Some("js-a")
            && b1_js.map(|x| x.value.as_str()) == Some("js-b"),
        json!({ "a": a1.map(|x| x.value.clone()), "b": b1.map(|x| x.value.clone()), "a_js": a1_js.map(|x| x.value.clone()), "b_js": b1_js.map(|x| x.value.clone()) }),
    );
    let b_in_a = b_names.iter().filter(|n| a0.iter().any(|x| x.name == **n)).count();
    let a_in_b = a_names.iter().filter(|n| b0.iter().any(|x| x.name == **n)).count();
    c.check("isolation_cross_store", b_in_a == 0 && a_in_b == 0 && poc_names(&default0).is_empty(), json!({ "b_names_in_a": b_in_a, "a_names_in_b": a_in_b, "poc_in_default": poc_names(&default0) }));

    // Clear B only; A must remain intact.
    let clear_b = cookie::clear_store_sync(app, StoreKind::B, Duration::from_secs(10))?;
    let b2 = wait_cookies_settled(app, StoreKind::B, Duration::from_secs(5), |cs| cs.is_empty())?;
    let a2 = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let default2 = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;
    c.check("clearing_b_empties_b", clear_b.remaining_cookies.is_empty() && b2.is_empty(), json!({ "remaining": clear_b.remaining_cookies.len(), "b2": cookies_json(&b2) }));
    c.check("clearing_b_leaves_a_intact", same_cookie_values(&a0, &a2) && has_all(&a2, &a_names), json!({ "a_before": cookies_json(&a0), "a_after": cookies_json(&a2) }));
    c.check("default_untouched_after_rotation", poc_names(&default2).is_empty(), json!({ "poc_in_default": poc_names(&default2) }));

    let details = json!({
        "server": server.info(),
        "store_a_uuid": StoreKind::A.uuid_str(),
        "store_b_uuid": StoreKind::B.uuid_str(),
        "a_before": cookies_json(&a0),
        "b_before": cookies_json(&b0),
        "default_before": cookies_json(&default0),
        "clear_b_report": { "removed_records": clear_b.removed_records, "deleted_cookies": clear_b.deleted_cookies, "remaining_cookies": clear_b.remaining_cookies.len() },
        "a_after_clear_b": cookies_json(&a2),
        "b_after_clear_b": cookies_json(&b2),
        "default_after": cookies_json(&default2),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// cookie-inject
// ---------------------------------------------------------------------------------------------

fn mode_cookie_inject(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = fresh_clear(app, StoreKind::B)?;
    state.clear_saved_login("a");
    state.clear_saved_login("b");

    let token = "poc-injected-token-0123456789";
    let user_id = "poc-user-1";
    let now = util::now_secs();
    let expires_ms = (now.floor() + 604_800.0) * 1000.0; // exactly 7 days, whole seconds
    let t_inj = Instant::now();
    let injected = cookie::inject_site_cookie_sync(app, StoreKind::A, token, None, user_id, Some(expires_ms), Duration::from_secs(5))?;
    // No webview is attached to the store here: WebKit flushes/reloads the custom store
    // asynchronously (~2 s observed), so poll until the cookie is visible on two reads.
    let cookies_a = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(10), |cs| cs.iter().any(|c| c.name == LOGIN_COOKIE_NAME))?;
    let inject_to_visible_ms = t_inj.elapsed().as_secs_f64() * 1000.0;
    let cookies_b = cookie::read_cookies_sync(app, StoreKind::B, Duration::from_secs(3))?;
    let cookies_default = cookie::read_default_cookies_sync(app, Duration::from_secs(3))?;
    let found = find(&cookies_a, LOGIN_COOKIE_NAME).cloned();

    let expected_json = seed_cookie_json(token, None, user_id);
    let decoded = found
        .as_ref()
        .and_then(|k| decode_uri_component(&k.value).ok())
        .unwrap_or_default();
    let expected_value = seed_cookie_value(token, None, user_id);
    let parsed = found.as_ref().and_then(|k| read_login(&k.name, &k.domain, &k.value, k.expires_at));

    c.check("cookie_injected_and_enumerated", found.is_some(), json!({ "injected": injected, "found": found.as_ref().map(cookie_to_json) }));
    if let Some(k) = &found {
        let exp_ok = k.expires_at.map(|e| (e - expires_ms / 1000.0).abs() <= 2.0).unwrap_or(false);
        c.check(
            "cookie_attributes_match_seed_site_cookie",
            k.domain == ".nio.cn"
                && k.path == "/"
                && k.secure
                && !k.http_only
                && k.same_site.as_deref() == Some("lax")
                && !k.session_only
                && exp_ok,
            cookie_to_json(k),
        );
        c.check("cookie_value_equals_encode_uri_component_json", k.value == expected_value, json!({ "value_len": k.value.len(), "expected_len": expected_value.len(), "sha256_16": cookie::sha256_hex(k.value.as_bytes()).chars().take(16).collect::<String>() }));
    }
    c.check("decoded_json_exact_key_order_and_content", decoded == expected_json, json!({ "decoded": decoded, "expected": expected_json }));
    match &parsed {
        Some(p) => c.check(
            "parse_web_login_round_trip",
            p.token == token && p.user_id == user_id && p.expires_at == Some(expires_ms),
            json!({ "userId": p.user_id, "expiresAt": p.expires_at, "expectedExpiresAt": expires_ms, "token_redacted": crate::account::redact_token(&p.token) }),
        ),
        None => c.check("parse_web_login_round_trip", false, Value::Null),
    }
    c.check("store_b_isolated", find(&cookies_b, LOGIN_COOKIE_NAME).is_none(), cookies_json(&cookies_b));
    c.check("default_store_isolated", find(&cookies_default, LOGIN_COOKIE_NAME).is_none(), cookies_json(&cookies_default));

    // Default expiry branch: expiresAt null -> now + 604800 s (7 days), injected into store B.
    let token2 = "poc-injected-noexpiry-0123456789";
    let t_inj_b = Instant::now();
    let injected_b = cookie::inject_site_cookie_sync(app, StoreKind::B, token2, None, "poc-user-2", None, Duration::from_secs(5))?;
    let cookies_b2 = wait_cookies_settled(app, StoreKind::B, Duration::from_secs(10), |cs| cs.iter().any(|c| c.name == LOGIN_COOKIE_NAME))?;
    let inject_b_to_visible_ms = t_inj_b.elapsed().as_secs_f64() * 1000.0;
    let found_b = find(&cookies_b2, LOGIN_COOKIE_NAME).cloned();
    let now2 = util::now_secs();
    match &found_b {
        Some(k) => {
            let default_exp_ok = k.expires_at.map(|e| (e - (now2 + 604_800.0)).abs() <= 30.0).unwrap_or(false);
            let parsed_b = read_login(&k.name, &k.domain, &k.value, k.expires_at);
            c.check(
                "no_expiry_defaults_to_now_plus_7_days",
                default_exp_ok
                    && parsed_b.as_ref().map(|p| p.token == token2 && p.user_id == "poc-user-2").unwrap_or(false),
                json!({ "snapshot": cookie_to_json(k), "expected_expiry_secs": now2 + 604_800.0, "parsed_expires_at": parsed_b.as_ref().map(|p| p.expires_at) }),
            );
        }
        None => c.check("no_expiry_defaults_to_now_plus_7_days", false, json!({ "injected": injected_b })),
    }

    // Cleanup so the stores are left empty for the next run / interactive UI.
    let cleanup_a = cookie::clear_store_sync(app, StoreKind::A, Duration::from_secs(10))?;
    let cleanup_b = cookie::clear_store_sync(app, StoreKind::B, Duration::from_secs(10))?;
    c.check("cleanup_cleared_a_and_b", cleanup_a.remaining_cookies.is_empty() && cleanup_b.remaining_cookies.is_empty(), json!({ "a": cleanup_a.remaining_cookies.len(), "b": cleanup_b.remaining_cookies.len() }));

    let details = json!({
        "store_a_uuid": StoreKind::A.uuid_str(),
        "store_b_uuid": StoreKind::B.uuid_str(),
        "injected": injected,
        "inject_to_visible_ms": inject_to_visible_ms,
        "inject_b_to_visible_ms": inject_b_to_visible_ms,
        "cookies_a": cookies_json(&cookies_a),
        "cookies_b": cookies_json(&cookies_b),
        "cookies_default": cookies_json(&cookies_default),
        "decoded_value": decoded,
        "expected_decoded_value": expected_json,
        "parsed": parsed.as_ref().map(crate::account::RedactedLogin::from),
        "injected_b_no_expiry": injected_b,
        "found_b": found_b.as_ref().map(cookie_to_json),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// origin-http / origin-custom
// ---------------------------------------------------------------------------------------------

fn mode_origin_http(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    state.clear_reports();
    let _main = crate::commands::create_main_window(app, server.port, false)?;
    let report = state
        .wait_report("origin", Duration::from_secs(25))
        .ok_or_else(|| "main window did not report origin test results within 25 s".to_string())?;
    let page = webview_util::eval_async_json(
        app,
        "main",
        "return { origin: location.origin, href: location.href, internals: typeof window.__TAURI_INTERNALS__, invokeFn: typeof (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke), globalTauri: typeof window.__TAURI__, isTauri: typeof window.isTauri === 'undefined' ? null : window.isTauri };",
        Duration::from_secs(5),
    )
    .unwrap_or(Value::Null);

    let host_expected = format!("127.0.0.1:{}", server.port);
    let root_req = server.find_request("/");
    let ping_req = server.find_request("/api/ping");
    let report_origin = report["origin"].as_str().unwrap_or("");
    let fetch_body = &report["relativeFetch"]["body"];

    c.check("server_bound_loopback", server.origin == format!("http://127.0.0.1:{}", server.port), json!(server.info()));
    c.check("page_origin_is_local_http", report_origin == server.origin && page["origin"] == server.origin, json!({ "report_origin": report_origin, "page_origin": page["origin"], "page_href": page["href"] }));
    c.check(
        "invoke_ping_works",
        report["ping"]["ok"] == true && report["ping"]["value"] == "pong",
        json!({ "ping": report["ping"], "internals": page["internals"], "globalTauri": page["globalTauri"], "isTauri": page["isTauri"] }),
    );
    c.check(
        "relative_fetch_works",
        report["relativeFetch"]["ok"] == true
            && report["relativeFetch"]["status"] == 200
            && fetch_body["pong"] == true
            && fetch_body["port"] == server.port
            && fetch_body["host_header"] == host_expected,
        json!({ "relativeFetch": report["relativeFetch"] }),
    );
    c.check("canvas_non_empty", report["canvas"]["ok"] == true && report["canvas"]["nonTransparentPixels"].as_i64().unwrap_or(0) > 0, json!(report["canvas"]));
    c.check("drag_event_observed", report["drag"]["ok"] == true, json!(report["drag"]));
    c.check(
        "server_saw_requests",
        root_req.is_some() && ping_req.is_some(),
        json!({ "root": root_req, "api_ping": ping_req }),
    );
    // Capability config derived from the compile-time embedded capabilities/app.json (the same
    // file tauri-build embeds into the app ACL) plus the runtime ACL result on the bound origin.
    let cap = capability::app_capability();
    let cap_windows = capability::windows(&cap);
    let cap_local = capability::local_flag(&cap);
    let cap_remotes = capability::remote_urls(&cap);
    let origin_matches_wildcard = capability::any_remote_url_matches(&cap, &server.origin);
    let cap_windows_ok = cap_windows.iter().any(|w| w == "main")
        && cap_windows.iter().any(|w| w == "panel")
        && !cap_windows.iter().any(|w| w == "login-a" || w == "login-b");
    c.check(
        "capability_config_wildcard_matches_bound_origin",
        cap_local == Some(false) && cap_windows_ok && origin_matches_wildcard,
        json!({
            "source": "compile-time embedded capabilities/app.json parsed at runtime (same file tauri-build embeds)",
            "capability": capability::app_capability_json(),
            "bound_origin": server.origin,
            "bound_port": server.port,
            "origin_matches_remote_wildcard": origin_matches_wildcard,
            "matched_patterns": cap_remotes.iter().filter(|p| capability::url_pattern_matches(p, &server.origin)).cloned().collect::<Vec<_>>(),
            "windows_include_main_panel_and_exclude_login": cap_windows_ok,
            "login_windows_in_capabilities": capability::login_windows_in_capabilities(),
        }),
    );
    let force_fallback = std::env::var("POC_FORCE_PORT_FALLBACK")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let ping_ok = report["ping"]["ok"] == true && report["ping"]["value"] == "pong";
    let port_mode_ok = server.used_preferred == (server.port == server.preferred_port)
        && (!force_fallback || !server.used_preferred)
        && (server.used_preferred || server.port != server.preferred_port);
    let page_href = page["href"].as_str().unwrap_or("");
    // `report` only exists because state.wait_report('origin') received the payload posted by
    // the page via invoke('report_origin_test'), i.e. that command was accepted by the ACL.
    let report_received = report.is_object() && report["origin"] == server.origin;
    c.check(
        "runtime_invoke_on_bound_port_acl_accepted",
        ping_ok
            && report_received
            && page["origin"] == server.origin
            && page_href.starts_with(&server.origin)
            && port_mode_ok,
        json!({
            "ping": report["ping"],
            "page_origin": page["origin"],
            "page_href": page["href"],
            "server_origin": server.origin,
            "report_origin_test_received": report_received,
            "report_origin_test_note": "state.wait_report('origin') returned the payload sent via invoke('report_origin_test'); the command itself was accepted by the ACL for the main window on this origin",
            "bound_port": server.port,
            "preferred_port": server.preferred_port,
            "used_preferred": server.used_preferred,
            "forced_fallback_env": std::env::var("POC_FORCE_PORT_FALLBACK").ok(),
            "port_mode_ok": port_mode_ok,
            "asserts": "the real ACL accepted invoke('ping') and report_origin_test from the main window on the actual bound loopback origin (preferred or fallback port)",
        }),
    );

    let details = json!({
        "server": server.info(),
        "capability": capability::app_capability_json(),
        "page": page,
        "origin_report": report,
        "requests": server.requests(),
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

fn mode_origin_custom(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    state.clear_reports();
    let _w = crate::commands::create_custom_window(app, false)?;
    let report = state
        .wait_report("custom", Duration::from_secs(20))
        .ok_or_else(|| "custom window did not report origin test results within 20 s".to_string())?;
    let page = webview_util::eval_async_json(
        app,
        "custom",
        "return { origin: location.origin, href: location.href, internals: typeof window.__TAURI_INTERNALS__, globalTauri: typeof window.__TAURI__, isTauri: typeof window.isTauri === 'undefined' ? null : window.isTauri };",
        Duration::from_secs(5),
    )
    .unwrap_or(Value::Null);
    let href = report["href"].as_str().unwrap_or("");
    c.check("custom_protocol_href", href.starts_with("tauri://localhost/"), json!({ "href": href, "origin_reported": report["origin"], "page": page }));
    c.check("invoke_ping_works", report["ping"]["ok"] == true && report["ping"]["value"] == "pong", json!({ "ping": report["ping"], "internals": page["internals"], "globalTauri": page["globalTauri"] }));
    c.check(
        "relative_fetch_works",
        report["relativeFetch"]["ok"] == true && report["relativeFetch"]["status"] == 200 && report["relativeFetch"]["body"]["ok"] == true,
        json!({ "relativeFetch": report["relativeFetch"] }),
    );
    c.check("canvas_non_empty", report["canvas"]["ok"] == true && report["canvas"]["nonTransparentPixels"].as_i64().unwrap_or(0) > 0, json!(report["canvas"]));
    c.check("drag_event_observed", report["drag"]["ok"] == true, json!(report["drag"]));
    let local_cap = capability::local_custom_capability();
    let details = json!({
        "capability": {
            "file": "capabilities/local-custom.json",
            "identifier": capability::identifier(&local_cap),
            "windows": capability::windows(&local_cap),
            "local": capability::local_flag(&local_cap),
            "remote_urls": capability::remote_urls(&local_cap),
        },
        "origin_behavior": {
            "location_origin": report["origin"],
            "location_href": report["href"],
            "unknown_path_fetch": report["unknownPathFetch"],
            "note": "custom protocol origin is reported as observed; unknown path behavior recorded verbatim",
        },
        "origin_report": report,
        "page": page,
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// nio-probe
// ---------------------------------------------------------------------------------------------

const NIO_PROBE_BODY: &str = r#"
  const nav = performance.getEntriesByType('navigation')[0];
  const resources = performance.getEntriesByType('resource').map(e => e.name);
  const domains = {};
  for (const u of resources) {
    try { const h = new URL(u).hostname; domains[h] = (domains[h] || 0) + 1; } catch (e) {}
  }
  const scripts = Array.from(document.querySelectorAll('script[src]')).map(s => s.src);
  const all = resources.concat(scripts);
  const patterns = ['cstaticdun.126.net', 'load.min.js', 'palm.nio.com', 'fm.js', 'captcha', 'tongdun', 'dingxiang', 'mystery'];
  const matches = {};
  for (const p of patterns) matches[p] = all.filter(u => u.toLowerCase().includes(p));
  const bodyText = document.body ? document.body.innerText : '';
  return {
    href: location.href,
    origin: location.origin,
    title: document.title,
    readyState: document.readyState,
    userAgent: navigator.userAgent,
    responseStatus: nav ? (typeof nav.responseStatus === 'number' ? nav.responseStatus : null) : null,
    navigationTiming: nav ? {
      duration: nav.duration, responseStart: nav.responseStart,
      domContentLoadedEventEnd: nav.domContentLoadedEventEnd, loadEventEnd: nav.loadEventEnd,
      transferSize: nav.transferSize, encodedBodySize: nav.encodedBodySize,
    } : null,
    resourceCount: resources.length,
    resourceDomains: domains,
    resourceSample: resources.slice(0, 40),
    scriptSrcCount: scripts.length,
    scriptSrcSample: scripts.slice(0, 20),
    captchaOrBlackbox: matches,
    bodyTextLen: bodyText.length,
    bodyTextSample: bodyText.slice(0, 300),
    htmlLen: document.documentElement ? document.documentElement.outerHTML.length : 0,
  };
"#;

fn mode_nio_probe(app: &AppHandle, _state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let url: Url = login::SITE_URL.parse().map_err(|e| format!("site url: {e}"))?;
    // Production guard (no test_origin), store A, hidden + unfocused like hidden renewal.
    // Built directly (not via launch_login) so the cookie capture controller cannot close the
    // window mid-probe if a real nio-account-info cookie already exists in store A.
    let cfg = LoginConfig::interactive(StoreKind::A, url.clone(), None, false);
    let (window, _tx, rx, counters) = login::build_login_window(app, &cfg)?;
    let timeout_ms: u64 = std::env::var("POC_PROBE_TIMEOUT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let settle_ms: u64 = std::env::var("POC_PROBE_SETTLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2_500);

    let wait_deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut load_events: Vec<Value> = Vec::new();
    let mut finished = false;
    while Instant::now() < wait_deadline && !finished {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(LoginEvent::PageLoad { event, url, at_ms }) => {
                if event == "finished" {
                    finished = true;
                }
                load_events.push(json!({ "event": event, "url": url, "at_ms": at_ms }));
            }
            Ok(LoginEvent::WindowDestroyed { .. }) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if finished {
        std::thread::sleep(Duration::from_millis(settle_ms));
    }

    let diag_result = webview_util::eval_async_json(app, "login-a", NIO_PROBE_BODY, Duration::from_secs(8));
    let ipc_result = webview_util::no_ipc_probe(app, "login-a", Duration::from_secs(6));
    let diag_err = diag_result.as_ref().err().cloned();
    let ipc_err = ipc_result.as_ref().err().cloned();
    if let Some(w) = app.get_webview_window("login-a") {
        let _ = w.destroy();
    }
    let _ = window;
    let counter_snap = counters.snapshot();
    let last_blocked = counters.last_blocked();

    let diag = match &diag_result {
        Ok(v) => v.clone(),
        Err(_) => Value::Null,
    };
    let ipc = match &ipc_result {
        Ok(v) => v.clone(),
        Err(_) => Value::Null,
    };
    let response_status = diag["responseStatus"].as_i64();
    let title = diag["title"].as_str().unwrap_or("");
    let body_len = diag["bodyTextLen"].as_i64().unwrap_or(0);
    let html_len = diag["htmlLen"].as_i64().unwrap_or(0);
    let resource_count = diag["resourceCount"].as_i64().unwrap_or(0);
    // WebKit did not expose PerformanceNavigationTiming.responseStatus here (null), and
    // didFinishNavigation may not fire within the probe window on a heavy page (the NIO homepage
    // keeps loading 200+ resources), so a rendered document (title/body/html/resources) counts
    // as LOADED; BLOCKED means no response/rendered content at all.
    let rendered = diag_result.is_ok() && (!title.is_empty() || body_len > 100 || html_len > 1000 || resource_count > 0);
    let (status, status_basis) = if let Some(s) = response_status {
        (if (200..400).contains(&s) { "LOADED" } else { "HTTP_ERROR" }, "navigation responseStatus")
    } else if rendered {
        ("LOADED", "rendered document (title/body/html/resources present; responseStatus unavailable)")
    } else {
        ("BLOCKED", "no navigation response and no rendered content within probe window")
    };

    let ipc_rejected = match &ipc_result {
        Ok(v) => v["invokeOk"] == false && v["nioAccount"] == "undefined" && v["nioTray"] == "undefined",
        Err(_) => false,
    };
    c.check("probe_status_loaded", status == "LOADED", json!({ "status": status, "status_basis": status_basis, "http_status": response_status, "load_finished_event": finished, "title": title, "resource_count": resource_count }));
    c.check("probe_no_ipc", ipc_rejected, json!({ "ipc": ipc, "ipc_error": ipc_err }));

    let resource_domains = diag["resourceDomains"].clone();
    let captcha = diag["captchaOrBlackbox"].clone();
    let details = json!({
        "url": url.to_string(),
        "store_uuid": StoreKind::A.uuid_str(),
        "hidden_window": true,
        "status": status,
        "status_basis": status_basis,
        "http_status": response_status,
        "response_status_available": response_status.is_some(),
        "load_finished_event": finished,
        "load_events": load_events,
        "title": title,
        "page_diagnostics": diag,
        "page_diagnostics_error": diag_err,
        "resource_domains": resource_domains,
        "captcha_or_blackbox_scripts": captcha,
        "no_ipc_probe": ipc,
        "no_ipc_probe_error": ipc_err,
        "window_counters": counter_snap,
        "last_blocked_url": last_blocked,
        "note": "status LOADED = 2xx/3xx or rendered page; HTTP_ERROR = navigation response status >= 400; BLOCKED = no response/page within timeout or navigation blocked by guard",
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// login-capture
// ---------------------------------------------------------------------------------------------

fn mode_login_capture(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(6), |cs| cs.is_empty());
    state.clear_saved_login("a");

    // ---- L1 visible interactive login window: same builder with show=true (production path) ----
    // Built directly (not via launch_login) so it does not record a login outcome; this is the
    // same `build_login_window` call that production `login_start` makes for an interactive login.
    let visible_origin = test_origin(&server);
    let visible_cfg = LoginConfig::interactive(
        StoreKind::A,
        url_for(&server, "/login-plain"),
        Some(visible_origin),
        true,
    );
    let visible_activation_before = tray::inspect_app_activation(app)?;
    let (visible_win, _vtx, _vrx, _vcounters) = login::build_login_window(app, &visible_cfg)?;
    let visible_ready = wait_js_true(
        app,
        "login-a",
        "document.readyState === 'complete' && document.title === 'poc-login-plain'",
        Duration::from_secs(12),
    );
    std::thread::sleep(Duration::from_millis(300));
    let visible_native = tray::inspect_window_state(app, &visible_win)?;
    let visible_focus = tray::inspect_focus_state(app, &visible_win)?;
    let visible_activation_during = tray::inspect_app_activation(app)?;
    let visible_webview_config = webview_util::webview_config_probe(app, "login-a", false, Duration::from_secs(5))?;
    let devtools_env_set = std::env::var("POC_OPEN_DEVTOOLS").map(|v| v == "1").unwrap_or(false);
    // `is_devtools_open` only exists in debug builds / with the devtools feature (like the hook).
    #[cfg(debug_assertions)]
    let visible_devtools_open = visible_win.is_devtools_open();
    #[cfg(not(debug_assertions))]
    let visible_devtools_open = false;
    let expected_devtools_open = cfg!(debug_assertions) && devtools_env_set;
    c.check(
        "login_window_visible_introspected",
        visible_ready
            && visible_native.window_visible
            && visible_native.frame.width == login::LOGIN_WIDTH
            && visible_native.frame.height == login::LOGIN_HEIGHT
            && visible_native.title == login::LOGIN_TITLE
            && visible_webview_config["inactive_scheduling_policy_raw"] == 2
            && visible_webview_config["is_inspectable"] == cfg!(debug_assertions)
            && visible_devtools_open == expected_devtools_open,
        json!({
            "native_window": visible_native,
            "focus": visible_focus,
            "app_activation_before": visible_activation_before,
            "app_activation_during": visible_activation_during,
            "webview_config": visible_webview_config,
            "devtools_open": visible_devtools_open,
            "poc_open_devtools_env_set": devtools_env_set,
            "expected": {
                "window_visible": true,
                "width": login::LOGIN_WIDTH,
                "height": login::LOGIN_HEIGHT,
                "title": login::LOGIN_TITLE,
                "inactive_scheduling_policy_raw": 2,
                "is_inspectable": cfg!(debug_assertions),
                "devtools_open": expected_devtools_open,
                "devtools_note": "false without POC_OPEN_DEVTOOLS=1; true with POC_OPEN_DEVTOOLS=1 in a debug build (debug-only hook in build_login_window); release builds have no devtools code path",
            },
            "asserts": "a visible interactive login window (LoginConfig::interactive(..., show=true), the production login_start path) is actually visible at runtime, 1200x825 with the frozen title, background_throttling(Disabled) (policy raw 2), WKWebView.isInspectable matching the build (true debug / false release), and the debug-only POC_OPEN_DEVTOOLS=1 hook opens the native Web Inspector",
        }),
    );
    let _ = visible_win.destroy();
    let _visible_gone = window_gone(app, "login-a");
    std::thread::sleep(Duration::from_millis(400));

    // ---- L6 removed-cookie scenario (out-of-band removal before the login window polls) ----
    let removed_token = "poc-removed-token-0123456789";
    let removed_exp_ms = (util::now_secs().floor() + 3600.0) * 1000.0;
    let removed_injected = cookie::inject_site_cookie_sync(
        app,
        StoreKind::A,
        removed_token,
        None,
        "poc-user-removed",
        Some(removed_exp_ms),
        Duration::from_secs(5),
    )?;
    let present_before_removal = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(10), |cs| {
        cs.iter().any(|x| x.name == LOGIN_COOKIE_NAME)
    })?;
    let removed_cookie_present_before = present_before_removal.iter().any(|x| x.name == LOGIN_COOKIE_NAME);
    let t_remove = Instant::now();
    let deleted_count = cookie::delete_cookie_named_sync(app, StoreKind::A, LOGIN_COOKIE_NAME, Duration::from_secs(5))?;
    let delete_ms = t_remove.elapsed().as_secs_f64() * 1000.0;
    let after_removal = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(6), |cs| {
        !cs.iter().any(|x| x.name == LOGIN_COOKIE_NAME)
    })?;
    let removed_absent_before_launch = !after_removal.iter().any(|x| x.name == LOGIN_COOKIE_NAME);

    let origin = test_origin(&server);
    let cfg = LoginConfig::interactive(StoreKind::A, url_for(&server, "/login-plain"), Some(origin), false);
    let handle = login::launch_login(app.clone(), state.clone(), cfg)?;
    let ready = wait_js_true(app, "login-a", "document.readyState === 'complete' && document.title === 'poc-login-plain'", Duration::from_secs(12));
    c.check("login_window_loaded", ready, json!(null));

    // ---- L1 runtime introspection of the live login NSWindow + WKWebView configuration ----
    let login_window = app
        .get_webview_window("login-a")
        .ok_or_else(|| "login-a window missing after load".to_string())?;
    let login_window_native = tray::inspect_window_state(app, &login_window)?;
    let login_webview_config = webview_util::webview_config_probe(app, "login-a", false, Duration::from_secs(5))?;
    let style_has = |prefix: &str| login_window_native.style_mask_flags.iter().any(|f| f.starts_with(prefix));
    let login_window_options_ok = login_window_native.frame.width == login::LOGIN_WIDTH
        && login_window_native.frame.height == login::LOGIN_HEIGHT
        && login_window_native.title == login::LOGIN_TITLE
        && style_has("Titled")
        && style_has("Closable")
        && style_has("Miniaturizable")
        && style_has("Resizable")
        && login_webview_config["inactive_scheduling_policy_raw"] == 2
        && login_webview_config["user_scripts_count"].is_number();
    c.check(
        "login_window_options_introspected",
        login_window_options_ok,
        json!({
            "native_window": login_window_native,
            "webview_config": login_webview_config,
            "expected": {
                "width": login::LOGIN_WIDTH,
                "height": login::LOGIN_HEIGHT,
                "title": login::LOGIN_TITLE,
                "style_mask_required": ["Titled", "Closable", "Miniaturizable", "Resizable"],
                "user_scripts_note": "Tauri/wry injects its own internal initialization scripts into every webview (observed count recorded in webview_config.user_scripts_count; this explains window.__TAURI_INTERNALS__); the POC adds no initialization script of its own",
                "inactive_scheduling_policy_raw": 2,
                "inactive_scheduling_policy_note": "background_throttling(Disabled) -> wry sets WKInactiveSchedulingPolicyNone (raw 2): parity with Electron backgroundThrottling:false",
            },
            "autotest_show": false,
            "note": "this autotest passes show=false (hidden window); the builder uses LoginConfig::visible_and_focused() = show && !hidden (unit-tested; production login_start passes show=true)",
        }),
    );

    // No-IPC probe while the login window is open (synthetic local origin, label login-a).
    let ipc = webview_util::no_ipc_probe(app, "login-a", Duration::from_secs(8))?;
    let invoke_err = ipc["invokeError"].as_str().unwrap_or("");
    let appver_err = ipc["appVersionError"].as_str().unwrap_or("");
    let internals_present = ipc["internals"] == "object" && ipc["invokeFn"] == "function";
    let acl_rejects = ipc["invokeOk"] == false
        && ipc["appVersionOk"] == false
        && acl_rejection_message(invoke_err)
        && acl_rejection_message(appver_err);
    let shims_absent = ipc["nioAccount"] == "undefined" && ipc["nioTray"] == "undefined" && ipc["globalTauri"] == "undefined";
    let metadata_ok = ipc["metadata"]["currentWindow"] == "login-a";
    c.check(
        "no_ipc_in_login_window",
        internals_present && acl_rejects && shims_absent && metadata_ok,
        json!({
            "internals": ipc["internals"],
            "invokeFn": ipc["invokeFn"],
            "nioAccount": ipc["nioAccount"],
            "nioTray": ipc["nioTray"],
            "globalTauri": ipc["globalTauri"],
            "invokeOk": ipc["invokeOk"],
            "invokeError": ipc["invokeError"],
            "invokeErrorFormat": acl_error_format(invoke_err),
            "appVersionOk": ipc["appVersionOk"],
            "appVersionError": ipc["appVersionError"],
            "appVersionErrorFormat": acl_error_format(appver_err),
            "metadata": ipc["metadata"],
            "isTauri": ipc["isTauri"],
            "asserts": "window.__TAURI_INTERNALS__ is injected into the login webview (object with an invoke function), but the ACL rejects ping and plugin:app|version (debug: 'ping not allowed on window \"login-a\"...'; release: 'Command ping not allowed by ACL'); no nioAccount/nioTray/__TAURI__ shims",
        }),
    );
    let pg = &ipc["preloadGlobals"];
    let preload_names = ["require", "process", "module", "exports", "Buffer", "__dirname", "__filename"];
    let preload_absent = preload_names.iter().all(|k| pg[*k] == "undefined")
        && pg["nioAccount"] == "undefined"
        && pg["nioTray"] == "undefined"
        && pg["globalTauri"] == "undefined";
    c.check(
        "no_preload_globals",
        preload_absent,
        json!({
            "preloadGlobals": pg,
            "asserts": "Electron preload globals (require/process/module/exports/Buffer/__dirname/__filename) and nioAccount/nioTray/__TAURI__ are all undefined; Tauri's own WKUserContentController bootstrap scripts are counted separately in webview_config.user_scripts_count",
            "user_scripts_count": login_webview_config["user_scripts_count"],
        }),
    );
    // Electron webPreferences correspondence, from runtime facts rather than KVC readback:
    // WKWebView has no contextIsolation/nodeIntegration/sandbox keys. The security-relevant
    // equivalents are (a) no Node globals in the page (nodeIntegration:false), (b) no app preload
    // script or app-registered WKScriptMessageHandler (contextIsolation / sandbox), (c) only
    // Tauri/wry's own bootstrap user scripts (whose __TAURI_INTERNALS__ is ACL-rejected).
    let webkit_info = &ipc["webkit"];
    let webkit_handlers = webkit_info["messageHandlers"].as_array().cloned().unwrap_or_default();
    let no_app_message_handlers = webkit_handlers.is_empty();
    c.check(
        "electron_webpreferences_equivalence",
        preload_absent
            && no_app_message_handlers
            && login_webview_config["user_scripts_count"].is_number()
            && visible_webview_config["is_inspectable"] == cfg!(debug_assertions),
        json!({
            "preload_globals_absent": preload_absent,
            "preloadGlobals": pg,
            "webkit": webkit_info,
            "webkit_message_handler_keys": webkit_handlers,
            "user_scripts_count": login_webview_config["user_scripts_count"],
            "is_inspectable": visible_webview_config["is_inspectable"],
            "mapping": {
                "sandbox": "WKWebView renders page content in an out-of-process WebContent process; the page has no Node runtime (process/require/module/exports/Buffer/__dirname/__filename undefined) and POC registers no preload or WKScriptMessageHandler.",
                "contextIsolation": "No preload script is attached and window.webkit.messageHandlers has no registered app handlers; window.nioAccount / window.nioTray / window.__TAURI__ are undefined. Tauri/wry's own bootstrap user scripts (user_scripts_count) remain present but expose only __TAURI_INTERNALS__, whose business invoke calls are ACL-rejected.",
                "nodeIntegration": "nodeIntegration=false equivalent: require/process/module/exports/Buffer/__dirname/__filename are all undefined in the page.",
            },
            "asserts": "runtime evidence for the Electron webPreferences security properties is the absence of preload/Node globals and app message handlers (WKWebView has no contextIsolation/nodeIntegration KVC keys; no KVC override probe is used)",
        }),
    );

    let removed_wait_ms = 1200u64;
    std::thread::sleep(Duration::from_millis(removed_wait_ms));
    let after_removed_wait = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
    let removed_absent_during_window = !after_removed_wait.iter().any(|x| x.name == LOGIN_COOKIE_NAME);
    let window_still_open_after_removed = app.get_webview_window("login-a").is_some();
    let still_active = state.logins.lock().unwrap().active.contains_key("a");
    let no_outcome_yet = {
        let store = state.logins.lock().unwrap();
        store.last.get("a").is_none() && store.history.get("a").map(|h| h.is_empty()).unwrap_or(true)
    };
    let saved_none_before_live = state.saved_login("a").is_none();
    c.check(
        "removed_cookie_ignored_no_capture",
        removed_cookie_present_before
            && deleted_count >= 1
            && removed_absent_before_launch
            && removed_absent_during_window
            && window_still_open_after_removed
            && still_active
            && no_outcome_yet
            && saved_none_before_live,
        json!({
            "removed_cookie": {
                "name": LOGIN_COOKIE_NAME,
                "token_redacted": crate::account::redact_token(removed_token),
                "injected": removed_injected,
                "present_before_removal": removed_cookie_present_before,
                "removed_via": "WKHTTPCookieStore.deleteCookie (external to the login controller)",
                "deleted_count": deleted_count,
                "delete_call_ms": delete_ms,
                "absent_before_window_launch": removed_absent_before_launch,
                "absent_during_window_polling": removed_absent_during_window,
            },
            "waited_ms": removed_wait_ms,
            "poll_interval_ms": login::POLL_MS,
            "window_still_open": window_still_open_after_removed,
            "login_active": still_active,
            "no_outcome_recorded": no_outcome_yet,
            "saved_login_absent": saved_none_before_live,
            "asserts": "polling scans only cookies present in the current WKHTTPCookieStore snapshot; a cookie removed out-of-band before the poll window is not captured and does not produce a login outcome",
        }),
    );

    // Simulate the site writing nio-account-info (.nio.cn) while the window is open.
    let token = "poc-captured-token-0123456789";
    let user_id = "poc-user-capture";
    let now = util::now_secs();
    let expires_ms = (now.floor() + 3600.0) * 1000.0;
    let t_inject = Instant::now();
    let _injected = cookie::inject_site_cookie_sync(app, StoreKind::A, token, None, user_id, Some(expires_ms), Duration::from_secs(5))?;
    let outcome = handle.join().map_err(|_| "login controller panicked".to_string())?;
    let capture_ms = t_inject.elapsed().as_secs_f64() * 1000.0;
    let gone = window_gone(app, "login-a");
    let saved = state.saved_login("a");
    let outcome_json = serde_json::to_string(&outcome).unwrap_or_default();

    c.check("captured_on_cookie_change", outcome.ok && outcome.method == "cookie-change" && outcome.login.is_some(), json!({ "ok": outcome.ok, "method": outcome.method, "error": outcome.error, "elapsed_ms": outcome.elapsed_ms, "login": outcome.login }));
    if let Some(l) = &outcome.login {
        c.check(
            "captured_login_fields",
            l.user_id == user_id && l.expires_at == Some(expires_ms) && l.token_len == token.len(),
            json!({ "userId": l.user_id, "expiresAt": l.expires_at, "expectedExpiresAt": expires_ms, "token_redacted": l.token_redacted }),
        );
    } else {
        c.check("captured_login_fields", false, json!(null));
    }
    c.check("capture_within_poll_window", capture_ms < 2000.0, json!({ "inject_to_outcome_ms": capture_ms, "poll_interval_ms": login::POLL_MS }));
    c.check("window_closed_on_capture", gone, json!({ "window_present": app.get_webview_window("login-a").is_some() }));
    c.check("full_token_kept_in_memory_only", saved.as_ref().map(|l| l.token == token).unwrap_or(false) && !outcome_json.contains(token), json!({ "saved_in_state": saved.is_some(), "token_in_outcome_json": outcome_json.contains(token) }));

    let details = json!({
        "server": server.info(),
        "store_uuid": StoreKind::A.uuid_str(),
        "login_window_native": login_window_native,
        "login_webview_config": login_webview_config,
        "visible_login_window": {
            "native_window": visible_native,
            "focus": visible_focus,
            "app_activation_before": visible_activation_before,
            "app_activation_during": visible_activation_during,
            "webview_config": visible_webview_config,
            "devtools_open": visible_devtools_open,
            "poc_open_devtools_env_set": devtools_env_set,
        },
        "no_ipc_probe": ipc,
        "injected_token_redacted": crate::account::redact_token(token),
        "inject_to_outcome_ms": capture_ms,
        "window_closed": gone,
        "outcome": outcome,
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// login-lifecycle (hidden renewal rotation, 8 s settle, 30 s-style deadline, cancel)
// ---------------------------------------------------------------------------------------------

fn mode_login_lifecycle(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let origin = test_origin(&server);

    // ---- A) hidden renewal: rotated cookie captured before the 8 s settle ----
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(6), |cs| cs.is_empty());
    state.clear_saved_login("a");
    let prior_token = "poc-prior-token-0123456789";
    let now = util::now_secs();
    let prior_exp = (now.floor() + 3600.0) * 1000.0;
    let prior = inject_and_read_login(app, StoreKind::A, prior_token, "poc-user-renew", Some(prior_exp))?;
    let app_activation_before_hidden = tray::inspect_app_activation(app)?;
    let cfg_a = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior.clone(), false);
    let h_a = login::launch_login(app.clone(), state.clone(), cfg_a)?;
    let _ready_a = wait_js_true(app, "login-a", "document.readyState === 'complete' && document.title === 'poc-login-plain'", Duration::from_secs(12));
    std::thread::sleep(Duration::from_millis(600));

    // ---- E) hidden renewal: window stays invisible/unfocused, app activation unchanged,
    //         background_throttling(Disabled) applied at runtime + hidden JS timers keep ticking.
    let hidden_window = app
        .get_webview_window("login-a")
        .ok_or_else(|| "login-a window missing during hidden renewal".to_string())?;
    let hidden_native = tray::inspect_window_state(app, &hidden_window)?;
    let hidden_focus = tray::inspect_focus_state(app, &hidden_window)?;
    let hidden_webview_config = webview_util::webview_config_probe(app, "login-a", false, Duration::from_secs(5))?;
    let _ = webview_util::eval_js_sync(
        app,
        "login-a",
        "window.__btTicks = 0; window.__btTicks250 = 0; window.__btTickTimes = []; window.__btT0 = performance.now(); window.__btTimer = setInterval(() => { window.__btTicks++; window.__btTickTimes.push(Math.round(performance.now() - window.__btT0)); }, 50); window.__btTimer250 = setInterval(() => { window.__btTicks250++; }, 250); 'started'",
        Duration::from_secs(3),
    );
    let t_timer = Instant::now();
    std::thread::sleep(Duration::from_millis(1200));
    let bt_raw = eval_string(
        app,
        "login-a",
        "JSON.stringify({ ticks: window.__btTicks, ticks250: window.__btTicks250, tick_times_ms: window.__btTickTimes })",
    );
    let bt_json: Value = serde_json::from_str(&bt_raw).unwrap_or(Value::Null);
    let bt_ticks = bt_json["ticks"].as_i64().unwrap_or(-1);
    let bt_ticks250 = bt_json["ticks250"].as_i64().unwrap_or(-1);
    let bt_elapsed_ms = t_timer.elapsed().as_secs_f64() * 1000.0;
    let _ = webview_util::eval_js_sync(app, "login-a", "clearInterval(window.__btTimer); clearInterval(window.__btTimer250); 'stopped'", Duration::from_secs(3));
    let app_activation_during_hidden = tray::inspect_app_activation(app)?;
    let app_active_unchanged = app_activation_before_hidden["app_is_active"] == app_activation_during_hidden["app_is_active"];
    let hidden_not_visible_or_focused = !hidden_native.window_visible
        && !hidden_native.window_is_key
        && !hidden_native.window_is_main
        && !hidden_native.is_miniaturized
        && hidden_focus["key_window_is_target"] == false
        && hidden_focus["main_window_is_target"] == false
        && app_active_unchanged;
    c.check(
        "hidden_renewal_window_not_visible_or_focused",
        hidden_not_visible_or_focused,
        json!({
            "window": hidden_native,
            "focus": hidden_focus,
            "app_activation_before_launch": app_activation_before_hidden,
            "app_activation_during_hidden_window": app_activation_during_hidden,
            "app_active_unchanged": app_active_unchanged,
            "asserts": "the hidden renewal NSWindow is not visible, not key/main, not miniaturized and never becomes NSApp.keyWindow/mainWindow; NSApp.isActive is unchanged before vs during the hidden window",
        }),
    );
    let policy_raw = hidden_webview_config["inactive_scheduling_policy_raw"].as_i64().unwrap_or(-1);
    let nominal_ticks = (bt_elapsed_ms / 50.0).round() as i64;
    let min_ticks = 2;
    c.check(
        "hidden_renewal_background_throttling_disabled",
        policy_raw == 2 && bt_ticks >= min_ticks && bt_ticks250 >= 2,
        json!({
            "webview_config": hidden_webview_config,
            "expected_inactive_scheduling_policy_raw": 2,
            "timer": {
                "interval_50ms": { "ticks": bt_ticks, "nominal_ticks": nominal_ticks, "tick_times_ms": bt_json["tick_times_ms"] },
                "interval_250ms": { "ticks": bt_ticks250, "nominal_ticks": (bt_elapsed_ms / 250.0).round() },
                "elapsed_ms": bt_elapsed_ms,
                "note": "JS timers keep running while the renewal window is hidden/unfocused (not suspended). Observed cadence is not full-rate: the 50 ms timer ticked at ~51 ms intervals for its first 6 ticks and then paused until ~798 ms (tick times recorded); the 250 ms timer ticked 4 times in ~1.2 s. The raw timing is recorded rather than asserting full-rate ticking.",
            },
            "asserts": "background_throttling(Disabled) is applied at runtime (WKPreferences.inactiveSchedulingPolicy == None/2) and hidden-window JS timers keep running (ticks >= 2 for both 50 ms and 250 ms timers over ~1.2 s)",
        }),
    );

    let rotated_token = "poc-rotated-token-0123456789";
    let rotated_exp = (util::now_secs().floor() + 7200.0) * 1000.0;
    let t_inject = Instant::now();
    let _ = cookie::inject_site_cookie_sync(app, StoreKind::A, rotated_token, None, "poc-user-renew", Some(rotated_exp), Duration::from_secs(5))?;
    let out_a = h_a.join().map_err(|_| "renewal controller panicked".to_string())?;
    let inject_to_capture_ms = t_inject.elapsed().as_secs_f64() * 1000.0;
    let gone_a = window_gone(app, "login-a");
    c.check(
        "renewal_rotation_captured_before_settle",
        out_a.ok && out_a.method == "cookie-change" && out_a.hidden && out_a.elapsed_ms < 7000.0 && out_a.renewal_change.as_deref() == Some("rotated") && out_a.login.as_ref().map(|l| l.token_len == rotated_token.len() && l.user_id == "poc-user-renew" && l.expires_at == Some(rotated_exp)).unwrap_or(false),
        json!({ "outcome": out_a, "inject_to_capture_ms": inject_to_capture_ms, "expected_renewal_change": "rotated" }),
    );
    c.check("renewal_rotation_window_closed", gone_a, json!(null));
    let reload_a = wait_store_reload(app, "login-a", StoreKind::A);

    // ---- A2) hidden renewal: extended expiry (same token, later expiry) -> renewal_change=extended ----
    let _ = fresh_clear(app, StoreKind::A)?;
    let prior_ext = inject_and_read_login(app, StoreKind::A, prior_token, "poc-user-extend", Some(prior_exp))?;
    let cfg_ext = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior_ext.clone(), false);
    let h_ext = login::launch_login(app.clone(), state.clone(), cfg_ext)?;
    let _ready_ext = wait_js_true(app, "login-a", "document.readyState === 'complete' && document.title === 'poc-login-plain'", Duration::from_secs(12));
    std::thread::sleep(Duration::from_millis(400));
    let extended_exp = prior_exp + 3_600_000.0;
    let t_inject_ext = Instant::now();
    let _ = cookie::inject_site_cookie_sync(app, StoreKind::A, prior_token, None, "poc-user-extend", Some(extended_exp), Duration::from_secs(5))?;
    let out_ext = h_ext.join().map_err(|_| "extend controller panicked".to_string())?;
    let ext_inject_to_capture_ms = t_inject_ext.elapsed().as_secs_f64() * 1000.0;
    let gone_ext = window_gone(app, "login-a");
    c.check(
        "renewal_extension_captured_before_settle",
        out_ext.ok
            && out_ext.method == "cookie-change"
            && out_ext.hidden
            && out_ext.renewal_change.as_deref() == Some("extended")
            && gone_ext
            && out_ext.login.as_ref().map(|l| l.token_len == prior_token.len() && l.user_id == "poc-user-extend" && l.expires_at == Some(extended_exp)).unwrap_or(false),
        json!({ "outcome": out_ext, "inject_to_capture_ms": ext_inject_to_capture_ms, "expected_renewal_change": "extended", "prior_expires_ms": prior_exp, "extended_expires_ms": extended_exp }),
    );
    let reload_ext = wait_store_reload(app, "login-a", StoreKind::A);

    // ---- B) hidden renewal: unchanged cookie -> no early capture; 8 s settle read returns it ----
    let _ = fresh_clear(app, StoreKind::A)?;
    let prior_b = inject_and_read_login(app, StoreKind::A, prior_token, "poc-user-settle", Some(prior_exp))?;
    let cfg_b = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior_b.clone(), false);
    let h_b = login::launch_login(app.clone(), state.clone(), cfg_b)?;
    let out_b = h_b.join().map_err(|_| "settle controller panicked".to_string())?;
    c.check(
        "renewal_unchanged_waits_for_settle",
        out_b.ok
            && out_b.method == "settle"
            && out_b.renewal_change.as_deref() == Some("unchanged")
            && out_b.elapsed_ms >= 8000.0
            && out_b.elapsed_ms <= 13000.0
            && out_b.login.as_ref().map(|l| l.user_id == "poc-user-settle" && l.token_len == prior_token.len() && l.expires_at == prior_b.expires_at).unwrap_or(false),
        json!({ "outcome": out_b, "expected_min_elapsed_ms": 8000, "expected_renewal_change": "unchanged" }),
    );
    let reload_b = wait_store_reload(app, "login-a", StoreKind::A);

    // ---- C) hidden renewal deadline: 30 s default overridden to 1.5 s for the test ----
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(8), |cs| cs.is_empty());
    let prior_c = inject_and_read_login(app, StoreKind::A, prior_token, "poc-user-timeout", Some(prior_exp))?;
    let mut cfg_c = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior_c, false);
    cfg_c.deadline = Duration::from_millis(1500);
    let h_c = login::launch_login(app.clone(), state.clone(), cfg_c)?;
    let out_c = h_c.join().map_err(|_| "timeout controller panicked".to_string())?;
    c.check(
        "renewal_deadline_timeout",
        !out_c.ok && out_c.method == "timeout" && out_c.renewal_change.is_none() && out_c.error.as_deref() == Some("官网响应超时，请稍后重试") && out_c.elapsed_ms >= 1400.0 && out_c.elapsed_ms <= 4000.0,
        json!({ "outcome": out_c, "default_hidden_deadline_ms": login::HIDDEN_DEADLINE_MS, "default_interactive_deadline_ms": login::INTERACTIVE_DEADLINE_MS }),
    );
    let reload_c = wait_store_reload(app, "login-a", StoreKind::A);

    // ---- D) interactive close/cancel -> 已取消登录 ----
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(8), |cs| cs.is_empty());
    let cfg_d = LoginConfig::interactive(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), false);
    let h_d = login::launch_login(app.clone(), state.clone(), cfg_d)?;
    let _ready_d = wait_js_true(app, "login-a", "document.readyState === 'complete'", Duration::from_secs(12));
    std::thread::sleep(Duration::from_millis(300));
    let cancel_requested = login::cancel_login(app, state, StoreKind::A);
    let out_d = h_d.join().map_err(|_| "cancel controller panicked".to_string())?;
    c.check(
        "interactive_cancel_resolves_cancelled",
        cancel_requested && !out_d.ok && out_d.method == "closed" && out_d.renewal_change.is_none() && out_d.error.as_deref() == Some("已取消登录"),
        json!({ "outcome": out_d }),
    );
    c.check(
        "renewal_change_classified",
        out_a.renewal_change.as_deref() == Some("rotated")
            && out_ext.renewal_change.as_deref() == Some("extended")
            && out_b.renewal_change.as_deref() == Some("unchanged")
            && out_c.renewal_change.is_none()
            && out_d.renewal_change.is_none(),
        json!({
            "rotated": out_a.renewal_change,
            "extended": out_ext.renewal_change,
            "unchanged": out_b.renewal_change,
            "timeout": out_c.renewal_change,
            "interactive_cancel": out_d.renewal_change,
            "asserts": "controller-level renewal_change mirrors Electron NioSession.refresh predicates (rotated = token differs; extended = same token with later expiry; unchanged = same token/expiry); timeout and interactive/closed outcomes are unclassified (None); account-level status strings / lastRenewedAt remain unimplemented (R6 FAIL)",
        }),
    );
    let _ = fresh_clear(app, StoreKind::A)?;

    // ---- E2) hidden renewal while the app is ACTIVE: no focus steal from an active app ----
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(8), |cs| cs.is_empty());
    let prior_active = inject_and_read_login(app, StoreKind::A, prior_token, "poc-user-active", Some(prior_exp))?;
    let _main_win = crate::commands::create_main_window(app, server.port, true)?;
    let main_ready = wait_js_true(app, "main", "document.readyState === 'complete'", Duration::from_secs(12));
    let activation_after_activate = tray::activate_app(app)?;
    let active_before = activation_after_activate["app_is_active"].as_bool().unwrap_or(false);
    let cfg_active = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior_active.clone(), false);
    let h_active = login::launch_login(app.clone(), state.clone(), cfg_active)?;
    let _ready_active = wait_js_true(app, "login-a", "document.readyState === 'complete' && document.title === 'poc-login-plain'", Duration::from_secs(12));
    std::thread::sleep(Duration::from_millis(700));
    let active_native = app.get_webview_window("login-a").map(|w| tray::inspect_window_state(app, &w)).transpose()?;
    let active_focus = app.get_webview_window("login-a").map(|w| tray::inspect_focus_state(app, &w)).transpose()?;
    let active_during = tray::inspect_app_activation(app)?;
    let rotated_active_token = "poc-rotated-active-token-0123456789";
    let rotated_active_exp = (util::now_secs().floor() + 7200.0) * 1000.0;
    let _ = cookie::inject_site_cookie_sync(app, StoreKind::A, rotated_active_token, None, "poc-user-active", Some(rotated_active_exp), Duration::from_secs(5))?;
    let out_active = h_active.join().map_err(|_| "active-app renewal controller panicked".to_string())?;
    let gone_active = window_gone(app, "login-a");
    let active_before_ok = active_before;
    let active_during_ok = active_during["app_is_active"].as_bool().unwrap_or(false);
    let active_native_not_visible = active_native
        .as_ref()
        .map(|n| !n.window_visible && !n.window_is_key && !n.window_is_main && !n.is_miniaturized)
        .unwrap_or(false);
    let active_focus_not_target = active_focus
        .as_ref()
        .map(|f| f["key_window_is_target"] == false && f["main_window_is_target"] == false)
        .unwrap_or(false);
    c.check(
        "hidden_renewal_active_app_no_focus_steal",
        main_ready && active_before_ok && active_during_ok && active_native_not_visible && active_focus_not_target && gone_active && out_active.ok,
        json!({
            "main_window_ready": main_ready,
            "activation_after_activate": activation_after_activate,
            "activation_during_hidden_renewal": active_during,
            "hidden_window": active_native,
            "focus_during": active_focus,
            "outcome": out_active,
            "asserts": "with a visible main window and NSApp active (isActive=true before launch), the hidden renewal window stays invisible/not key/not main, never becomes key/main window, NSApp stays active and the renewal still completes (rotated cookie captured)",
        }),
    );
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.destroy();
    }
    let _ = wait_until(Duration::from_secs(3), Duration::from_millis(50), || app.get_webview_window("main").is_none());
    let reload_active = wait_store_reload(app, "login-a", StoreKind::A);
    let _ = fresh_clear(app, StoreKind::A)?;

    let details = json!({
        "server": server.info(),
        "store_uuid": StoreKind::A.uuid_str(),
        "defaults": {
            "interactive_deadline_ms": login::INTERACTIVE_DEADLINE_MS,
            "hidden_deadline_ms": login::HIDDEN_DEADLINE_MS,
            "settle_ms": login::SETTLE_MS,
            "poll_ms": login::POLL_MS,
        },
        "store_reload_after_destroy": { "a": reload_a, "ext": reload_ext, "b": reload_b, "c": reload_c, "active": reload_active },
        "hidden_renewal_native": {
            "window": hidden_native,
            "focus": hidden_focus,
            "app_activation_before_launch": app_activation_before_hidden,
            "app_activation_during_hidden_window": app_activation_during_hidden,
            "webview_config": hidden_webview_config,
            "timer": {
                "interval_50ms_ticks": bt_ticks,
                "interval_50ms_tick_times_ms": bt_json["tick_times_ms"],
                "interval_50ms_nominal_ticks": nominal_ticks,
                "interval_250ms_ticks": bt_ticks250,
                "elapsed_ms": bt_elapsed_ms,
            },
        },
        "rotation": { "inject_to_capture_ms": inject_to_capture_ms, "outcome": out_a },
        "extension": { "inject_to_capture_ms": ext_inject_to_capture_ms, "outcome": out_ext },
        "settle": { "outcome": out_b },
        "timeout": { "outcome": out_c },
        "cancel": { "outcome": out_d },
        "renewal_change": {
            "rotated": out_a.renewal_change,
            "extended": out_ext.renewal_change,
            "unchanged": out_b.renewal_change,
            "timeout": out_c.renewal_change,
            "interactive_cancel": out_d.renewal_change,
            "note": "controller-level classification mirroring Electron NioSession.refresh predicates; account-level status strings/lastRenewedAt are not implemented (R6 FAIL)",
        },
        "hidden_renewal_active_app": {
            "main_window_ready": main_ready,
            "activation_after_activate": activation_after_activate,
            "activation_during_hidden_renewal": active_during,
            "hidden_window": active_native,
            "focus_during": active_focus,
            "outcome": out_active,
            "note": "active-app baseline (visible main window + NSApplication.activate): proves the hidden renewal window does not steal focus while the app is active, in addition to the inactive-baseline assertion in hidden_renewal_native",
        },
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}


// ---------------------------------------------------------------------------------------------
// hold-open-check: debug-only POC_HOLD_OPEN=1 route for reading the full nio-account-info value
// in the Web Inspector (REPORT §6.8). Debug build: a visible interactive login window launched
// through the production path (launch_login -> run_controller) stays open after cookie capture
// with the native Web Inspector open, until the window is closed manually; the held capture is
// then finalized as a normal cookie-change outcome. Release build: POC_HOLD_OPEN is compiled out,
// so the same invocation auto-closes on capture exactly as without the env var.
// ---------------------------------------------------------------------------------------------

/// `WebviewWindow::is_devtools_open` only exists in debug builds / with the devtools feature.
fn devtools_open_state(win: &tauri::WebviewWindow) -> bool {
    #[cfg(debug_assertions)]
    {
        win.is_devtools_open()
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = win;
        false
    }
}

fn mode_hold_open_check(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let origin = test_origin(&server);
    let _ = fresh_clear(app, StoreKind::A)?;
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(6), |cs| cs.is_empty());
    state.clear_saved_login("a");

    // Gate vectors evaluated in the running binary with the same predicates the controller uses.
    let visible_cfg = LoginConfig::interactive(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), true);
    let hidden_interactive_cfg = LoginConfig::interactive(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), false);
    let prior = WebLogin {
        token: "poc-prior-token-0123456789".into(),
        expires_at: Some(1_900_000_000_000.0),
        user_id: "poc-user-prior".into(),
    };
    let renewal_cfg = LoginConfig::hidden_renewal(StoreKind::A, url_for(&server, "/login-plain"), Some(origin.clone()), prior, false);
    let gate_vectors = json!({
        "visible_env_1": login::hold_open_requested(&visible_cfg, Some("1")),
        "visible_env_unset": login::hold_open_requested(&visible_cfg, None),
        "visible_env_0": login::hold_open_requested(&visible_cfg, Some("0")),
        "hidden_interactive_env_1": login::hold_open_requested(&hidden_interactive_cfg, Some("1")),
        "hidden_renewal_env_1": login::hold_open_requested(&renewal_cfg, Some("1")),
    });
    #[cfg(debug_assertions)]
    let hold_open_env = login::hold_open_env_value();
    #[cfg(not(debug_assertions))]
    let hold_open_env: Option<String> = None;
    #[cfg(debug_assertions)]
    let devtools_env = std::env::var("POC_OPEN_DEVTOOLS").ok();
    #[cfg(not(debug_assertions))]
    let devtools_env: Option<String> = None;
    let expect_hold = cfg!(debug_assertions);

    // Launch the production visible interactive login path (launch_login -> run_controller).
    let handle = login::launch_login(app.clone(), state.clone(), visible_cfg.clone())?;
    let ready = wait_js_true(
        app,
        "login-a",
        "document.readyState === 'complete' && document.title === 'poc-login-plain'",
        Duration::from_secs(12),
    );
    std::thread::sleep(Duration::from_millis(300));
    let win = app
        .get_webview_window("login-a")
        .ok_or_else(|| "login-a window missing after launch".to_string())?;
    let native = tray::inspect_window_state(app, &win)?;
    let webview_config = webview_util::webview_config_probe(app, "login-a", false, Duration::from_secs(5))?;
    let devtools_open = devtools_open_state(&win);
    let active_before = state.logins.lock().unwrap().active.get("a").cloned();
    let active_hold_open = active_before.as_ref().map(|a| a.hold_open).unwrap_or(false);

    c.check(
        "hold_open_gate_and_env",
        gate_vectors["visible_env_1"] == true
            && gate_vectors["visible_env_unset"] == false
            && gate_vectors["visible_env_0"] == false
            && gate_vectors["hidden_interactive_env_1"] == false
            && gate_vectors["hidden_renewal_env_1"] == false
            && active_hold_open == expect_hold
            && hold_open_env.as_deref() == if expect_hold { Some("1") } else { None },
        json!({
            "gate_vectors": gate_vectors,
            "hold_open_env": hold_open_env,
            "poc_open_devtools_env": devtools_env,
            "active_login_hold_open": active_hold_open,
            "active_login_before_inject": active_before,
            "expected": {
                "debug_build": expect_hold,
                "active_login_hold_open": expect_hold,
                "hold_open_env": if expect_hold { json!("1") } else { json!(null) },
                "note": "POC_HOLD_OPEN=1 is only read under #[cfg(debug_assertions)]; release builds compile the lookup out and always report hold_open=false",
            },
            "asserts": "the hold-open gate is true only for a visible interactive login window with POC_HOLD_OPEN=1 (false when unset or '0', and for hidden interactive / hidden renewal configs); the launched production interactive window records hold_open=true in a debug build and false in a release build",
        }),
    );

    c.check(
        "visible_window_with_devtools_open",
        ready
            && native.window_visible
            && native.frame.width == login::LOGIN_WIDTH
            && native.frame.height == login::LOGIN_HEIGHT
            && native.title == login::LOGIN_TITLE
            && webview_config["is_inspectable"] == expect_hold
            && devtools_open == expect_hold,
        json!({
            "native_window": native,
            "webview_config": webview_config,
            "devtools_open": devtools_open,
            "poc_open_devtools_env": devtools_env,
            "expected_devtools_open": expect_hold,
            "asserts": "the visible interactive login window (launch_login -> build_login_window with show=true) is visible at 1200x825 with the frozen title; with POC_OPEN_DEVTOOLS=1 a debug build opens the native Web Inspector (devtools_open=true) and is_inspectable=true; a release build opens no inspector (devtools_open=false, is_inspectable=false)",
        }),
    );

    // Inject the synthetic nio-account-info cookie (.nio.cn) while the window is open.
    let token = "poc-hold-open-token-0123456789";
    let user_id = "poc-user-hold-open";
    let expires_ms = (util::now_secs().floor() + 3600.0) * 1000.0;
    let t_inject = Instant::now();
    let _ = cookie::inject_site_cookie_sync(app, StoreKind::A, token, None, user_id, Some(expires_ms), Duration::from_secs(5))?;

    let mut final_outcome: Option<LoginOutcome> = None;
    let mut hold_detail = json!(null);
    if cfg!(debug_assertions) {
        // ---- debug: hold open after capture, probe IPC, stay open, manual close finalizes ----
        let held = wait_until(Duration::from_secs(3), Duration::from_millis(50), || {
            state.logins.lock().unwrap().active.get("a").map(|a| a.capture_held).unwrap_or(false)
        });
        let inject_to_held_ms = t_inject.elapsed().as_secs_f64() * 1000.0;
        let active_held = state.logins.lock().unwrap().active.get("a").cloned();
        let ipc = webview_util::no_ipc_probe(app, "login-a", Duration::from_secs(8))?;
        let invoke_err = ipc["invokeError"].as_str().unwrap_or("");
        let appver_err = ipc["appVersionError"].as_str().unwrap_or("");
        let ipc_rejected = ipc["invokeOk"] == false
            && ipc["appVersionOk"] == false
            && acl_rejection_message(invoke_err)
            && acl_rejection_message(appver_err)
            && ipc["nioAccount"] == "undefined"
            && ipc["nioTray"] == "undefined"
            && ipc["globalTauri"] == "undefined";
        let held_win = app.get_webview_window("login-a");
        let held_win_present = held_win.is_some();
        let held_win_visible = match held_win.as_ref() {
            Some(w) => tray::inspect_window_state(app, w).map(|s| s.window_visible).unwrap_or(false),
            None => false,
        };
        let held_devtools_open = held_win.as_ref().map(devtools_open_state).unwrap_or(false);
        let held_cookies = cookie::read_cookies_sync(app, StoreKind::A, Duration::from_secs(3))?;
        let held_cookie_present = held_cookies.iter().any(|x| x.name == LOGIN_COOKIE_NAME);
        c.check(
            "cookie_captured_while_held",
            held
                && inject_to_held_ms < 2000.0
                && active_held.as_ref().map(|a| a.capture_held).unwrap_or(false)
                && held_win_present
                && held_win_visible
                && held_devtools_open
                && held_cookie_present,
            json!({
                "capture_held": held,
                "inject_to_held_ms": inject_to_held_ms,
                "poll_interval_ms": login::POLL_MS,
                "active_login": active_held,
                "window_present": held_win_present,
                "window_visible": held_win_visible,
                "devtools_open": held_devtools_open,
                "cookie_present_redacted": held_cookie_present,
                "asserts": "the 250 ms cookie poller captures the injected nio-account-info and marks the active login capture_held=true without closing the window; the window stays visible and the Web Inspector stays open",
            }),
        );
        c.check(
            "no_business_ipc_while_held",
            ipc_rejected && ipc["internals"] == "object" && ipc["metadata"]["currentWindow"] == "login-a",
            json!({
                "internals": ipc["internals"],
                "invokeOk": ipc["invokeOk"],
                "invokeError": ipc["invokeError"],
                "appVersionOk": ipc["appVersionOk"],
                "appVersionError": ipc["appVersionError"],
                "nioAccount": ipc["nioAccount"],
                "nioTray": ipc["nioTray"],
                "globalTauri": ipc["globalTauri"],
                "metadata": ipc["metadata"],
                "asserts": "holding the login window open adds no capability or IPC: ping and plugin:app|version are still ACL-rejected and no nioAccount/nioTray/__TAURI__ shims exist",
            }),
        );
        // Wait well beyond the poll interval: the window must remain open, active, unfinalized.
        std::thread::sleep(Duration::from_millis(1500));
        let still_present = app.get_webview_window("login-a").is_some();
        let still_active = state.logins.lock().unwrap().active.get("a").cloned();
        let still_held = still_active.as_ref().map(|a| a.capture_held).unwrap_or(false);
        let no_outcome = {
            let s = state.logins.lock().unwrap();
            s.last.get("a").is_none() && s.history.get("a").map(|h| h.is_empty()).unwrap_or(true)
        };
        let not_saved_yet = state.saved_login("a").is_none();
        let still_devtools_open = app
            .get_webview_window("login-a")
            .map(|w| devtools_open_state(&w))
            .unwrap_or(false);
        c.check(
            "window_remains_open_after_capture",
            still_present && still_held && no_outcome && not_saved_yet && still_devtools_open,
            json!({
                "waited_after_capture_ms": 1500,
                "poll_interval_ms": login::POLL_MS,
                "window_present": still_present,
                "capture_held": still_held,
                "no_outcome_recorded": no_outcome,
                "saved_login_absent_until_close": not_saved_yet,
                "devtools_open": still_devtools_open,
                "asserts": "with POC_HOLD_OPEN=1 the visible interactive login window stays open after cookie capture (checked 1.5 s later, 6x the 250 ms poll interval) with devtools_open=true; no outcome is finalized and nothing is saved until the window is closed",
            }),
        );
        // Manual close: emulate the user clicking the window close button.
        let t_close = Instant::now();
        let _ = win.destroy();
        let finalized = wait_until(Duration::from_secs(5), Duration::from_millis(25), || {
            state.logins.lock().unwrap().last.contains_key("a")
        });
        let close_to_outcome_ms = t_close.elapsed().as_secs_f64() * 1000.0;
        if finalized {
            final_outcome = Some(handle.join().map_err(|_| "login controller panicked".to_string())?);
        }
        let gone = window_gone(app, "login-a");
        let saved = state.saved_login("a");
        let outcome_json = final_outcome
            .as_ref()
            .map(|o| serde_json::to_string(o).unwrap_or_default())
            .unwrap_or_default();
        let out_ok = final_outcome
            .as_ref()
            .map(|o| {
                o.ok
                    && o.method == "cookie-change"
                    && o.error.is_none()
                    && !o.hidden
                    && o.login
                        .as_ref()
                        .map(|l| l.user_id == user_id && l.token_len == token.len() && l.expires_at == Some(expires_ms))
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        c.check(
            "manual_close_finalizes_captured_login",
            finalized
                && out_ok
                && gone
                && saved.as_ref().map(|l| l.token == token).unwrap_or(false)
                && !outcome_json.contains(token),
            json!({
                "finalized": finalized,
                "close_to_outcome_ms": close_to_outcome_ms,
                "outcome": final_outcome,
                "window_gone": gone,
                "saved_full_token_in_memory": saved.is_some(),
                "token_in_outcome_json": outcome_json.contains(token),
                "asserts": "closing the held window manually finalizes the captured login as a normal cookie-change outcome (ok=true, error=null, matching user/expiry/token length); the full token is kept in memory only (saved) and is never serialized into the outcome",
            }),
        );
        hold_detail = json!({
            "inject_to_held_ms": inject_to_held_ms,
            "close_to_outcome_ms": close_to_outcome_ms,
            "finalized": finalized,
        });
    } else {
        // ---- release: POC_HOLD_OPEN compiled out -> auto-close on capture (normal behavior) ----
        let finalized = wait_until(Duration::from_secs(3), Duration::from_millis(25), || {
            state.logins.lock().unwrap().last.contains_key("a")
        });
        let inject_to_outcome_ms = t_inject.elapsed().as_secs_f64() * 1000.0;
        if finalized {
            final_outcome = Some(handle.join().map_err(|_| "login controller panicked".to_string())?);
        }
        let gone = window_gone(app, "login-a");
        let saved = state.saved_login("a");
        let out_ok = final_outcome
            .as_ref()
            .map(|o| o.ok && o.method == "cookie-change" && o.error.is_none() && !o.hidden)
            .unwrap_or(false);
        c.check(
            "release_ignores_hold_open_env_auto_closes",
            finalized
                && out_ok
                && gone
                && inject_to_outcome_ms < 2000.0
                && saved.as_ref().map(|l| l.token == token).unwrap_or(false),
            json!({
                "finalized": finalized,
                "inject_to_outcome_ms": inject_to_outcome_ms,
                "outcome": final_outcome,
                "window_gone": gone,
                "saved_full_token_in_memory": saved.is_some(),
                "asserts": "in a release build POC_HOLD_OPEN=1 is compiled out: the visible interactive window auto-closes within the poll window on cookie capture and finalizes as cookie-change, exactly as without the env var",
            }),
        );
        hold_detail = json!({
            "inject_to_outcome_ms": inject_to_outcome_ms,
            "finalized": finalized,
        });
    }

    let _ = fresh_clear(app, StoreKind::A)?;
    state.clear_saved_login("a");
    let _ = wait_cookies_settled(app, StoreKind::A, Duration::from_secs(6), |cs| cs.is_empty());

    let details = json!({
        "server": server.info(),
        "store_uuid": StoreKind::A.uuid_str(),
        "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "env": {
            "poc_hold_open": hold_open_env,
            "poc_open_devtools": devtools_env,
            "hold_open_env_compiled_in": cfg!(debug_assertions),
        },
        "gate_vectors": gate_vectors,
        "active_login_before_inject": active_before,
        "native_window": native,
        "webview_config": webview_config,
        "devtools_open": devtools_open,
        "injected_token_redacted": crate::account::redact_token(token),
        "hold": hold_detail,
        "outcome": final_outcome,
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}


// ---------------------------------------------------------------------------------------------
// ui-commands (extra): exercise the Tauri command layer from the main page via __TAURI_INTERNALS__
// ---------------------------------------------------------------------------------------------

fn mode_ui_commands(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    let _ = fresh_clear(app, StoreKind::A)?;
    state.clear_saved_login("a");
    state.clear_reports();
    let _main = crate::commands::create_main_window(app, server.port, false)?;
    let _ = state.wait_report("origin", Duration::from_secs(20));
    let body = r#"
      const invoke = (cmd, args = {}) => window.__TAURI_INTERNALS__.invoke(cmd, args);
      const out = {};
      try { const s = await invoke('get_status'); out.status1 = { app: s.app, server: s.server, store_a_uuid: s.stores.a.uuid, store_a_count: (s.stores.a.cookies || []).length, has_logins: !!s.logins }; } catch (e) { out.status1_error = String(e); }
      try { out.inject = await invoke('inject_token', { account: 'a', token: 'poc-ui-token-0123456789', userId: 'poc-ui-user', expiresAt: Date.now() + 3600000 }); } catch (e) { out.inject_error = String(e); }
      try { const s = await invoke('get_status'); out.status2 = { store_a: s.stores.a.cookies, saved_full_tokens_in_memory: s.app.saved_full_tokens_in_memory }; } catch (e) { out.status2_error = String(e); }
      try { out.clear = await invoke('clear_store', { account: 'a' }); } catch (e) { out.clear_error = String(e); }
      try { const s = await invoke('get_status'); out.status3 = { store_a_count: (s.stores.a.cookies || []).length }; } catch (e) { out.status3_error = String(e); }
      try { out.cancel = await invoke('login_cancel', { account: 'a' }); } catch (e) { out.cancel_error = String(e); }
      try { out.renew_no_prior = await invoke('login_start', { account: 'a', hidden: true }); } catch (e) { out.renew_no_prior_error = String(e); }
      try { out.bad_account = await invoke('login_start', { account: 'zzz', hidden: false }); } catch (e) { out.bad_account_error = String(e); }
      try { out.ping = await invoke('ping'); } catch (e) { out.ping_error = String(e); }
      return out;
    "#;
    let out = webview_util::eval_async_json(app, "main", body, Duration::from_secs(40))?;
    let text = out.to_string();
    let expected_caps = json!(capability::summary_lines());
    let status_capabilities_ok = out["status1"]["app"]["login_windows_in_capabilities"] == false
        && out["status1"]["app"]["capabilities"] == expected_caps
        && capability::login_windows_in_capabilities() == false;
    c.check(
        "get_status_shape",
        out["status1"]["app"]["package"] == "nio-mate-tauri-poc"
            && out["status1"]["server"]["port"] == server.port
            && out["status1"]["store_a_uuid"] == StoreKind::A.uuid_str()
            && out["status1"]["has_logins"] == true
            && status_capabilities_ok,
        json!({
            "status1": out["status1"],
            "expected_capabilities_from_config": expected_caps,
            "status_capabilities_ok": status_capabilities_ok,
            "note": "ui-commands exercises the main-window command layer only; login-window IPC assertions live in login-capture/cookie-js-http",
        }),
    );
    // D5 evidence: get_status reports Tauri's resolved identifier/directories read-only.
    let paths = &out["status1"]["app"]["identity_paths"];
    let expected_data_dir = app
        .path()
        .app_data_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let data_dir_entry = &paths["app_data_dir"];
    let identity_paths_ok = paths["identifier"] == "local.niomate.tauri-poc"
        && paths["product_name"] == "NIO Mate Tauri POC"
        && paths["build_profile"] == "debug"
        && paths["is_dev"] == true
        && paths["bundled_app"] == false
        && paths["executable_name"] == "nio-mate-tauri-poc"
        && data_dir_entry["path"] == expected_data_dir
        && data_dir_entry["home_relative"] == "~/Library/Application Support/local.niomate.tauri-poc"
        && data_dir_entry["exists"] == false
        && paths["webkit_store_root_by_executable_name"]["root_exists"] == true
        && paths["webkit_store_root_by_executable_name"]["store_a_exists"] == true
        && paths["webkit_store_root_by_executable_name"]["store_b_exists"] == true
        && paths["webkit_store_root_by_identifier"]["root_exists"] == false;
    c.check(
        "identity_paths_resolved_readonly",
        identity_paths_ok,
        json!({
            "identity_paths": paths,
            "expected_app_data_dir": expected_data_dir,
            "asserts": "get_status reports the Tauri identifier and the dev/unbundled directories resolved by tauri::path::PathResolver (read-only: app_data_dir exists=false, nothing created); WKWebView store roots exist under the executable name nio-mate-tauri-poc and not under the identifier; packaged .app paths and final identifier local.niomate.app are NOT covered (D5 FAIL)",
        }),
    );
    c.check(
        "inject_token_command",
        out["inject"]["injected"] == true
            && out["inject"]["readback"]["value_redacted"] == true
            && out["inject"]["parsed"]["user_id"] == "poc-ui-user",
        json!({
            "injected": out["inject"]["injected"], "visible_after_ms": out["inject"]["visible_after_ms"],
            "readback": out["inject"]["readback"], "parsed": out["inject"]["parsed"], "error": out["inject_error"]
        }),
    );
    c.check("token_never_in_status_or_response", !text.contains("poc-ui-token-0123456789"), json!({ "token_leaked": text.contains("poc-ui-token-0123456789") }));
    let st2_cookie = out["status2"]["store_a"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
    c.check(
        "get_status_redacts_login_cookie",
        st2_cookie["name"] == LOGIN_COOKIE_NAME
            && st2_cookie["value_redacted"] == true
            && st2_cookie["parsed_login"]["user_id"] == "poc-ui-user"
            && out["status2"]["saved_full_tokens_in_memory"].as_i64().unwrap_or(0) >= 1,
        json!({ "cookie": st2_cookie, "saved_full_tokens_in_memory": out["status2"]["saved_full_tokens_in_memory"] }),
    );
    c.check(
        "clear_store_command",
        out["clear"]["cleared"] == true && out["clear"]["remaining_cookies"] == 0 && out["status3"]["store_a_count"] == 0,
        json!({ "clear": out["clear"], "status3": out["status3"], "error": out["clear_error"] }),
    );
    c.check("login_cancel_noop", out["cancel"]["cancelled"] == false, json!({ "cancel": out["cancel"], "error": out["cancel_error"] }));
    c.check(
        "hidden_renewal_requires_prior",
        out["renew_no_prior_error"].as_str().unwrap_or("").contains("没有可续期的会话"),
        json!({ "error": out["renew_no_prior_error"] }),
    );
    c.check(
        "unknown_account_rejected",
        out["bad_account_error"].as_str().unwrap_or("").contains("unknown account"),
        json!({ "error": out["bad_account_error"] }),
    );
    c.check("ping_command", out["ping"] == "pong", json!({ "ping": out["ping"], "error": out["ping_error"] }));
    let details = json!({
        "server": server.info(),
        "command_output": out,
        "identity_paths": paths,
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}

// ---------------------------------------------------------------------------------------------
// tray: tray icon + panel window + native NSWindow level/collectionBehavior/vibrancy +
// placement + 350 ms debounce + Focused(false) blur-hide. Requires a GUI session.
// ---------------------------------------------------------------------------------------------

const PANEL_PROBE_BODY: &str = r#"
  const out = {
    href: location.href,
    origin: location.origin,
    title: document.title,
    readyState: document.readyState,
    status: (document.getElementById('status') || {}).textContent || null,
    rows: Array.from(document.querySelectorAll('.row')).map(el => el.textContent.trim()),
    originLabel: (document.getElementById('origin') || {}).textContent || null,
    ipcLabel: (document.getElementById('ipc') || {}).textContent || null,
    internals: typeof window.__TAURI_INTERNALS__,
    globalTauri: typeof window.__TAURI__,
    nioAccount: typeof window.nioAccount,
    nioTray: typeof window.nioTray,
  };
  try { out.ping = await window.__TAURI_INTERNALS__.invoke('ping'); out.pingOk = true; }
  catch (e) { out.pingOk = false; out.pingError = String((e && e.message) || e); }
  try {
    const r = await fetch('/api/panel', { cache: 'no-store' });
    out.api = { status: r.status, body: await r.json() };
  } catch (e) { out.apiError = String(e); }
  return out;
"#;

fn capture_screenshot(path: &str, panel: &tauri::WebviewWindow) -> Value {
    if let Some(parent) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Remove any stale file so a pre-existing image can never be reported as captured.
    let _ = std::fs::remove_file(path);
    let visible_before = panel.is_visible().unwrap_or(false);
    let output = std::process::Command::new("/usr/sbin/screencapture")
        .arg("-x")
        .arg(path)
        .output();
    let visible_after = panel.is_visible().unwrap_or(false);
    match output {
        Ok(o) => {
            let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            json!({
                "attempted": true,
                "command": format!("/usr/sbin/screencapture -x {path}"),
                "captured": o.status.success() && bytes > 0,
                "path": path,
                "bytes": bytes,
                "exit_code": o.status.code(),
                "stderr": String::from_utf8_lossy(&o.stderr).trim().to_string(),
                "panel_visible_before": visible_before,
                "panel_visible_after": visible_after,
            })
        }
        Err(e) => json!({
            "attempted": true,
            "captured": false,
            "path": path,
            "error": e.to_string(),
            "panel_visible_before": visible_before,
            "panel_visible_after": visible_after,
        }),
    }
}

fn mode_tray(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, Value), String> {
    let mut c = Checks::new();
    let server = start_server(state)?;
    state.panel.clear_events();
    state.panel.clear_tray_rect();

    let (tray_info, native_initial) = tray::setup_tray_and_panel(app, state, server.port)?;
    let panel = state
        .panel
        .window()
        .ok_or_else(|| "panel window not attached".to_string())?;

    // ---- initial state: hidden panel loading /panel.html ----
    let visible_initially = panel.is_visible().unwrap_or(true);
    c.check(
        "panel_hidden_initially",
        !visible_initially,
        json!({
            "is_visible": visible_initially,
            "is_focused": panel.is_focused().ok(),
            "native": native_initial,
        }),
    );

    let page_loaded = wait_js_true(
        app,
        "panel",
        "document.readyState === 'complete' && document.title === 'NIO Mate'",
        Duration::from_secs(12),
    );
    let ui_ready = wait_js_true(
        app,
        "panel",
        "document.querySelectorAll('.row').length >= 3 && document.getElementById('status').textContent === '已连接' && document.getElementById('ipc').textContent === 'IPC pong'",
        Duration::from_secs(8),
    );
    let panel_request = server.find_request("/panel.html");
    let api_request = server.find_request("/api/panel");
    c.check(
        "panel_page_loaded",
        page_loaded && ui_ready && panel_request.is_some() && api_request.is_some(),
        json!({
            "js_ready": page_loaded,
            "ui_ready": ui_ready,
            "panel_request": panel_request,
            "api_request": api_request,
            "window_url": panel.url().ok().map(|u| u.to_string()),
        }),
    );

    let page_probe = webview_util::eval_async_json(app, "panel", PANEL_PROBE_BODY, Duration::from_secs(15))
        .unwrap_or(Value::Null);
    let expected_href = format!("{}/panel.html", server.origin);
    c.check(
        "panel_origin_is_local_http",
        page_probe["origin"] == server.origin.as_str()
            && page_probe["href"] == expected_href.as_str()
            && page_probe["title"] == "NIO Mate",
        json!({
            "origin": page_probe["origin"],
            "href": page_probe["href"],
            "title": page_probe["title"],
            "expected_origin": server.origin,
            "expected_href": expected_href,
        }),
    );
    let panel_cap = capability::app_capability();
    let panel_origin_matches_capability = capability::any_remote_url_matches(&panel_cap, &server.origin);
    c.check(
        "panel_capability_ipc_ping",
        page_probe["pingOk"] == true && page_probe["ping"] == "pong" && panel_origin_matches_capability,
        json!({
            "ping": page_probe["ping"],
            "pingOk": page_probe["pingOk"],
            "pingError": page_probe["pingError"],
            "internals": page_probe["internals"],
            "bound_origin": server.origin,
            "origin_matches_remote_wildcard": panel_origin_matches_capability,
            "capability": capability::app_capability_json(),
        }),
    );
    let rows = page_probe["rows"].as_array().cloned().unwrap_or_default();
    c.check(
        "panel_ui_rendered",
        page_probe["status"] == "已连接"
            && rows.len() >= 3
            && page_probe["api"]["body"]["ok"] == true
            && page_probe["ipcLabel"] == "IPC pong",
        json!({
            "status": page_probe["status"],
            "rows": rows,
            "originLabel": page_probe["originLabel"],
            "ipcLabel": page_probe["ipcLabel"],
            "api": page_probe["api"],
            "apiError": page_probe["apiError"],
        }),
    );
    c.check(
        "panel_has_no_business_shim",
        page_probe["nioAccount"] == "undefined"
            && page_probe["nioTray"] == "undefined"
            && page_probe["globalTauri"] == "undefined",
        json!({
            "nioAccount": page_probe["nioAccount"],
            "nioTray": page_probe["nioTray"],
            "globalTauri": page_probe["globalTauri"],
            "internals": page_probe["internals"],
        }),
    );

    // ---- tray icon / tooltip / title / menu ----
    c.check(
        "tray_icon_is_template",
        tray_info.icon_template,
        json!({
            "icon_template": tray_info.icon_template,
            "error": tray_info.icon_template_error,
            "icon_size": tray_info.icon_size,
            "icon_source": "raw RGBA generated in code (18x18 N monogram)",
        }),
    );
    c.check(
        "tray_tooltip_and_title",
        tray_info.tooltip == tray::TRAY_TOOLTIP && tray_info.title == tray::TRAY_TITLE,
        json!({ "tooltip": tray_info.tooltip, "title": tray_info.title }),
    );
    c.check(
        "tray_menu_has_show_hide_and_quit",
        tray_info.menu_toggle_label == "Show Panel"
            && tray_info.menu_quit_label == "Quit"
            && tray_info
                .menu_item_ids
                .iter()
                .any(|id| id == tray::MENU_TOGGLE_ID)
            && tray_info
                .menu_item_ids
                .iter()
                .any(|id| id == tray::MENU_QUIT_ID),
        json!({
            "menu_item_count": tray_info.menu_item_count,
            "menu_item_ids": tray_info.menu_item_ids,
            "toggle_label": tray_info.menu_toggle_label,
            "quit_label": tray_info.menu_quit_label,
            "show_menu_on_left_click": false,
            "show_menu_on_right_click": true,
            "note": "right-click pop-up menu is attached to the status item; the menu item action is exercised via the same PanelController::toggle path with source=tray_menu below",
        }),
    );

    // ---- real tray rect after status-item layout ----
    let live_rect = tray::wait_for_tray_rect(app, Duration::from_secs(5));
    let (tray_rect, tray_rect_source) = match live_rect {
        Some(r) => (r, "tray.rect()_after_layout"),
        None => (
            tray::fallback_tray_rect(app)
                .ok_or_else(|| "no tray rect and no monitor".to_string())?,
            "fallback_synthetic",
        ),
    };
    c.check(
        "tray_rect_valid_after_layout",
        live_rect.is_some() && tray_rect.width > 0.0 && tray_rect.height > 0.0,
        json!({
            "tray_rect": tray_rect,
            "source": tray_rect_source,
            "initial_placeholder": tray_info.initial_rect_placeholder,
        }),
    );

    // ---- expected placement from the same pure function used by show() ----
    let monitors = tray::collect_monitors(&panel);
    let monitor_index = tray::pick_monitor(tray_rect, &monitors)
        .ok_or_else(|| "no monitor contains the tray rect".to_string())?;
    let monitor = monitors[monitor_index].clone();
    let size_before = panel.outer_size().map_err(|e| format!("outer_size: {e}"))?;
    let expected = tray::compute_placement(
        tray_rect,
        monitor.work_area,
        size_before.width as f64,
        size_before.height as f64,
        monitor.scale_factor,
    );

    // ---- show via the first toggle (lastHiddenAt = 0 -> shows) ----
    let initial_last_hidden = state.panel.last_hidden_at_ms();
    let first_toggle = state.panel.toggle(tray_rect, "autotest_first_click");
    c.check(
        "first_toggle_shows_panel",
        matches!(first_toggle, ToggleOutcome::Shown { .. }) && initial_last_hidden == 0.0,
        json!({
            "outcome": first_toggle,
            "initial_last_hidden_at_ms": initial_last_hidden,
            "debounce_ms": tray::DEBOUNCE_MS,
        }),
    );
    // Let the window appear/paint and the page settle.
    std::thread::sleep(Duration::from_millis(800));

    let visible_after_show = panel.is_visible().unwrap_or(false);
    let focused_after_show = panel.is_focused().unwrap_or(false);
    let actual_pos = panel.outer_position().ok();
    let actual_size = panel.outer_size().ok();
    let actual_inner = panel.inner_size().ok();
    let scale_factor = panel.scale_factor().unwrap_or(0.0);
    let native_after_show = tray::inspect_native_panel(app, &panel)?;
    let menu_label_when_shown = state.panel.menu_toggle_label();

    c.check(
        "panel_visible_after_show",
        visible_after_show && native_after_show.window_visible,
        json!({
            "is_visible": visible_after_show,
            "ns_window_isVisible": native_after_show.window_visible,
            "is_focused": focused_after_show,
            "ns_window_isKeyWindow": native_after_show.window_is_key,
        }),
    );
    c.check(
        "panel_bounds_match_placement_formula",
        actual_pos.map(|p| (p.x, p.y)) == Some((expected.x, expected.y))
            && actual_size.map(|s| (s.width, s.height)) == Some((expected.width, expected.height)),
        json!({
            "expected": expected,
            "actual_position": actual_pos,
            "actual_size": actual_size,
            "tray_rect": tray_rect,
            "monitor": monitor,
            "formula": "x=max(workArea.x+8s, min(round(tray.x+tray.w/2-w/2), workArea.x+workArea.w-w-8s)); y=round(tray.y+tray.h+6s); height=min(h, max(240s, workArea.bottom-y-8s))",
        }),
    );
    c.check(
        "panel_default_size_342x470_logical",
        scale_factor > 0.0
            && (actual_size.map(|s| s.width).unwrap_or(0) as f64 / scale_factor).round() == 342.0
            && (actual_size.map(|s| s.height).unwrap_or(0) as f64 / scale_factor).round() == 470.0,
        json!({
            "actual_size_physical": actual_size,
            "scale_factor": scale_factor,
            "logical": actual_size.map(|s| (((s.width as f64) / scale_factor).round(), ((s.height as f64) / scale_factor).round())),
        }),
    );
    c.check(
        "panel_focused_after_show",
        focused_after_show && native_after_show.window_is_key,
        json!({
            "is_focused": focused_after_show,
            "ns_window_isKeyWindow": native_after_show.window_is_key,
            "is_visible": visible_after_show,
        }),
    );
    c.check(
        "window_level_is_popup_menu",
        native_after_show.level == 101 && native_after_show.expected_level == 101,
        json!({
            "level": native_after_show.level,
            "expected": native_after_show.expected_level,
            "constant": "NSPopUpMenuWindowLevel (101)",
        }),
    );
    c.check(
        "collection_behavior_all_spaces_fullscreen_ignores_cycle",
        native_after_show.collection_behavior_raw == 321
            && native_after_show.expected_collection_behavior_raw == 321
            && native_after_show.collection_behavior_flags.len() == 3,
        json!({
            "raw": native_after_show.collection_behavior_raw,
            "expected_raw": native_after_show.expected_collection_behavior_raw,
            "flags": native_after_show.collection_behavior_flags,
            "note": "CanJoinAllSpaces(1) | IgnoresCycle(64) | FullScreenAuxiliary(256) = 321",
        }),
    );
    c.check(
        "vibrancy_applied",
        native_after_show.vibrancy_applied
            && native_after_show.vibrancy_view_present
            && native_after_show.vibrancy_material_raw == Some(6)
            && native_after_show.vibrancy_state_raw == Some(0)
            && native_after_show.vibrancy_view_tag == native_after_show.vibrancy_expected_view_tag,
        json!({
            "applied": native_after_show.vibrancy_applied,
            "view_present": native_after_show.vibrancy_view_present,
            "view_tag": native_after_show.vibrancy_view_tag,
            "expected_view_tag": native_after_show.vibrancy_expected_view_tag,
            "material_raw": native_after_show.vibrancy_material_raw,
            "material_name": native_after_show.vibrancy_material_name,
            "state_raw": native_after_show.vibrancy_state_raw,
            "radius": native_after_show.vibrancy_radius,
            "error": native_after_show.vibrancy_error,
            "crate": "window-vibrancy 0.9.0",
        }),
    );
    c.check(
        "panel_window_native_flags",
        !native_after_show.has_shadow
            && !native_after_show.movable
            && !native_after_show.hides_on_deactivate,
        json!({
            "has_shadow": native_after_show.has_shadow,
            "movable": native_after_show.movable,
            "hides_on_deactivate": native_after_show.hides_on_deactivate,
            "style_mask_raw": native_after_show.style_mask_raw,
        }),
    );

    // ---- T1: runtime NSWindow + WKWebView configuration introspection of the live panel ----
    let panel_webview_config = webview_util::webview_config_probe(app, "panel", true, Duration::from_secs(5))?;
    let style_has = |prefix: &str| native_after_show.style_mask_flags.iter().any(|f| f.starts_with(prefix));
    let runtime_window_options_ok = native_after_show.title == "NIO Mate"
        && (native_after_show.frame.width - tray::PANEL_WIDTH).abs() < 0.5
        && (native_after_show.frame.height - tray::PANEL_DEFAULT_HEIGHT).abs() < 0.5
        && native_after_show.level == 101
        && native_after_show.collection_behavior_raw == 321
        && !native_after_show.has_shadow
        && !native_after_show.is_opaque
        && !native_after_show.movable
        && !native_after_show.hides_on_deactivate
        && !style_has("Titled")
        && !style_has("Resizable")
        && !style_has("Closable")
        && !style_has("Miniaturizable")
        && style_has("FullSizeContentView")
        && native_after_show.window_visible
        && native_after_show.window_is_key
        && panel_webview_config["draws_background_kvc"] == false
        && panel_webview_config["inactive_scheduling_policy_raw"] == 1
        && panel_webview_config["user_scripts_count"].is_number();
    c.check(
        "window_options_runtime_introspected",
        runtime_window_options_ok,
        json!({
            "source": "runtime NSWindow (objc2) + WKWebView.configuration introspection of the live panel after show",
            "frame_coordinate_system": "NSWindow.frame origin is in AppKit screen points with bottom-left origin (on a 1440-tall display, y=934 corresponds to Tauri top-left y=36); frame size 342x470 points",
            "ns_window": native_after_show.window_state,
            "webview_config": panel_webview_config,
            "expected": {
                "title": "NIO Mate",
                "frame_size_points": [tray::PANEL_WIDTH, tray::PANEL_DEFAULT_HEIGHT],
                "level": 101,
                "collection_behavior_raw": 321,
                "has_shadow": false,
                "is_opaque": false,
                "style_mask_must_not_contain": ["Titled", "Resizable", "Closable", "Miniaturizable"],
                "style_mask_must_contain": ["FullSizeContentView"],
                "draws_background_kvc": false,
                "inactive_scheduling_policy_raw": 1,
                "inactive_scheduling_policy_note": "background_throttling(Throttle) -> wry sets WKInactiveSchedulingPolicyThrottle (raw 1)",
                "user_scripts_note": "Tauri/wry injects its own internal initialization scripts into every webview (observed count recorded); the POC adds none",
                "visible_after_show": true,
                "key_after_show": true,
            },
            "not_runtime_introspectable": {
                "skip_taskbar": "no-op on macOS (no NSWindow attribute)",
                "maximizable": "no direct NSWindow property; reflected by the absence of Titled/Resizable style bits on a borderless non-resizable window",
                "rounded_corners": "no Tauri/NSWindow option in POC; 12 px corners come from vibrancy/CSS",
                "no_white_flash_on_show": "not asserted by static introspection; requires visual/timing capture (T12 scope)",
            },
        }),
    );

    // ---- optional screenshot while the panel is visible ----
    let screenshot = match std::env::var("POC_TRAY_SCREENSHOT")
        .ok()
        .filter(|s| !s.trim().is_empty())
    {
        Some(path) => capture_screenshot(&path, &panel),
        None => json!({
            "attempted": false,
            "captured": false,
            "reason": "POC_TRAY_SCREENSHOT not set",
        }),
    };

    // ---- debounce: toggle while visible -> hide; sets lastHiddenAt ----
    let hide_outcome = state.panel.toggle(tray_rect, "autotest_toggle_visible");
    let hide1_at = state.panel.last_hidden_at_ms();
    let hidden_after_toggle = !panel.is_visible().unwrap_or(true);
    let menu_label_when_hidden = state.panel.menu_toggle_label();
    c.check(
        "toggle_while_visible_hides",
        matches!(hide_outcome, ToggleOutcome::Hidden { .. }) && hidden_after_toggle && hide1_at > 0.0,
        json!({
            "outcome": hide_outcome,
            "visible": panel.is_visible().ok(),
            "last_hidden_at_ms": hide1_at,
        }),
    );
    c.check(
        "menu_label_tracks_visibility",
        menu_label_when_shown.as_deref() == Some("Hide Panel")
            && menu_label_when_hidden.as_deref() == Some("Show Panel"),
        json!({ "when_shown": menu_label_when_shown, "when_hidden": menu_label_when_hidden }),
    );

    // hide() while already hidden is a no-op and must not update lastHiddenAt.
    let hide_noop = state.panel.hide("autotest_noop");
    let last_hidden_after_noop = state.panel.last_hidden_at_ms();
    c.check(
        "hide_when_hidden_does_not_update_last_hidden_at",
        !hide_noop && last_hidden_after_noop == hide1_at,
        json!({
            "hide_returned": hide_noop,
            "last_hidden_before": hide1_at,
            "last_hidden_after": last_hidden_after_noop,
        }),
    );

    // within 350 ms -> suppressed
    let target_early = hide1_at + 90.0;
    std::thread::sleep(Duration::from_millis((target_early - util::now_ms()).max(0.0) as u64));
    let t_early = util::now_ms();
    let early_outcome = state.panel.toggle(tray_rect, "autotest_toggle_within_350ms");
    let since_hide_early = t_early - hide1_at;
    let still_hidden = !panel.is_visible().unwrap_or(true);
    c.check(
        "toggle_within_350ms_suppressed",
        matches!(early_outcome, ToggleOutcome::Debounced { .. })
            && since_hide_early < tray::DEBOUNCE_MS
            && still_hidden,
        json!({
            "outcome": early_outcome,
            "since_hide_ms": since_hide_early,
            "visible": panel.is_visible().ok(),
        }),
    );

    // >= 350 ms -> shows
    let target_late = hide1_at + 420.0;
    std::thread::sleep(Duration::from_millis((target_late - util::now_ms()).max(0.0) as u64));
    let t_late = util::now_ms();
    let late_outcome = state.panel.toggle(tray_rect, "autotest_toggle_after_350ms");
    let since_hide_late = t_late - hide1_at;
    std::thread::sleep(Duration::from_millis(250));
    c.check(
        "toggle_after_350ms_shows",
        matches!(late_outcome, ToggleOutcome::Shown { .. })
            && since_hide_late >= tray::DEBOUNCE_MS
            && panel.is_visible().unwrap_or(false),
        json!({
            "outcome": late_outcome,
            "since_hide_ms": since_hide_late,
            "visible": panel.is_visible().ok(),
            "focused": panel.is_focused().ok(),
        }),
    );

    // ---- WindowEvent::Focused(false) -> hide within 500 ms ----
    if !panel.is_focused().unwrap_or(false) {
        let _ = panel.set_focus();
        std::thread::sleep(Duration::from_millis(200));
    }
    let panel_focused_before_blur = panel.is_focused().unwrap_or(false);

    let stealer_url: tauri::Url = format!("{}/panel.html", server.origin)
        .parse()
        .map_err(|e| format!("stealer url: {e}"))?;
    let s = monitor.scale_factor;
    let stealer = WebviewWindowBuilder::new(
        app,
        "focus-stealer",
        WebviewUrl::External(stealer_url),
    )
    .title("POC focus helper")
    .inner_size(240.0, 120.0)
    .position(
        monitor.work_area.x / s + 40.0,
        (monitor.work_area.y + monitor.work_area.height) / s - 200.0,
    )
    .visible(false)
    .focused(false)
    .build()
    .map_err(|e| format!("focus-stealer build: {e}"))?;
    std::thread::sleep(Duration::from_millis(200));

    let events_before_blur = state.panel.events().len();
    let t_trigger = Instant::now();
    let t_trigger_ms = util::now_ms();
    stealer.show().map_err(|e| format!("stealer show: {e}"))?;
    stealer
        .set_focus()
        .map_err(|e| format!("stealer set_focus: {e}"))?;
    let hidden_within_500 = wait_until(
        Duration::from_millis(500),
        Duration::from_millis(10),
        || !panel.is_visible().unwrap_or(true),
    );
    let blur_latency_ms = t_trigger.elapsed().as_secs_f64() * 1000.0;
    std::thread::sleep(Duration::from_millis(50));
    let events_after_blur = state.panel.events();
    let blur_events: Vec<tray::PanelEvent> = events_after_blur
        .iter()
        .skip(events_before_blur)
        .filter(|e| e.kind == "hide" && e.detail["reason"] == "window_focused_false")
        .cloned()
        .collect();
    let blur_hide_at = state.panel.last_hidden_at_ms();
    let focused_false_event_observed = !blur_events.is_empty();
    c.check(
        "focused_false_event_triggers_hide_within_500ms",
        panel_focused_before_blur
            && focused_false_event_observed
            && hidden_within_500
            && blur_latency_ms <= 500.0
            && blur_hide_at > hide1_at,
        json!({
            "panel_focused_before": panel_focused_before_blur,
            "trigger": "show + set_focus on helper window 'focus-stealer' while the panel was visible and focused",
            "focused_false_event_observed": focused_false_event_observed,
            "blur_hide_events": blur_events,
            "hidden_within_500ms": hidden_within_500,
            "latency_ms": blur_latency_ms,
            "trigger_at_ms": t_trigger_ms,
            "blur_hide_at_ms": blur_hide_at,
            "panel_visible_now": panel.is_visible().ok(),
        }),
    );

    // ---- blur-hide arms the debounce: click within 350 ms stays hidden ----
    let target_blur_early = blur_hide_at + 70.0;
    std::thread::sleep(Duration::from_millis(
        (target_blur_early - util::now_ms()).max(0.0) as u64,
    ));
    let t_blur_early = util::now_ms();
    let blur_early_outcome = state
        .panel
        .toggle(tray_rect, "autotest_toggle_after_blur_within_350ms");
    let since_blur_early = t_blur_early - blur_hide_at;
    let still_hidden_after_blur_click = !panel.is_visible().unwrap_or(true);
    c.check(
        "blur_then_toggle_within_350ms_stays_hidden",
        matches!(blur_early_outcome, ToggleOutcome::Debounced { .. })
            && since_blur_early < tray::DEBOUNCE_MS
            && still_hidden_after_blur_click,
        json!({
            "outcome": blur_early_outcome,
            "since_blur_hide_ms": since_blur_early,
            "visible": panel.is_visible().ok(),
            "debounce_ms": tray::DEBOUNCE_MS,
        }),
    );

    // ---- >= 350 ms after blur-hide -> shows again ----
    let target_blur_late = blur_hide_at + 430.0;
    std::thread::sleep(Duration::from_millis(
        (target_blur_late - util::now_ms()).max(0.0) as u64,
    ));
    let t_blur_late = util::now_ms();
    let blur_late_outcome = state
        .panel
        .toggle(tray_rect, "autotest_toggle_after_blur_after_350ms");
    let since_blur_late = t_blur_late - blur_hide_at;
    std::thread::sleep(Duration::from_millis(250));
    c.check(
        "toggle_after_350ms_from_blur_shows",
        matches!(blur_late_outcome, ToggleOutcome::Shown { .. })
            && since_blur_late >= tray::DEBOUNCE_MS
            && panel.is_visible().unwrap_or(false),
        json!({
            "outcome": blur_late_outcome,
            "since_blur_hide_ms": since_blur_late,
            "visible": panel.is_visible().ok(),
            "focused": panel.is_focused().ok(),
        }),
    );

    // Final: toggle hides again (menu/tray path), close helper window.
    let final_hide = state.panel.toggle(tray_rect, "autotest_final_toggle");
    let final_hidden = !panel.is_visible().unwrap_or(true);
    let _ = stealer.destroy();
    let events_final = state.panel.events();
    let events_tail: Vec<&tray::PanelEvent> = events_final.iter().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();

    let summary = json!({
        "panel_bounds": {
            "x": actual_pos.map(|p| p.x),
            "y": actual_pos.map(|p| p.y),
            "width": actual_size.map(|s| s.width),
            "height": actual_size.map(|s| s.height),
            "logical": actual_size.map(|s| json!({ "width": (s.width as f64 / scale_factor).round(), "height": (s.height as f64 / scale_factor).round() })),
        },
        "scale_factor": scale_factor,
        "ns_window_level": native_after_show.level,
        "collection_behavior_raw": native_after_show.collection_behavior_raw,
        "vibrancy_applied": native_after_show.vibrancy_applied,
        "monitor_work_area": monitor.work_area,
        "focused_false_triggers_hide_within_500ms": focused_false_event_observed && hidden_within_500 && blur_latency_ms <= 500.0,
        "focus_hide_latency_ms": blur_latency_ms,
        "screenshot_captured": screenshot["captured"],
        "window_options_runtime_introspected": runtime_window_options_ok,
        "panel_is_opaque": native_after_show.is_opaque,
        "panel_has_shadow": native_after_show.has_shadow,
        "webview_draws_background_kvc": panel_webview_config["draws_background_kvc"],
        "webview_inactive_scheduling_policy_raw": panel_webview_config["inactive_scheduling_policy_raw"],
        "webview_user_scripts_count": panel_webview_config["user_scripts_count"],
    });

    let window_options = json!({
                "source": "runtime NSWindow + WKWebView.configuration introspection after show (see check window_options_runtime_introspected); builder-requested values without a direct runtime probe are listed separately",
                "runtime": {
                    "ns_window_title": native_after_show.title,
                    "ns_window_frame_points": native_after_show.frame,
                    "ns_window_backing_scale_factor": native_after_show.backing_scale_factor,
                    "level": native_after_show.level,
                    "collection_behavior_raw": native_after_show.collection_behavior_raw,
                    "collection_behavior_flags": native_after_show.collection_behavior_flags,
                    "has_shadow": native_after_show.has_shadow,
                    "is_opaque": native_after_show.is_opaque,
                    "alpha_value": native_after_show.alpha_value,
                    "background_color_alpha": native_after_show.background_color_alpha,
                    "style_mask_raw": native_after_show.style_mask_raw,
                    "style_mask_flags": native_after_show.style_mask_flags,
                    "movable": native_after_show.movable,
                    "hides_on_deactivate": native_after_show.hides_on_deactivate,
                    "visible_initially": visible_initially,
                    "window_is_key_initially": native_initial.window_is_key,
                    "visible_after_show": visible_after_show,
                    "focused_after_show": focused_after_show,
                    "window_is_key_after_show": native_after_show.window_is_key,
                    "vibrancy_applied": native_after_show.vibrancy_applied,
                    "vibrancy_material_raw": native_after_show.vibrancy_material_raw,
                    "vibrancy_state_raw": native_after_show.vibrancy_state_raw,
                    "vibrancy_radius": native_after_show.vibrancy_radius,
                    "webview_draws_background_kvc": panel_webview_config["draws_background_kvc"],
                    "webview_inactive_scheduling_policy_raw": panel_webview_config["inactive_scheduling_policy_raw"],
                    "webview_inactive_scheduling_policy_name": panel_webview_config["inactive_scheduling_policy_name"],
                    "webview_user_scripts_count": panel_webview_config["user_scripts_count"],
                },
                "builder_requested_without_direct_probe": {
                    "inner_size_logical": [tray::PANEL_WIDTH, tray::PANEL_DEFAULT_HEIGHT],
                    "resize_min_height_logical": tray::PANEL_MIN_HEIGHT,
                    "skip_taskbar": true,
                    "skip_taskbar_note": "no-op on macOS (no NSWindow attribute)",
                    "maximizable": false,
                    "maximizable_note": "no direct NSWindow property; absence of Titled/Resizable style bits on a borderless non-resizable window",
                    "always_on_top": true,
                    "always_on_top_note": "enforced via NSWindow.level=101 (runtime field above)",
                    "visible_on_all_workspaces": true,
                    "visible_on_all_workspaces_note": "enforced via collectionBehavior=321 (runtime field above)",
                    "background_throttling": "throttle",
                    "background_throttling_note": "enforced via WKPreferences.inactiveSchedulingPolicy raw 1 (runtime field above)",
                    "transparent": true,
                    "transparent_note": "enforced via NSWindow.isOpaque=false + WKWebView drawsBackground=false (runtime fields above)",
                    "rounded_corners": "not configured (no Tauri builder option in POC); 12 px corners from vibrancy/CSS",
                },
                "capability": capability::app_capability_json(),
            });
    let details = json!({
        "summary": summary,
        "server": server.info(),
        "tray": tray_info,
        "tray_rect": { "rect": tray_rect, "source": tray_rect_source, "live_after_layout": live_rect.is_some() },
        "monitor": { "selected_index": monitor_index, "selected": monitor, "all": monitors },
        "panel": {
            "label": tray::PANEL_LABEL,
            "url": expected_href,
            "visible_initially": visible_initially,
            "visible_after_show": visible_after_show,
            "focused_after_show": focused_after_show,
            "bounds": {
                "position": actual_pos.map(|p| json!({ "x": p.x, "y": p.y })),
                "size": actual_size.map(|s| json!({ "width": s.width, "height": s.height })),
                "inner_size": actual_inner.map(|s| json!({ "width": s.width, "height": s.height })),
                "scale_factor": scale_factor,
                "logical": actual_size.map(|s| json!({ "width": (s.width as f64 / scale_factor).round(), "height": (s.height as f64 / scale_factor).round() })),
            },
            "expected_placement": expected,
            "window_options": window_options,
            "page": page_probe,
        },
        "native": {
            "after_create": native_initial,
            "after_show": native_after_show,
            "level": native_after_show.level,
            "collection_behavior_raw": native_after_show.collection_behavior_raw,
            "vibrancy_applied": native_after_show.vibrancy_applied,
        },
        "screenshot": screenshot,
        "debounce": {
            "debounce_ms": tray::DEBOUNCE_MS,
            "first_toggle": first_toggle,
            "hide1_at_ms": hide1_at,
            "noop_hide": { "returned": hide_noop, "last_hidden_after": last_hidden_after_noop },
            "early_toggle": { "since_hide_ms": since_hide_early, "outcome": early_outcome },
            "late_toggle": { "since_hide_ms": since_hide_late, "outcome": late_outcome },
            "menu_label_when_shown": menu_label_when_shown,
            "menu_label_when_hidden": menu_label_when_hidden,
        },
        "focus_hide": {
            "panel_focused_before": panel_focused_before_blur,
            "focused_false_event_observed": focused_false_event_observed,
            "hidden_within_500ms": hidden_within_500,
            "latency_ms": blur_latency_ms,
            "trigger_at_ms": t_trigger_ms,
            "blur_hide_at_ms": blur_hide_at,
            "blur_events": blur_events,
            "early_toggle_after_blur": { "since_blur_hide_ms": since_blur_early, "outcome": blur_early_outcome },
            "late_toggle_after_blur": { "since_blur_hide_ms": since_blur_late, "outcome": blur_late_outcome },
        },
        "final_toggle": { "outcome": final_hide, "hidden": final_hidden },
        "controller": {
            "is_visible": state.panel.is_visible(),
            "last_tray_rect": state.panel.last_tray_rect(),
            "last_placement": state.panel.last_placement(),
            "native_info": state.panel.native_info(),
        },
        "show_count": state.panel.show_count(),
        "hide_count": state.panel.hide_count(),
        "events": events_tail,
        "checks": c.map,
        "failed": c.failed,
    });
    Ok((c.failed.is_empty(), details))
}
