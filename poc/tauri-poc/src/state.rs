//! Shared app state: server handle, per-store cookie cache, login state machine records,
//! diagnostics, and origin self-test reports. Full tokens are kept only in memory (`saved`) and
//! are never serialized into status, UI, logs or evidence — only `RedactedLogin` leaves Rust.

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;

use crate::account::RedactedLogin;
use crate::cookie::{self, CookieSnapshot, StoreKind};
use crate::parse_web_login::{read_login, WebLogin, LOGIN_COOKIE_NAME};
use crate::server::ServerHandle;
use crate::util;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageLoadRecord {
    pub at_ms: f64,
    pub label: String,
    pub event: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WindowCounters {
    pub nav_allowed: usize,
    pub nav_blocked: usize,
    pub new_window_denied: usize,
    pub download_denied: usize,
    pub permission_denied: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginOutcome {
    pub ok: bool,
    pub at_ms: f64,
    pub elapsed_ms: f64,
    /// cookie-change | settle | timeout | closed | cancelled | window-error
    pub method: String,
    pub error: Option<String>,
    pub login: Option<RedactedLogin>,
    pub page_loads: Vec<PageLoadRecord>,
    pub counters: WindowCounters,
    pub window_label: String,
    pub hidden: bool,
    pub account: String,
    /// Hidden renewal only: controller-level classification of the returned login vs the prior
    /// login (`rotated` | `extended` | `unchanged` | `missing`), mirroring the `rotated` /
    /// `extended` predicates of Electron `NioSession.refresh`. `None` for interactive logins.
    /// The account-level status strings / `lastRenewedAt` handling are NOT implemented here.
    #[serde(default)]
    pub renewal_change: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveLogin {
    pub account: String,
    pub hidden: bool,
    pub label: String,
    pub url: String,
    pub started_ms: f64,
    pub elapsed_ms: f64,
    pub deadline_ms: f64,
    pub page_loads: Vec<PageLoadRecord>,
    pub counters: WindowCounters,
    /// Debug-only `POC_HOLD_OPEN=1` hold-open hook: true only for a visible interactive login
    /// window in a debug build with the env var set (always false in release, hidden windows and
    /// hidden autotest windows). Such a window stays open after cookie capture so the native Web
    /// Inspector can be used to read the full `nio-account-info` value (REPORT §6.8).
    #[serde(default)]
    pub hold_open: bool,
    /// Set by the controller once a qualifying cookie has been captured while `hold_open` is
    /// active. The window is not finalized/closed until the user closes it (or the interactive
    /// deadline expires); the held login is then recorded as a normal `cookie-change` outcome.
    #[serde(default)]
    pub capture_held: bool,
}

#[derive(Debug, Default)]
pub struct LoginStore {
    pub active: BTreeMap<String, ActiveLogin>,
    pub last: BTreeMap<String, LoginOutcome>,
    pub history: BTreeMap<String, Vec<LoginOutcome>>,
    /// Full tokens (memory only, never serialized).
    pub saved: BTreeMap<String, WebLogin>,
}

#[derive(Debug, Default)]
pub struct Diagnostics {
    pub page_loads: Vec<PageLoadRecord>,
    pub counters: WindowCounters,
    pub last_blocked_url: Option<String>,
}

pub enum LoginEvent {
    PageLoad {
        event: String,
        url: String,
        at_ms: f64,
    },
    WindowDestroyed {
        label: String,
    },
}

/// D5 evidence: the Tauri identifier and the per-app directories Tauri resolves for this build,
/// plus which WKWebView data-store root exists on disk for the two fixed store UUIDs.
///
/// Read-only: the POC never creates or writes any of these directories; every entry reports the
/// resolved path and whether it currently exists. `home_relative` is the same path with the home
/// directory abbreviated to `~`.
pub fn app_identity_paths(app: &AppHandle) -> Value {
    use tauri::Manager;
    let resolver = app.path();
    let home = resolver.home_dir().ok();
    let tilde = |p: &std::path::Path| -> String {
        match home.as_ref().and_then(|h| p.strip_prefix(h).ok()) {
            Some(rest) => format!("~/{}", rest.to_string_lossy()),
            None => p.to_string_lossy().to_string(),
        }
    };
    let dir = |r: tauri::Result<std::path::PathBuf>| -> Value {
        match r {
            Ok(p) => json!({
                "path": p.to_string_lossy(),
                "home_relative": tilde(&p),
                "exists": p.exists(),
            }),
            Err(e) => json!({ "error": e.to_string() }),
        }
    };
    let exe = std::env::current_exe().ok();
    let exe_name = exe
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string());
    let bundled = exe
        .as_ref()
        .map(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
        .unwrap_or(false);
    let identifier = app.config().identifier.clone();
    let store_root = |root_name: &str| -> Value {
        let Some(h) = home.as_ref() else {
            return json!({ "error": "home directory not resolved" });
        };
        let root = h.join("Library/WebKit").join(root_name).join("WebsiteDataStore");
        let a = root.join(StoreKind::A.uuid_str());
        let b = root.join(StoreKind::B.uuid_str());
        json!({
            "root": tilde(&root),
            "root_exists": root.exists(),
            "store_a_exists": a.exists(),
            "store_b_exists": b.exists(),
        })
    };
    json!({
        "source": "runtime tauri::path::PathResolver + std::env::current_exe + filesystem existence checks (read-only)",
        "identifier": identifier,
        "product_name": app.config().product_name,
        "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "is_dev": tauri::is_dev(),
        "bundled_app": bundled,
        "executable_name": exe_name,
        "executable": exe.as_ref().map(|p| tilde(p)),
        "app_data_dir": dir(resolver.app_data_dir()),
        "app_local_data_dir": dir(resolver.app_local_data_dir()),
        "app_config_dir": dir(resolver.app_config_dir()),
        "app_cache_dir": dir(resolver.app_cache_dir()),
        "app_log_dir": dir(resolver.app_log_dir()),
        "webkit_store_root_by_executable_name": exe_name.as_deref().map(store_root),
        "webkit_store_root_by_identifier": store_root(&identifier),
        "note": "Unbundled cargo binary (no .app / Info.plist). The POC resolves these paths but never creates or writes app_data_dir; packaged-.app paths and the final identifier local.niomate.app are NOT covered by this reading (D5 / ADR 0012).",
    })
}

pub struct AppState {
    pub server: Mutex<Option<ServerHandle>>,
    pub logins: Mutex<LoginStore>,
    pub diagnostics: Mutex<Diagnostics>,
    pub login_routes: Mutex<HashMap<String, mpsc::Sender<LoginEvent>>>,
    pub origin_report: Mutex<Option<Value>>,
    pub origin_cv: Condvar,
    pub custom_report: Mutex<Option<Value>>,
    pub custom_cv: Condvar,
    /// Tray icon + panel window + 350 ms debounce state machine (`src/tray.rs`).
    pub panel: crate::tray::PanelController,
}

impl AppState {
    pub fn new() -> Self {
        AppState {
            server: Mutex::new(None),
            logins: Mutex::new(LoginStore::default()),
            diagnostics: Mutex::new(Diagnostics::default()),
            login_routes: Mutex::new(HashMap::new()),
            origin_report: Mutex::new(None),
            origin_cv: Condvar::new(),
            custom_report: Mutex::new(None),
            custom_cv: Condvar::new(),
            panel: crate::tray::PanelController::new(),
        }
    }

    pub fn set_server(&self, handle: ServerHandle) {
        *self.server.lock().unwrap() = Some(handle);
    }

    pub fn server_handle(&self) -> Option<ServerHandle> {
        self.server.lock().unwrap().clone()
    }

    pub fn server_info(&self) -> Value {
        match self.server.lock().unwrap().as_ref() {
            Some(s) => s.info(),
            None => Value::Null,
        }
    }

    pub fn register_route(&self, label: &str, tx: mpsc::Sender<LoginEvent>) {
        self.login_routes.lock().unwrap().insert(label.to_string(), tx);
    }

    pub fn unregister_route(&self, label: &str) {
        self.login_routes.lock().unwrap().remove(label);
    }

    pub fn route_for(&self, label: &str) -> Option<mpsc::Sender<LoginEvent>> {
        self.login_routes.lock().unwrap().get(label).cloned()
    }

    pub fn begin_active(&self, active: ActiveLogin) {
        let mut store = self.logins.lock().unwrap();
        store.active.insert(active.account.clone(), active);
    }

    pub fn update_active<F: FnOnce(&mut ActiveLogin)>(&self, label: &str, f: F) {
        let mut store = self.logins.lock().unwrap();
        if let Some(a) = store.active.values_mut().find(|a| a.label == label) {
            f(a);
        }
    }

    pub fn finish_login(&self, outcome: LoginOutcome, full_login: Option<WebLogin>) {
        let mut store = self.logins.lock().unwrap();
        let account = outcome.account.clone();
        store.active.remove(&account);
        store.last.insert(account.clone(), outcome.clone());
        let hist = store.history.entry(account.clone()).or_default();
        hist.insert(0, outcome);
        hist.truncate(20);
        if let Some(login) = full_login {
            store.saved.insert(account, login);
        }
    }

    pub fn saved_login(&self, account: &str) -> Option<WebLogin> {
        self.logins.lock().unwrap().saved.get(account).cloned()
    }

    pub fn set_saved_login(&self, account: &str, login: WebLogin) {
        self.logins.lock().unwrap().saved.insert(account.to_string(), login);
    }

    pub fn clear_saved_login(&self, account: &str) {
        self.logins.lock().unwrap().saved.remove(account);
    }

    pub fn record_page_load(&self, rec: PageLoadRecord) {
        let mut d = self.diagnostics.lock().unwrap();
        d.page_loads.push(rec);
        let len = d.page_loads.len();
        if len > 100 {
            d.page_loads.drain(0..len - 100);
        }
    }

    pub fn record_counters(&self, counters: &WindowCounters, last_blocked: Option<String>) {
        let mut d = self.diagnostics.lock().unwrap();
        d.counters = counters.clone();
        if let Some(u) = last_blocked {
            d.last_blocked_url = Some(u);
        }
    }

    pub fn record_origin_report(&self, window_label: &str, payload: Value) {
        match window_label {
            "custom" => {
                *self.custom_report.lock().unwrap() = Some(payload);
                self.custom_cv.notify_all();
            }
            _ => {
                *self.origin_report.lock().unwrap() = Some(payload);
                self.origin_cv.notify_all();
            }
        }
    }

    /// Wait for an origin report ("origin" = main window, "custom" = custom-protocol window).
    pub fn wait_report(&self, which: &str, timeout: Duration) -> Option<Value> {
        let (lock, cv) = if which == "custom" {
            (&self.custom_report, &self.custom_cv)
        } else {
            (&self.origin_report, &self.origin_cv)
        };
        let guard = lock.lock().unwrap();
        let (guard, _) = cv.wait_timeout_while(guard, timeout, |v| v.is_none()).unwrap();
        guard.clone()
    }

    pub fn clear_reports(&self) {
        *self.origin_report.lock().unwrap() = None;
        *self.custom_report.lock().unwrap() = None;
    }

    pub fn status_snapshot(&self, app: &AppHandle) -> Value {
        let read_store = |kind: StoreKind| -> Value {
            let read_at = util::now_ms();
            let (cookies, err) = match cookie::read_cookies_sync(app, kind, Duration::from_secs(2)) {
                Ok(c) => (Some(c), None),
                Err(e) => (None, Some(e)),
            };
            let records_count = cookie::fetch_records_sync(app, kind, Duration::from_secs(2))
                .map(|r| r.len())
                .ok();
            json!({
                "uuid": kind.uuid_str(),
                "cookies": cookies.as_ref().map(|v| v.iter().map(cookie_to_json).collect::<Vec<_>>()),
                "records_count": records_count,
                "read_at_ms": read_at,
                "error": err,
            })
        };
        let store_a = read_store(StoreKind::A);
        let store_b = read_store(StoreKind::B);

        let (logins_json, saved_count) = {
            let store = self.logins.lock().unwrap();
            let mut accounts = serde_json::Map::new();
            for acct in ["a", "b"] {
                let active = store.active.get(acct).cloned();
                let last = store.last.get(acct).cloned();
                let history = store.history.get(acct).cloned().unwrap_or_default();
                accounts.insert(
                    acct.to_string(),
                    json!({ "active": active, "last": last, "history": history }),
                );
            }
            (Value::Object(accounts), store.saved.len())
        };

        let diag_json = {
            let d = self.diagnostics.lock().unwrap();
            json!({
                "counters": d.counters,
                "last_blocked_url": d.last_blocked_url,
                "page_loads": d.page_loads.iter().rev().take(30).cloned().collect::<Vec<_>>(),
            })
        };

        let origin_report = self.origin_report.lock().unwrap().clone();
        let custom_report = self.custom_report.lock().unwrap().clone();

        let requests: Vec<Value> = self
            .server_handle()
            .map(|s| s.recent(25).into_iter().map(|r| serde_json::to_value(r).unwrap_or(Value::Null)).collect())
            .unwrap_or_default();

        json!({
            "app": {
                "package": env!("CARGO_PKG_NAME"),
                "version": env!("CARGO_PKG_VERSION"),
                "identifier": app.config().identifier,
                "tauri": tauri::VERSION,
                "is_dev": tauri::is_dev(),
                "macos": util::macos_version(),
                "os_major": util::macos_major_version(),
                "arch": util::arch(),
                "data_store_api": "WKWebsiteDataStore.dataStoreForIdentifier: (wry profile_identifier)",
                "min_macos_for_data_store": format!("{}.0", cookie::MIN_MACOS_MAJOR_FOR_DATA_STORE),
                "capabilities": crate::capability::summary_lines(),
                "login_windows_in_capabilities": crate::capability::login_windows_in_capabilities(),
                "saved_full_tokens_in_memory": saved_count,
                "identity_paths": app_identity_paths(app),
            },
            "server": self.server_info(),
            "stores": { "a": store_a, "b": store_b },
            "logins": logins_json,
            "diagnostics": diag_json,
            "origin_report": origin_report,
            "custom_report": custom_report,
            "requests": requests,
        })
    }
}

/// Serialize a cookie for UI/evidence. `nio-account-info` values are always redacted; other
/// cookies keep their values (synthetic test cookies, or non-secret site cookies).
pub fn cookie_to_json(c: &CookieSnapshot) -> Value {
    let is_login_cookie = c.name == LOGIN_COOKIE_NAME;
    let (value_json, redacted) = if is_login_cookie {
        let fp: String = cookie::sha256_hex(c.value.as_bytes()).chars().take(16).collect();
        (format!("[redacted: {} chars, sha256:{}]", c.value.len(), fp), true)
    } else {
        (c.value.clone(), false)
    };
    let parsed = read_login(&c.name, &c.domain, &c.value, c.expires_at).map(|l| RedactedLogin::from(&l));
    json!({
        "name": c.name,
        "value": value_json,
        "value_redacted": redacted,
        "domain": c.domain,
        "path": c.path,
        "expires_at": c.expires_at,
        "expires_iso": c.expires_at.map(util::iso8601_utc),
        "secure": c.secure,
        "http_only": c.http_only,
        "same_site": c.same_site,
        "session_only": c.session_only,
        "parsed_login": parsed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(name: &str, value: &str, domain: &str, http_only: bool) -> CookieSnapshot {
        CookieSnapshot {
            name: name.into(),
            value: value.into(),
            domain: domain.into(),
            path: "/".into(),
            expires_at: Some(1_900_000_000.0),
            secure: true,
            http_only,
            same_site: Some("lax".into()),
            session_only: false,
        }
    }

    #[test]
    fn login_cookie_values_are_redacted_in_json() {
        let token = "vector-token-0123456789";
        let value = crate::parse_web_login::seed_cookie_value(token, None, "user-1");
        let v = cookie_to_json(&snap("nio-account-info", &value, ".nio.cn", false));
        let text = v.to_string();
        assert!(!text.contains(token), "raw token must never appear in status JSON");
        assert_eq!(v["value_redacted"], true);
        assert_eq!(v["parsed_login"]["user_id"], "user-1");
        assert!(v["parsed_login"]["token_redacted"].as_str().unwrap().contains("redacted"));
        // non-login cookies keep their value
        let v2 = cookie_to_json(&snap("poc_js_cookie", "js-value-1", "127.0.0.1", false));
        assert_eq!(v2["value"], "js-value-1");
        assert_eq!(v2["value_redacted"], false);
    }
}
