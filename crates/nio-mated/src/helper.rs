//! The short-lived helper processes. The service starts itself again for work that may need a
//! browser, so that everything belonging to it can be ended together. They read one JSON document
//! from stdin and answer with JSON lines on stdout.

use crate::login::{DeviceIdentity, LoginClient};
use crate::sidecar::SidecarRunner;
use nio_browser::{activity_page_url, fingerprint, FingerprintRequest};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

pub const VISIT: &str = "browser-visit";
pub const LOGIN: &str = "login-helper";

fn read_input() -> Value {
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    serde_json::from_str(&line).unwrap_or_default()
}

fn send(message: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

/// Visits the official website, see [`nio_browser::visit`].
pub fn visit() {
    let input = read_input();
    let state = Some(&input["state"]).filter(|state| state.is_object());
    let runner = SidecarRunner::from_env();
    let result = nio_browser::visit(state, runner.display, &runner.runtime_dir, || {
        send(json!({"type": "ready"}))
    });
    send(match result {
        Ok(site) => json!({"type": "done", "result": site}),
        Err(reason) => json!({"type": "failed", "reason": reason}),
    });
}

/// Sends an SMS code, signs in, or fetches a device fingerprint.
pub fn login() {
    let input = read_input();
    send(match answer(&input) {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(message) => json!({"ok": false, "message": message}),
    });
}

fn answer(input: &Value) -> Result<Value, String> {
    let given = |key: &str| input[key].as_str().filter(|value| !value.is_empty());
    let runtime = tokio::runtime::Runtime::new().map_err(|err| err.to_string())?;
    match input["action"].as_str() {
        Some("send-code") => runtime.block_on(LoginClient::new()?.send_code(input)),
        Some("mystery-box-blackbox") => {
            let page = activity_page_url(given("planId"), given("pageUrl"))?;
            let request = FingerprintRequest::mystery_box(
                page,
                input["channel"] == "iOS",
                given("token").map(str::to_string),
            );
            Ok(json!({"blackbox": fingerprint(&request)?}))
        }
        Some("login") => {
            let data_dir = std::env::var("NIO_DATA_DIR").unwrap_or_default();
            let data_dir = Some(data_dir.trim()).filter(|dir| !dir.is_empty());
            let device = DeviceIdentity::load(&PathBuf::from(data_dir.unwrap_or("/data")));
            // NIO also accepts a login without a fingerprint, for example without a browser.
            let blackbox = fingerprint(&FingerprintRequest::login(Duration::from_secs(8)))
                .unwrap_or_else(|reason| {
                    eprintln!("[nio-mated] 未取得登录指纹: {reason}");
                    String::new()
                });
            runtime.block_on(LoginClient::new()?.login(input, &device, &blackbox))
        }
        _ => Err("未知操作".to_string()),
    }
}
