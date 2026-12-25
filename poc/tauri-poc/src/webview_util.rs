//! Evaluate JS in a Tauri webview from a worker thread.
//!
//! `WebviewWindow::with_webview` queues a closure onto the main thread (asynchronously); the
//! closure calls `WKWebView.evaluateJavaScript:completionHandler:` and sends the result back over
//! an `mpsc` channel. The caller blocks with a timeout. No initialization scripts are injected —
//! these are one-off native-side evaluations used for diagnostics and the no-IPC probe.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::msg_send;
use objc2::runtime::{AnyObject, Bool};
use objc2::MainThreadMarker;
use objc2_foundation::{ns_string, NSError, NSNumber, NSString};
use objc2_web_kit::WKWebView;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

/// Evaluate a synchronous JS expression and return its string result.
pub fn eval_js_sync(app: &AppHandle, label: &str, js: &str, timeout: Duration) -> Result<String, String> {
    let Some(window) = app.get_webview_window(label) else {
        return Err(format!("window '{label}' not found"));
    };
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    let js_owned = js.to_string();
    window
        .with_webview(move |platform_webview| {
            // with_webview runs on the main thread (see notes/tauri-api.md §4.1).
            let _mtm = MainThreadMarker::new().expect("with_webview runs on the main thread");
            let wk: &WKWebView = unsafe { &*platform_webview.inner().cast::<WKWebView>() };
            let tx2 = tx.clone();
            let block = RcBlock::new(move |result: *mut AnyObject, err: *mut NSError| {
                let out = if !err.is_null() {
                    Err(unsafe { (&*err).localizedDescription().to_string() })
                } else if result.is_null() {
                    Ok(String::new())
                } else {
                    let obj = unsafe { &*result };
                    if let Some(s) = obj.downcast_ref::<NSString>() {
                        Ok(s.to_string())
                    } else if let Some(n) = obj.downcast_ref::<NSNumber>() {
                        // JS booleans/numbers come back as NSNumber; objCType 'c'/'B' is boolean.
                        let ty = unsafe { *n.objCType().as_ptr() } as u8;
                        if ty == b'c' || ty == b'b' {
                            Ok(if n.boolValue() { "true".into() } else { "false".into() })
                        } else {
                            let d = n.doubleValue();
                            Ok(if d.fract() == 0.0 && d.abs() < 9e15 { format!("{}", d as i64) } else { format!("{d}") })
                        }
                    } else {
                        Ok("null".to_string())
                    }
                };
                if let Some(s) = tx2.lock().unwrap().take() {
                    let _ = s.send(out);
                }
            });
            unsafe {
                wk.evaluateJavaScript_completionHandler(&NSString::from_str(&js_owned), Some(&block));
            }
        })
        .map_err(|e| format!("with_webview({label}): {e}"))?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("evaluateJavaScript on '{label}' timed out after {timeout:?}"))?
}

/// Start an async IIFE in the page (`body_js` is the body of an async function returning a JSON
/// serializable value), stash the outcome on `window.__pocAsync`, then poll for it.
pub fn eval_async_json(
    app: &AppHandle,
    label: &str,
    body_js: &str,
    timeout: Duration,
) -> Result<Value, String> {
    let start = format!(
        r#"(() => {{
  window.__pocAsync = null;
  (async () => {{
    try {{
      const value = await (async () => {{ {body_js} }})();
      window.__pocAsync = JSON.stringify({{ ok: true, value }});
    }} catch (e) {{
      window.__pocAsync = JSON.stringify({{ ok: false, error: String((e && (e.stack || e.message)) || e) }});
    }}
  }})();
  return 'started';
}})()"#
    );
    eval_js_sync(app, label, &start, timeout.min(Duration::from_secs(5)))?;
    let deadline = Instant::now() + timeout;
    loop {
        let raw = eval_js_sync(app, label, "window.__pocAsync", Duration::from_secs(3))?;
        if !raw.is_empty() && raw != "null" && raw != "undefined" {
            let v: Value = serde_json::from_str(&raw)
                .map_err(|e| format!("async probe result not JSON ({e}): {raw}"))?;
            if v["ok"].as_bool() == Some(true) {
                return Ok(v["value"].clone());
            }
            return Err(v["error"].as_str().unwrap_or("async probe failed").to_string());
        }
        if Instant::now() >= deadline {
            return Err(format!("async probe on '{label}' timed out after {timeout:?}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Runtime read of the WKWebView configuration properties that wry sets for
/// `transparent` (`drawsBackground` KVC) and `background_throttling`
/// (`WKPreferences.inactiveSchedulingPolicy`), plus the number of injected user scripts.
///
/// `inactiveSchedulingPolicy` raw values (objc2-web-kit `WKInactiveSchedulingPolicy`):
/// Suspend = 0, Throttle = 1, None = 2. wry maps `BackgroundThrottlingPolicy::Disabled` to
/// None (2), `Throttle` to Throttle (1) and `Suspend` to Suspend (0).
///
/// `read_draws_background` must be true only for webviews created with `transparent(true)`:
/// wry sets the private `drawsBackground` KVC key on the configuration in that case. Omit it for
/// non-transparent windows (e.g. login windows) where the key was never set.
pub fn webview_config_probe(
    app: &AppHandle,
    label: &str,
    read_draws_background: bool,
    timeout: Duration,
) -> Result<Value, String> {
    let Some(window) = app.get_webview_window(label) else {
        return Err(format!("window '{label}' not found"));
    };
    let (tx, rx) = mpsc::channel::<Result<Value, String>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    window
        .with_webview(move |platform_webview| {
            let res = (|| -> Result<Value, String> {
                let _mtm = MainThreadMarker::new().expect("with_webview runs on the main thread");
                let wk: &WKWebView = unsafe { &*platform_webview.inner().cast::<WKWebView>() };
                let config = unsafe { wk.configuration() };
                let draws_background = if read_draws_background {
                    let key: &NSString = ns_string!("drawsBackground");
                    let val: *mut AnyObject = unsafe { msg_send![&*config, valueForKey: key] };
                    if val.is_null() {
                        None
                    } else {
                        let b: Bool = unsafe { msg_send![val, boolValue] };
                        Some(b.as_bool())
                    }
                } else {
                    None
                };
                let prefs = unsafe { config.preferences() };
                let policy = unsafe { prefs.inactiveSchedulingPolicy() };
                let policy_name = match policy.0 {
                    0 => "suspend",
                    1 => "throttle",
                    2 => "none",
                    _ => "unknown",
                };
                let user_scripts_count = unsafe { config.userContentController().userScripts().count() };
                // WKWebView.isInspectable (macOS 13.3+): wry calls setInspectable(true) when
                // devtools are enabled (debug builds / devtools feature). Runtime readback for
                // the Safari Web Inspector observation path documented in REPORT §6.2.2.
                let inspectable = unsafe { wk.isInspectable() };
                Ok(json!({
                    "source": "runtime WKWebView.configuration introspection via objc2",
                    "draws_background_kvc": draws_background,
                    "draws_background_kvc_read": read_draws_background,
                    "inactive_scheduling_policy_raw": policy.0,
                    "inactive_scheduling_policy_name": policy_name,
                    "inactive_scheduling_policy_expected_raw": {
                        "disabled_none": 2,
                        "throttle": 1,
                        "suspend": 0
                    },
                    "user_scripts_count": user_scripts_count,
                    "is_inspectable": inspectable,
                    "note": "inactiveSchedulingPolicy is set by wry from the Tauri background_throttling policy on macOS 14+; userScripts counts WKUserContentController initialization scripts (Tauri/wry injects its own internal bootstrap scripts; the POC adds no initialization script of its own). isInspectable is WKWebView.isInspectable (wry sets it true when devtools are enabled: debug builds / devtools feature, false in release)."
                }))
            })();
            if let Some(s) = tx.lock().unwrap().take() {
                let _ = s.send(res);
            }
        })
        .map_err(|e| format!("with_webview({label}): {e}"))?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("webview_config_probe({label}) timed out after {timeout:?}"))?
}

/// Async JS body that reports the Tauri IPC surface of the current webview and attempts two
/// commands. Used to prove login windows have no usable IPC (ACL rejects; shims absent).
pub const NO_IPC_PROBE_BODY: &str = r#"
  let meta = null;
  try {
    const internals = window.__TAURI_INTERNALS__;
    if (internals && internals.metadata) {
      const m = internals.metadata;
      meta = {
        currentWindow: m.currentWindow ? m.currentWindow.label : null,
        currentWebview: m.currentWebview ? m.currentWebview.label : null,
        currentWebviewWindow: m.currentWebviewWindow ? m.currentWebviewWindow.label : null,
      };
    }
  } catch (e) { meta = { error: String(e) }; }
  const out = {
    href: location.href,
    origin: location.origin,
    title: document.title,
    internals: typeof window.__TAURI_INTERNALS__,
    invokeFn: typeof (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke),
    globalTauri: typeof window.__TAURI__,
    nioAccount: typeof window.nioAccount,
    nioTray: typeof window.nioTray,
    isTauri: typeof window.isTauri === 'undefined' ? null : window.isTauri,
    preloadGlobals: {
      require: typeof window.require,
      process: typeof window.process,
      module: typeof window.module,
      exports: typeof window.exports,
      Buffer: typeof window.Buffer,
      __dirname: typeof window.__dirname,
      __filename: typeof window.__filename,
      nioAccount: typeof window.nioAccount,
      nioTray: typeof window.nioTray,
      globalTauri: typeof window.__TAURI__,
    },
    webkit: {
      present: typeof window.webkit,
      keys: (window.webkit && typeof window.webkit === 'object') ? Object.keys(window.webkit) : null,
      messageHandlers: (window.webkit && window.webkit.messageHandlers) ? Object.keys(window.webkit.messageHandlers) : null,
    },
    metadata: meta,
  };
  try {
    out.ping = await window.__TAURI_INTERNALS__.invoke('ping');
    out.invokeOk = true;
  } catch (e) {
    out.invokeOk = false;
    out.invokeError = String((e && e.message) || e);
  }
  try {
    out.appVersion = await window.__TAURI_INTERNALS__.invoke('plugin:app|version');
    out.appVersionOk = true;
  } catch (e) {
    out.appVersionOk = false;
    out.appVersionError = String((e && e.message) || e);
  }
  return out;
"#;

pub fn no_ipc_probe(app: &AppHandle, label: &str, timeout: Duration) -> Result<Value, String> {
    eval_async_json(app, label, NO_IPC_PROBE_BODY, timeout)
}
