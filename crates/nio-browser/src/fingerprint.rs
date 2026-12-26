//! The device fingerprint (同盾 Black-Box) that NIO's gateway expects with a login and when a
//! mystery box is opened. The official pages load a script that returns it; this does the same in
//! a real browser and never reuses a value.

use crate::chromium::{find_browser, NO_SANDBOX};
use crate::page::{Device, Page};
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

const LOTTERY_PAGE: &str =
    "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page";
const ANDROID_UA: &str = "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
const IOS_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1";
const DESKTOP_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct FingerprintRequest {
    pub page_url: String,
    pub app_name: &'static str,
    pub device: FingerprintDevice,
    /// Credential for the page's cookie, so that it does not redirect to a login.
    pub token: Option<String>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintDevice {
    Android,
    Ios,
    Desktop,
}

impl FingerprintRequest {
    /// The fingerprint of the website's login form.
    pub fn login(timeout: Duration) -> Self {
        Self {
            page_url: crate::SITE.to_string(),
            app_name: "nio_h5_login",
            device: FingerprintDevice::Desktop,
            token: None,
            timeout,
        }
    }

    pub fn mystery_box(page_url: String, ios: bool, token: Option<String>) -> Self {
        Self {
            page_url,
            app_name: "community-app-h5",
            device: if ios {
                FingerprintDevice::Ios
            } else {
                FingerprintDevice::Android
            },
            token,
            timeout: Duration::from_secs(20),
        }
    }
}

impl FingerprintDevice {
    fn emulation(self) -> Device {
        let mobile = self != Self::Desktop;
        let (agent, platform, version, architecture) = match self {
            Self::Android => (ANDROID_UA, "Android", "15", "arm"),
            Self::Ios => (IOS_UA, "iOS", "18_7", "arm"),
            Self::Desktop => (DESKTOP_UA, "macOS", "10_15_7", "x64"),
        };
        let (width, height, scale) = if mobile {
            (390, 844, 3)
        } else {
            (1280, 800, 1)
        };
        Device {
            user_agent: agent.to_string(),
            metadata: json!({
                "mobile": mobile, "model": "", "architecture": architecture,
                "platform": platform, "platformVersion": version,
            }),
            width,
            height,
            scale,
            mobile,
        }
    }
}

/// The activity page as the app opens it for one draw; `custom` replaces the built-in address.
pub fn activity_page_url(plan_id: Option<&str>, custom: Option<&str>) -> Result<String, String> {
    let custom = custom.map(str::trim).filter(|url| !url.is_empty());
    let mut url = Url::parse(custom.unwrap_or(LOTTERY_PAGE)).map_err(|err| err.to_string())?;
    let mut set = |key: &str, value: &str| {
        let others: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(name, _)| name != key)
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(others)
            .append_pair(key, value);
    };
    if let Some(plan) = plan_id.filter(|id| !id.is_empty()) {
        set("drawing_task_id", plan);
    }
    if custom.is_none() {
        set("is_nav_show", "false");
        set("wv", "lg");
    }
    Ok(url.into())
}

/// The same steps as the official page's own `getBlackBox()`.
fn loader_script(app_name: &str, timeout: Duration) -> String {
    format!(
        r#"new Promise(function (resolve, reject) {{
  var host = "https://palm.nio.com";
  var timer = setTimeout(function () {{ reject(new Error("同盾指纹生成超时")); }}, {timeout});
  window._fmOpt = {{
    partner: "nio", appName: {app}, fpHost: host,
    success: function (blackbox) {{ clearTimeout(timer); resolve(String(blackbox || "")); }}
  }};
  var script = document.createElement("script");
  script.type = "text/javascript";
  script.async = true;
  script.src = host + "/static/fm.js?t=" + (Date.now() / 36e5).toFixed(0);
  var first = document.getElementsByTagName("script")[0];
  (first && first.parentNode ? first.parentNode : document.head).insertBefore(script, first);
}})"#,
        app = json!(app_name),
        timeout = timeout.as_millis(),
    )
}

pub fn fingerprint(request: &FingerprintRequest) -> Result<String, String> {
    let program = find_browser().ok_or("未找到 Chrome 或 Chromium，无法生成同盾指纹")?;
    let mut args = vec![
        "--headless",
        "--hide-scrollbars",
        "--mute-audio",
        "--disable-blink-features=AutomationControlled",
    ];
    let mut page = match Page::open(&program, &args) {
        // Only NIO's own page is opened here, so a system without sandbox support is acceptable.
        Err(reason) if reason == NO_SANDBOX => {
            args.push("--no-sandbox");
            Page::open(&program, &args)
        }
        opened => opened,
    }?;
    page.emulate(Some(&request.device.emulation()))?;
    if let Some(token) = &request.token {
        page.set_cookie(json!({
            "name": "nio-token-c", "value": token, "domain": ".nio.com", "path": "/",
            "secure": true, "sameSite": "Lax",
        }))?;
    }
    page.navigate(&request.page_url)?;
    page.wait_for(
        "document.readyState !== 'loading'",
        Duration::from_secs(30),
        "页面加载",
    )?;
    let value = page.evaluate_within(
        &loader_script(request.app_name, request.timeout),
        request.timeout + Duration::from_secs(5),
    )?;
    match value {
        Value::String(text) if !text.trim().is_empty() => Ok(text.trim().to_string()),
        _ => Err("同盾指纹为空".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_page_matches_the_one_the_app_opens() {
        let url = activity_page_url(Some("plan 1"), None).unwrap();
        let url = Url::parse(&url).unwrap();
        let query: Vec<_> = url.query_pairs().into_owned().collect();
        let pair = |key: &str, value: &str| (key.to_string(), value.to_string());
        assert_eq!(url.host_str(), Some("app.nio.com"));
        assert_eq!(
            query,
            [
                pair("drawing_task_id", "plan 1"),
                pair("is_nav_show", "false"),
                pair("wv", "lg")
            ]
        );
        let custom = activity_page_url(
            Some("p2"),
            Some("https://app.nio.com/x?drawing_task_id=old&a=1"),
        );
        assert_eq!(
            custom.unwrap(),
            "https://app.nio.com/x?a=1&drawing_task_id=p2"
        );
    }
}
