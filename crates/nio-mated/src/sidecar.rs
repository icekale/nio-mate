use nio_auth::SiteLogin;
use nio_sidecar::{read_message_line, run_sidecar, SidecarSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct SidecarRunner {
    pub program: String,
    pub bridge_script: PathBuf,
    pub browser_script: PathBuf,
    pub runtime_dir: PathBuf,
    pub display: u32,
}

impl SidecarRunner {
    pub fn from_env() -> Self {
        let env = |key: &str, fallback: &str| {
            std::env::var(key)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        Self {
            program: env("NIO_SIDECAR_PROGRAM", "node"),
            bridge_script: PathBuf::from(env("NIO_SIDECAR_BRIDGE", "/app/bridge.cjs")),
            browser_script: PathBuf::from(env("NIO_SIDECAR_BROWSER", "/app/browser.cjs")),
            runtime_dir: PathBuf::from(env("NIO_SIDECAR_RUNTIME_DIR", "/tmp")),
            display: env("NIO_SIDECAR_DISPLAY", "99").parse().unwrap_or(99),
        }
    }

    /// Runs one browser worker visit. `renew` shortens the timeout to 60s.
    pub fn run_visit(
        &self,
        prior_state: Option<&Value>,
        renew: bool,
        cancel: Arc<AtomicBool>,
    ) -> Result<Option<SiteLogin>, String> {
        let mut spec = SidecarSpec::new(&self.program);
        spec.args = vec![
            self.bridge_script.to_string_lossy().to_string(),
            self.browser_script.to_string_lossy().to_string(),
        ];
        spec.timeout = Duration::from_secs(if renew { 60 } else { 300 });
        spec.term_grace = Duration::from_secs(4);
        spec.display = Some(self.display);
        spec.runtime_dir = self.runtime_dir.clone();
        let input = json!({"state": prior_state}).to_string();
        let output = run_sidecar(&spec, Some(&input), cancel)?;
        if output.cancelled {
            return Err(String::new());
        }
        if output.timed_out {
            return Err(if renew {
                "官网会话检查超时".to_string()
            } else {
                "登录已超时，请重试".to_string()
            });
        }
        if let Some(message) = read_message_line(&output.stdout) {
            match message.get("type").and_then(Value::as_str) {
                Some("done") => {
                    let result = message.get("result").cloned().unwrap_or(Value::Null);
                    if result.is_null() {
                        return Ok(None);
                    }
                    return serde_json::from_value(result)
                        .map(Some)
                        .map_err(|e| e.to_string());
                }
                Some("failed") => return Err("无法加载蔚来登录组件，请稍后重试".to_string()),
                _ => {}
            }
        }
        if output.status != Some(0) {
            return Err("无法加载蔚来登录组件，请稍后重试".to_string());
        }
        Ok(None)
    }
}
