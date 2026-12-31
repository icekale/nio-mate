//! NIO only opens a mystery box for a request that carries the fingerprint its activity page
//! collects on the device. `nio-mated` asks for one over a socket in the data directory; a hidden
//! window then opens that page in the system's web view and lets NIO's own script produce it.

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
/// The page hands the result over by navigating to an address only this window understands, so it
/// needs no access to the app.
const RESULT_SCHEME: &str = "nio-mate";
/// The same steps as the page's own `getBlackBox()`.
const SCRIPT: &str = r#"(function () {
  var onvo = /(^|\.)onvo\.cn$/.test(location.hostname);
  if (!onvo && !/(^|\.)nio\.(com|cn)$/.test(location.hostname)) return;
  function report(value) {
    location.href = 'nio-mate://fingerprint/?value=' + encodeURIComponent(value);
  }
  function run() {
    var host = 'https://palm.nio.com';
    window._fmOpt = {
      partner: 'nio', appName: onvo ? 'alps-personalized-marketing-h5' : 'community-app-h5', fpHost: host,
      success: function (blackbox) { report(String(blackbox || '')); }
    };
    var script = document.createElement('script');
    script.async = true;
    script.src = host + '/static/fm.js?t=' + (Date.now() / 36e5).toFixed(0);
    document.head.appendChild(script);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run);
  else run();
})();"#;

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

fn is_nio_page(url: &Url) -> bool {
    let nio = |host: &str| {
        ["nio.com", "nio.cn", "onvo.cn"].iter().any(|site| {
            host.strip_suffix(site)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    };
    url.scheme() == "https" && url.host_str().is_some_and(nio)
}

fn create(app: &AppHandle, request: &Value, label: &str) -> Result<String, String> {
    let page = request["page"]
        .as_str()
        .and_then(|page| page.parse::<Url>().ok())
        .filter(is_nio_page)
        .ok_or("盲盒页面地址无效")?;
    let failed = |err: tauri::Error| format!("无法打开盲盒页面: {err}");
    let (sender, result) = mpsc::channel();
    let blank = "about:blank".parse().expect("valid address");
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
        .title("NIO Mate")
        .inner_size(390.0, 844.0)
        .visible(false)
        .focused(false)
        .incognito(true)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .initialization_script(SCRIPT)
        .on_navigation(move |target| {
            if target.scheme() == RESULT_SCHEME {
                let value = target.query_pairs().find(|(key, _)| key == "value");
                let _ = sender.send(value.map(|(_, value)| value.into_owned()));
                return false;
            }
            is_nio_page(target) || target.as_str() == "about:blank"
        })
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .on_download(|_webview, _event| false)
        .on_permission_request(|_webview, _kind| PermissionResponse::Deny)
        .build()
        .map_err(failed)?;
    if let Some(token) = request["token"].as_str().filter(|token| !token.is_empty()) {
        // Keeps the page from sending the visitor to a login.
        let cookie = Cookie::build(("nio-token-c", token))
            .domain(".nio.com")
            .path("/")
            .secure(true)
            .build();
        window.set_cookie(cookie).map_err(failed)?;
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
}
