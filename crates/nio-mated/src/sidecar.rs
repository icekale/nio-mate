use nio_auth::SiteLogin;
use nio_sidecar::{read_message_line, run_sidecar, run_sidecar_with_lines, SidecarSpec};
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
    pub login_script: PathBuf,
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
            login_script: PathBuf::from(env("NIO_LOGIN_SCRIPT", "/app/protocol-login.cjs")),
            runtime_dir: PathBuf::from(env("NIO_SIDECAR_RUNTIME_DIR", "/tmp")),
            display: env("NIO_SIDECAR_DISPLAY", "99").parse().unwrap_or(99),
        }
    }

    /// Runs the protocol login helper (SMS code / password login) and returns its result.
    pub fn protocol_login(&self, input: &Value) -> Result<Value, String> {
        self.run_helper(
            input,
            "无法连接蔚来登录服务，请稍后重试",
            "登录失败，请稍后重试",
        )
    }

    /// Opens the activity page in a real browser and returns its device fingerprint.
    pub fn mystery_box_blackbox(&self, input: &Value) -> Result<String, String> {
        const FAILED: &str = "未能生成同盾 Black-Box";
        let result = self.run_helper(input, FAILED, FAILED)?;
        result
            .get("blackbox")
            .and_then(Value::as_str)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| FAILED.to_string())
    }

    fn run_helper(&self, input: &Value, no_answer: &str, failed: &str) -> Result<Value, String> {
        let mut spec = SidecarSpec::new(&self.program);
        spec.args = vec![self.login_script.to_string_lossy().to_string()];
        spec.timeout = Duration::from_secs(90);
        spec.term_grace = Duration::from_secs(4);
        spec.runtime_dir = self.runtime_dir.clone();
        let output = run_sidecar(
            &spec,
            Some(&input.to_string()),
            Arc::new(AtomicBool::new(false)),
        )?;
        let message = read_message_line(&output.stdout).ok_or_else(|| no_answer.to_string())?;
        if message.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(message
            .get("message")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .unwrap_or(failed)
            .to_string())
    }

    /// Runs one browser worker visit. `renew` shortens the timeout to 60s.
    pub fn run_visit(
        &self,
        prior_state: Option<&Value>,
        renew: bool,
        cancel: Arc<AtomicBool>,
    ) -> Result<Option<SiteLogin>, String> {
        self.run_visit_with_ready(prior_state, renew, cancel, None::<fn()>)
    }

    /// Runs one visit and invokes `on_ready` when the browser worker reports the login
    /// surface is ready to be shared over `/screen`.
    pub fn run_visit_with_ready<F: Fn() + Send + 'static>(
        &self,
        prior_state: Option<&Value>,
        renew: bool,
        cancel: Arc<AtomicBool>,
        on_ready: Option<F>,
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
        let output = run_sidecar_with_lines(&spec, Some(&input), cancel, move |line| {
            if let Ok(message) = serde_json::from_str::<Value>(line) {
                if message.get("type").and_then(Value::as_str) == Some("ready") {
                    if let Some(callback) = on_ready.as_ref() {
                        callback();
                    }
                }
            }
        })?;
        if output.cancelled {
            return Err(String::new());
        }
        if output.timed_out {
            eprintln!("[nio-mated] 官网会话助手超时");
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
                Some("failed") => {
                    let reason = message.get("reason").and_then(Value::as_str);
                    eprintln!(
                        "[nio-mated] 官网会话助手失败: {}",
                        reason.unwrap_or("未知原因")
                    );
                    return Err("无法加载蔚来登录组件，请稍后重试".to_string());
                }
                _ => {}
            }
        }
        if output.status != Some(0) {
            eprintln!("[nio-mated] 官网会话助手异常退出: {:?}", output.status);
            return Err("无法加载蔚来登录组件，请稍后重试".to_string());
        }
        Ok(None)
    }
}
