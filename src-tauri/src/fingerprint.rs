//! Fingerprint acquisition for NIO and ONVO pages via the system WebView.
//!
//! `nio-mated` asks for one over a socket in the data directory; a hidden window opens the
//! requested page in the system's web view and lets `fm.js` produce a Black-Box there. The
//! script only runs on the exact host and path asked for (so a redirect to a login page never
//! mints a fingerprint on the wrong page), and `nio-mated` falls back to pure Rust on error.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{Cookie, NewWindowResponse, PermissionResponse};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

const TIMEOUT: Duration = Duration::from_secs(45);
/// Same desktop Chrome UA as `nio_mated::login::LOGIN_USER_AGENT`, so the UA inside Black-Box
/// matches the `User-Agent` of the API call that carries it.
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const NIO_APP_NAME: &str = "community-app-h5";
const ONVO_APP_NAME: &str = "alps-personalized-marketing-h5";
/// The page hands the result over by navigating to an address only this window understands, so it
/// needs no access to the app.
const RESULT_SCHEME: &str = "nio-mate";

pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fingerprint.sock")
}

pub fn bind(data_dir: &Path) -> std::io::Result<UnixListener> {
    let path = socket_path(data_dir);
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Answers one request at a time.
pub fn listen(app: AppHandle, listener: UnixListener) {
    std::thread::spawn(move || {
        for (number, stream) in listener.incoming().flatten().enumerate() {
            // Closing a window takes a moment, so the next request must not reuse its name.
            if let Err(err) = answer(&app, stream, &format!("fingerprint-{number}")) {
                eprintln!("[desktop] 盲盒指纹请求中断: {err}");
            }
        }
    });
}

fn answer(app: &AppHandle, mut stream: UnixStream, label: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let request: Value = serde_json::from_str(&line).unwrap_or_default();
    let result = create(app, &request, label);
    close(app, label);
    let reply = match result {
        Ok(blackbox) => json!({ "blackbox": blackbox }),
        Err(reason) => json!({ "error": reason }),
    };
    writeln!(stream, "{reply}")
}

/// Waits until the window is gone: a new one created meanwhile can be closed along with it.
fn close(app: &AppHandle, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.destroy();
    }
    for _ in 0..100 {
        if app.get_webview_window(label).is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn is_onvo_host(host: &str) -> bool {
    host == "onvo.cn" || host.ends_with(".onvo.cn")
}

fn is_nio_page(url: &Url) -> bool {
    let nio = |host: &str| {
        ["nio.com", "nio.cn", "onvo.cn"].iter().any(|site| {
            host.strip_suffix(site)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    };
    url.scheme() == "https" && url.host_str().is_some_and(nio)
}

fn app_name_for_page(url: &Url) -> &'static str {
    match url.host_str() {
        Some(host) if is_onvo_host(host) => ONVO_APP_NAME,
        _ => NIO_APP_NAME,
    }
}

fn normalized_path(path: &str) -> &str {
    path.trim_end_matches('/')
}

/// Main-frame navigations allowed in the fingerprint window: `about:blank` and the exact host
/// and path we asked to open. Redirects to a login page (e.g. `auth.onvo.cn/login`) are blocked.
fn allowed_navigation(target: &Url, page: &Url) -> bool {
    if target.as_str() == "about:blank" {
        return true;
    }
    target.scheme() == "https"
        && target.host_str() == page.host_str()
        && normalized_path(target.path()) == normalized_path(page.path())
}

/// `encodeURIComponent` for cookie values and JS strings.
fn percent_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let literal = matches!(
            byte,
            b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')'
        );
        if literal {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

fn cookies_for(page: &Url, token: &str) -> Vec<Cookie<'static>> {
    if token.is_empty() {
        return Vec::new();
    }
    // Host-only cookie on the exact page host: `cookie` crate strips a leading dot from Domain,
    // and NSHTTPCookie treats a dot-less domain as host-only (not matching `app.*` when set to
    // `onvo.cn` / `nio.com`). Navigation in this window is limited to `page`'s host anyway.
    let domain = page.host_str().unwrap_or_default().to_string();
    if page.host_str().is_some_and(is_onvo_host) {
        // ONVO's H5 reads `JSON.parse(decodeURIComponent(alps-account-info)).access_token`
        // and redirects to `auth.onvo.cn/login` when it is absent.
        let value = percent_encode(&json!({ "access_token": token }).to_string());
        return vec![Cookie::build(("alps-account-info", value))
            .domain(domain)
            .path("/")
            .secure(true)
            .build()];
    }
    vec![Cookie::build(("nio-token-c", token.to_string()))
        .domain(domain)
        .path("/")
        .secure(true)
        .build()]
}

/// The page-side loader, bound to one `appName` and restricted to `host` + `path` so a redirect
/// to another page never injects a second `fm.js` or returns a fingerprint for the wrong URL.
fn loader_script(app_name: &str, page: &Url) -> String {
    let host = serde_json::to_string(page.host_str().unwrap_or("")).unwrap_or_default();
    let path = serde_json::to_string(normalized_path(page.path())).unwrap_or_default();
    let app = serde_json::to_string(app_name).unwrap_or_default();
    format!(
        r#"(function () {{
  function run() {{
    if (location.hostname !== {host}) return;
    if (location.pathname.replace(/\/+$/, '') !== {path}) return;
    if (window.__nioMateFpStarted) return;
    window.__nioMateFpStarted = true;
    var hostUrl = 'https://palm.nio.com';
    window._fmOpt = {{
      partner: 'nio', appName: {app}, fpHost: hostUrl,
      success: function (blackbox) {{
        location.href = 'nio-mate://fingerprint/?value=' + encodeURIComponent(String(blackbox || ''));
      }}
    }};
    var script = document.createElement('script');
    script.type = 'text/javascript';
    script.async = true;
    script.src = hostUrl + '/static/fm.js?t=' + (Date.now() / 36e5).toFixed(0);
    (document.head || document.documentElement).appendChild(script);
  }}
  if (document.head) run();
  else document.addEventListener('DOMContentLoaded', run);
}})();"#
    )
}

fn create(app: &AppHandle, request: &Value, label: &str) -> Result<String, String> {
    let page = request["page"]
        .as_str()
        .and_then(|page| page.parse::<Url>().ok())
        .filter(is_nio_page)
        .ok_or("盲盒页面地址无效")?;
    let app_name = app_name_for_page(&page);
    let user_agent = request["user_agent"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_USER_AGENT);
    let script = loader_script(app_name, &page);
    let failed = |err: tauri::Error| format!("无法打开盲盒页面: {err}");
    let (sender, result) = mpsc::channel();
    let blank = "about:blank".parse().expect("valid address");
    let nav_page = page.clone();
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
        .title("NIO Mate")
        .inner_size(390.0, 844.0)
        .user_agent(user_agent)
        .visible(false)
        .focused(false)
        .incognito(true)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .initialization_script(script)
        .on_navigation(move |target| {
            if target.scheme() == RESULT_SCHEME {
                let value = target.query_pairs().find(|(key, _)| key == "value");
                let _ = sender.send(value.map(|(_, value)| value.into_owned()));
                return false;
            }
            allowed_navigation(target, &nav_page)
        })
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .on_download(|_webview, _event| false)
        .on_permission_request(|_webview, _kind| PermissionResponse::Deny)
        .build()
        .map_err(failed)?;
    if let Some(token) = request["token"].as_str().filter(|token| !token.is_empty()) {
        for cookie in cookies_for(&page, token) {
            // Keeps the page from redirecting to a login page.
            window.set_cookie(cookie).map_err(failed)?;
        }
    }
    window.navigate(page).map_err(failed)?;
    match result.recv_timeout(TIMEOUT) {
        Ok(Some(value)) if !value.trim().is_empty() => Ok(value.trim().to_string()),
        Ok(_) => Err("盲盒指纹为空".to_string()),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("盲盒指纹生成超时".to_string()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("盲盒页面意外关闭".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nio_pages_are_opened() {
        let ok = |url: &str| is_nio_page(&url.parse().unwrap());
        assert!(ok("https://app.nio.com/x"));
        assert!(ok("https://nio.cn/"));
        assert!(ok("https://app.onvo.cn/x"));
        assert!(!ok("http://app.nio.com/x"));
        assert!(!ok("https://evilnio.com/"));
        assert!(!ok("https://evilonvo.cn/"));
        assert!(!ok("https://nio.com.evil.example/"));
    }

    #[test]
    fn navigation_is_limited_to_the_requested_page() {
        let onvo: Url =
            "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing"
                .parse()
                .unwrap();
        assert!(allowed_navigation(
            &"about:blank".parse::<Url>().unwrap(),
            &onvo
        ));
        assert!(allowed_navigation(
            &"https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing?from=1"
                .parse()
                .unwrap(),
            &onvo
        ));
        // Login redirect must be blocked.
        assert!(!allowed_navigation(
            &"https://auth.onvo.cn/login?redirect_url=x".parse().unwrap(),
            &onvo
        ));
        assert!(!allowed_navigation(
            &"https://app.onvo.cn/other-page".parse().unwrap(),
            &onvo
        ));
    }

    #[test]
    fn onvo_cookie_matches_the_h5_login_reader_and_nio_stays_unchanged() {
        let onvo: Url =
            "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing"
                .parse()
                .unwrap();
        let cookies = cookies_for(&onvo, "tok-abc+/");
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0].name(), "alps-account-info");
        assert_eq!(cookies[0].domain(), Some("app.onvo.cn"));
        let decoded = nio_auth::decode_uri_component(cookies[0].value()).unwrap();
        let parsed: Value = serde_json::from_str(&decoded).unwrap();
        assert_eq!(parsed["access_token"], "tok-abc+/");

        let nio: Url = "https://app.nio.com/app/community_app_h5/x"
            .parse()
            .unwrap();
        let nio_cookies = cookies_for(&nio, "nio-tok");
        assert_eq!(nio_cookies.len(), 1);
        assert_eq!(nio_cookies[0].name(), "nio-token-c");
        assert_eq!(nio_cookies[0].domain(), Some("app.nio.com"));
        assert!(cookies_for(&onvo, "").is_empty());
    }

    #[test]
    fn loader_script_binds_app_name_and_rejects_other_pages() {
        let onvo: Url =
            "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing"
                .parse()
                .unwrap();
        let script = loader_script(app_name_for_page(&onvo), &onvo);
        assert_eq!(app_name_for_page(&onvo), ONVO_APP_NAME);
        assert!(script.contains("\"alps-personalized-marketing-h5\""));
        assert!(script.contains("location.hostname !== \"app.onvo.cn\""));
        assert!(script.contains("/personalized_marketing/module_10014/hundred-day-marketing"));

        let nio: Url = "https://app.nio.com/app/community_app_h5/x"
            .parse()
            .unwrap();
        assert_eq!(app_name_for_page(&nio), NIO_APP_NAME);
    }
}
