//! One browser tab and the rules for what it may load.

use crate::chromium::Chromium;
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};
use url::Url;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// A transparent 1×1 GIF.
const BLANK_IMAGE: &str = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/// What happens to a request of the website visit.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Continue,
    Abort,
    BlankImage,
}

pub fn is_nio_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["nio.cn", "nio.com"].iter().any(|site| {
        host == *site
            || host
                .strip_suffix(site)
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

pub fn judge_request(url: &str, kind: &str, main_document: bool) -> Verdict {
    let Ok(url) = Url::parse(url) else {
        return Verdict::Abort;
    };
    let host = url.host_str().unwrap_or("");
    if url.scheme() != "https" || kind == "Media" {
        return Verdict::Abort;
    }
    // Skip the homepage configurator and hero images, but leave login and challenges intact.
    if kind == "Image" && host.starts_with("cdn-public") && url.path().starts_with("/www-nio-cn/") {
        return Verdict::BlankImage;
    }
    if main_document && !is_nio_host(host) {
        return Verdict::Abort;
    }
    Verdict::Continue
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interception {
    Off,
    /// Every document is an empty page, to fill in stored data before the site runs.
    Empty,
    Website,
}

/// How the page presents itself; the fields mirror the DevTools emulation commands.
pub struct Device {
    pub user_agent: String,
    pub metadata: Value,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub mobile: bool,
}

pub struct Page {
    browser: Chromium,
    session: String,
    target: String,
    main_frame: String,
    interception: Interception,
    /// Sent to the page and to every frame that runs in a process of its own.
    setup: Vec<(&'static str, Value)>,
    main_status: Option<i64>,
}

impl Page {
    pub fn open(program: &Path, args: &[&str]) -> Result<Self, String> {
        let browser = Chromium::launch(program, args)?;
        let mut page = Self {
            browser,
            session: String::new(),
            target: String::new(),
            main_frame: String::new(),
            interception: Interception::Off,
            setup: Vec::new(),
            main_status: None,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        page.target = loop {
            let targets = page.call_browser("Target.getTargets", json!({}))?;
            let found = targets["targetInfos"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|target| target["type"] == "page")
                .and_then(|target| target["targetId"].as_str());
            if let Some(id) = found {
                break id.to_string();
            }
            if Instant::now() > deadline {
                return Err("浏览器没有打开页面".to_string());
            }
            page.run_for(Duration::from_millis(50))?;
        };
        let attached = page.call_browser(
            "Target.attachToTarget",
            json!({"targetId": page.target, "flatten": true}),
        )?;
        page.session = attached["sessionId"].as_str().unwrap_or("").to_string();
        let tree = page.call("Page.getFrameTree", json!({}))?;
        page.main_frame = tree["frameTree"]["frame"]["id"]
            .as_str()
            .unwrap_or("")
            .to_string();
        page.call("Page.enable", json!({}))?;
        page.call("Network.enable", json!({}))?;
        page.call_browser("Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        page.call_browser("Browser.grantPermissions", json!({"permissions": []}))?;
        page.call_browser("Target.setDiscoverTargets", json!({"discover": true}))?;
        Ok(page)
    }

    /// Applies the language, and optionally a device, to the page and its frames.
    pub fn emulate(&mut self, device: Option<&Device>) -> Result<(), String> {
        let (agent, metadata) = match device {
            Some(device) => (device.user_agent.clone(), Some(&device.metadata)),
            None => {
                let version = self.call_browser("Browser.getVersion", json!({}))?;
                let agent = version["userAgent"].as_str().unwrap_or("").to_string();
                (agent, None)
            }
        };
        let mut agent = json!({"userAgent": agent, "acceptLanguage": "zh-CN"});
        if let Some(metadata) = metadata {
            agent["userAgentMetadata"] = metadata.clone();
        }
        self.setup = vec![
            ("Network.setUserAgentOverride", agent),
            ("Emulation.setLocaleOverride", json!({"locale": "zh-CN"})),
            ("Network.setBypassServiceWorker", json!({"bypass": true})),
        ];
        for (method, params) in self.setup.clone() {
            self.call(method, params)?;
        }
        if let Some(device) = device {
            self.call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": device.width, "height": device.height,
                    "screenWidth": device.width, "screenHeight": device.height,
                    "deviceScaleFactor": device.scale, "mobile": device.mobile,
                    "screenOrientation": {"type": "portraitPrimary", "angle": 0},
                }),
            )?;
            if device.mobile {
                self.call(
                    "Emulation.setTouchEmulationEnabled",
                    json!({"enabled": true}),
                )?;
            }
        }
        Ok(())
    }

    /// Requests only leave the page as [`judge_request`] allows.
    pub fn guard_requests(&mut self) -> Result<(), String> {
        self.setup
            .push(("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]})));
        self.interception = Interception::Website;
        self.call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}))?;
        self.call(
            "Target.setAutoAttach",
            json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}),
        )?;
        Ok(())
    }

    /// Runs `script` on an empty page of `origin`, without contacting it.
    pub fn on_empty_page(&mut self, origin: &str, script: &str) -> Result<(), String> {
        let before = std::mem::replace(&mut self.interception, Interception::Empty);
        let result = self
            .navigate(origin)
            .and_then(|_| self.evaluate(script).map(|_| ()));
        self.interception = before;
        result
    }

    /// Navigates and returns the HTTP status of the document.
    pub fn navigate(&mut self, url: &str) -> Result<Option<i64>, String> {
        self.main_status = None;
        let result = self.call("Page.navigate", json!({"url": url}))?;
        if let Some(error) = result["errorText"].as_str().filter(|text| !text.is_empty()) {
            return Err(format!("{error} at {url}"));
        }
        // The response event can trail the reply by a moment.
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.main_status.is_none() && Instant::now() < deadline {
            self.run_for(Duration::from_millis(20))?;
        }
        Ok(self.main_status)
    }

    pub fn evaluate(&mut self, script: &str) -> Result<Value, String> {
        self.evaluate_within(script, CALL_TIMEOUT)
    }

    /// Runs `script` in the page and waits for its promise.
    pub fn evaluate_within(&mut self, script: &str, timeout: Duration) -> Result<Value, String> {
        let result = self.call_within(
            "Runtime.evaluate",
            json!({"expression": script, "returnByValue": true, "awaitPromise": true}),
            timeout,
        )?;
        if let Some(details) = result.get("exceptionDetails") {
            let text = details["exception"]["description"]
                .as_str()
                .or(details["text"].as_str())
                .unwrap_or("页面脚本出错");
            let line = text.lines().next().unwrap_or(text);
            return Err(line.trim_start_matches("Error: ").to_string());
        }
        Ok(result["result"]["value"].clone())
    }

    /// Waits until `script` returns something truthy. Errors while the page changes don't count.
    pub fn wait_for(
        &mut self,
        script: &str,
        timeout: Duration,
        what: &str,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + timeout;
        let mut last = Value::Null;
        while Instant::now() < deadline {
            match self.evaluate(script) {
                Ok(Value::Null | Value::Bool(false)) => {}
                Ok(value) => return Ok(value),
                Err(err) if err.contains("已退出") => return Err(err),
                Err(err) => last = json!(err),
            }
            self.run_for(Duration::from_millis(100))?;
        }
        let detail = last
            .as_str()
            .map_or(String::new(), |err| format!("（{err}）"));
        Err(format!("等待{what}超时{detail}"))
    }

    pub fn set_cookie(&mut self, cookie: Value) -> Result<(), String> {
        self.call_browser("Storage.setCookies", json!({"cookies": [cookie]}))
            .map(|_| ())
    }

    pub fn cookies(&mut self) -> Result<Vec<Value>, String> {
        let result = self.call_browser("Storage.getCookies", json!({}))?;
        Ok(result["cookies"].as_array().cloned().unwrap_or_default())
    }

    pub fn click(&mut self, x: f64, y: f64) -> Result<(), String> {
        for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
            let button = if kind == "mouseMoved" { "none" } else { "left" };
            self.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": button, "buttons": buttons,
                    "clickCount": i32::from(button == "left")}),
            )?;
        }
        Ok(())
    }

    /// Handles browser events for a while.
    pub fn run_for(&mut self, time: Duration) -> Result<(), String> {
        let deadline = Instant::now() + time;
        while let Some(message) = self.browser.next(deadline)? {
            self.handle(message)?;
        }
        Ok(())
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(method, params, CALL_TIMEOUT)
    }

    fn call_within(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let session = self.session.clone();
        self.request(Some(&session), method, params, timeout)
    }

    fn call_browser(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.request(None, method, params, CALL_TIMEOUT)
    }

    fn request(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let id = self.browser.post(session, method, params)?;
        let deadline = Instant::now() + timeout;
        while let Some(message) = self.browser.next(deadline)? {
            if message["id"].as_u64() != Some(id) {
                self.handle(message)?;
                continue;
            }
            return match message["error"]["message"].as_str() {
                Some(error) => Err(format!("{method}: {error}")),
                None => Ok(message["result"].clone()),
            };
        }
        Err(format!("{method}: 浏览器没有响应"))
    }

    fn handle(&mut self, message: Value) -> Result<(), String> {
        let params = &message["params"];
        let session = message["sessionId"].as_str().unwrap_or("");
        match message["method"].as_str().unwrap_or("") {
            "Fetch.requestPaused" => self.answer_request(session, params)?,
            "Network.responseReceived"
                if params["type"] == "Document"
                    && params["frameId"].as_str() == Some(&self.main_frame) =>
            {
                self.main_status = params["response"]["status"].as_i64();
            }
            // Frames of other sites run in their own process and start paused, so that the same
            // rules apply before their first request.
            "Target.attachedToTarget" => {
                let child = params["sessionId"].as_str().unwrap_or("").to_string();
                if child != self.session && params["targetInfo"]["type"] == "iframe" {
                    for (method, params) in self.setup.clone() {
                        self.browser.post(Some(&child), method, params)?;
                    }
                    self.browser.post(
                        Some(&child),
                        "Target.setAutoAttach",
                        json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}),
                    )?;
                }
                if params["waitingForDebugger"] == true {
                    let run = "Runtime.runIfWaitingForDebugger";
                    self.browser.post(Some(&child), run, json!({}))?;
                }
            }
            // The site opens nothing we need in a second tab.
            "Target.targetCreated"
                if params["targetInfo"]["type"] == "page"
                    && params["targetInfo"]["targetId"].as_str() != Some(&self.target) =>
            {
                let id = params["targetInfo"]["targetId"].clone();
                self.browser
                    .post(None, "Target.closeTarget", json!({"targetId": id}))?;
            }
            "Target.targetDestroyed" if params["targetId"].as_str() == Some(&self.target) => {
                return Err("浏览器已退出".to_string());
            }
            "Inspector.targetCrashed" if session == self.session => {
                return Err("页面崩溃".to_string());
            }
            _ => {}
        }
        Ok(())
    }

    fn answer_request(&mut self, session: &str, params: &Value) -> Result<(), String> {
        let id = &params["requestId"];
        let kind = params["resourceType"].as_str().unwrap_or("");
        let url = params["request"]["url"].as_str().unwrap_or("");
        let fulfill = |kind: &str, body: &str| {
            json!({
                "requestId": id, "responseCode": 200, "body": body,
                "responseHeaders": [{"name": "Content-Type", "value": kind}],
            })
        };
        let (method, answer) = match self.interception {
            Interception::Empty => ("Fetch.fulfillRequest", fulfill("text/html", "")),
            Interception::Off => ("Fetch.continueRequest", json!({"requestId": id})),
            Interception::Website => {
                let main = kind == "Document" && params["frameId"] == json!(self.main_frame);
                match judge_request(url, kind, main) {
                    Verdict::Continue => ("Fetch.continueRequest", json!({"requestId": id})),
                    Verdict::BlankImage => {
                        ("Fetch.fulfillRequest", fulfill("image/gif", BLANK_IMAGE))
                    }
                    Verdict::Abort => (
                        "Fetch.failRequest",
                        json!({"requestId": id, "errorReason": "Aborted"}),
                    ),
                }
            }
        };
        self.browser.post(Some(session), method, answer).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_stay_on_https_and_the_tab_on_the_official_site() {
        let site = "https://www.nio.cn/";
        assert_eq!(judge_request(site, "Document", true), Verdict::Continue);
        for other in [
            "https://www.nio.cn.evil.test/",
            "https://notnio.cn/",
            "nonsense",
        ] {
            assert_eq!(judge_request(other, "Document", true), Verdict::Abort);
        }
        // The captcha comes from another site, but in a frame.
        let captcha = "https://cstaticdun.126.net/load.min.js";
        assert_eq!(judge_request(captcha, "Script", false), Verdict::Continue);
        assert_eq!(judge_request(captcha, "Document", false), Verdict::Continue);
        let insecure = "http://www.nio.cn/a.js";
        assert_eq!(judge_request(insecure, "Script", false), Verdict::Abort);
        assert_eq!(judge_request(site, "Media", false), Verdict::Abort);
        let hero = "https://cdn-public.nio.com/www-nio-cn/a/hero.jpg";
        assert_eq!(judge_request(hero, "Image", false), Verdict::BlankImage);
        assert_eq!(judge_request(hero, "Script", false), Verdict::Continue);
    }
}
