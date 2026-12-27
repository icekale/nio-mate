//! NIO only opens a mystery box for a request that carries the fingerprint its activity page
//! collects on the device. The Mac app has a web view for that page; the Docker image has a
//! headless Chromium. It runs only for these seconds, reaches nothing but NIO, is not given the
//! login and does not pretend to be another device.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const PROGRAM: &str = "/usr/bin/chromium-headless-shell";
const TIMEOUT: Duration = Duration::from_secs(30);
const ARGS: &[&str] = &[
    "--remote-debugging-pipe",
    // The container has no privileges to give up, which the browser's own sandbox would need.
    "--no-sandbox",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--lang=zh-CN",
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE *.nio.com , EXCLUDE *.nio.cn",
];
/// The browser takes commands on descriptor 3 and answers on 4.
const START: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null"#;
/// The same steps as the page's own `getBlackBox()`.
const SCRIPT: &str = r#"new Promise(function (resolve, reject) {
  function run() {
    var host = 'https://palm.nio.com';
    window._fmOpt = {
      partner: 'nio', appName: 'community-app-h5', fpHost: host,
      success: function (blackbox) { resolve(String(blackbox || '')); }
    };
    var script = document.createElement('script');
    script.async = true;
    script.onerror = reject;
    script.src = host + '/static/fm.js?t=' + (Date.now() / 36e5).toFixed(0);
    document.head.appendChild(script);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run);
  else run();
})"#;

pub fn installed() -> Option<PathBuf> {
    Some(PathBuf::from(PROGRAM)).filter(|program| program.is_file())
}

/// Opens `page` and returns the fingerprint. A page that did not load gets a second chance.
pub async fn fingerprint(program: &Path, page: &str) -> Result<String, String> {
    let profile = std::env::temp_dir().join(format!("nio-browser-{}", std::process::id()));
    let mut result = Err(String::new());
    for _ in 0..2 {
        let _ = std::fs::remove_dir_all(&profile);
        result = tokio::time::timeout(TIMEOUT, collect(program, page, &profile))
            .await
            .unwrap_or_else(|_| Err("盲盒指纹生成超时".to_string()));
        if result.is_ok() {
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&profile);
    result
}

async fn collect(program: &Path, page: &str, profile: &Path) -> Result<String, String> {
    let mut browser = Browser::start(program, profile)?;
    let target = json!({"url": "about:blank"});
    let target = browser.call(None, "Target.createTarget", target).await?;
    let target = json!({"targetId": target["targetId"], "flatten": true});
    let attached = browser.call(None, "Target.attachToTarget", target).await?;
    let session = attached["sessionId"].as_str();
    let opened = browser
        .call(session, "Page.navigate", json!({"url": page}))
        .await?;
    if let Some(error) = opened["errorText"].as_str().filter(|text| !text.is_empty()) {
        return Err(format!("无法打开盲盒页面: {error}"));
    }
    let script = json!({"expression": SCRIPT, "awaitPromise": true, "returnByValue": true});
    let answer = browser.call(session, "Runtime.evaluate", script).await?;
    let _ = browser.child.kill().await;
    match answer["result"]["value"].as_str().map(str::trim) {
        Some(blackbox) if !blackbox.is_empty() => Ok(blackbox.to_string()),
        _ => Err("未能生成盲盒指纹".to_string()),
    }
}

struct Browser {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    last_id: u64,
}

impl Browser {
    fn start(program: &Path, profile: &Path) -> Result<Self, String> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", START])
            .arg(program)
            .args(ARGS)
            .arg(format!("--user-data-dir={}", profile.display()))
            // Its own environment holds the access password.
            .env_clear()
            .env("HOME", profile)
            .envs(std::env::var_os("TZ").map(|zone| ("TZ", zone)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| format!("无法启动浏览器: {err}"))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        Ok(Self {
            child,
            input: input.expect("piped"),
            output: BufReader::new(output.expect("piped")),
            last_id: 0,
        })
    }

    /// Sends one DevTools command and waits for its answer; events in between are ignored.
    async fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.last_id += 1;
        let mut message = json!({"id": self.last_id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let gone = |_| "浏览器意外退出".to_string();
        let line = format!("{message}\0");
        self.input.write_all(line.as_bytes()).await.map_err(gone)?;
        loop {
            let mut bytes = Vec::new();
            if self.output.read_until(0, &mut bytes).await.map_err(gone)? == 0 {
                return Err("浏览器意外退出".to_string());
            }
            bytes.pop();
            let mut answer: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            if answer["id"] != self.last_id {
                continue;
            }
            return match answer["error"]["message"].as_str() {
                Some(error) => Err(format!("浏览器: {error}")),
                None => Ok(answer["result"].take()),
            };
        }
    }
}
