//! Client mode of the Mac app: pages, menu bar and alerts use the data of another NIO Mate,
//! typically the Docker version on a NAS, and this process stops asking NIO for anything.

use crate::vehicle_alerts::enqueue_desktop_notification;
use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use nio_api::{body_limit, local_request_for_port};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;

pub const ROUTE: &str = "/api/server-connection";
/// Servers on the same network as this Mac.
const NEARBY_ROUTE: &str = "/api/server-connection/nearby";
/// An app started from the Finder may only have 256 files and connections open.
const ASKED_AT_ONCE: usize = 64;
const NEARBY_WAIT: Duration = Duration::from_millis(800);
/// A large backup takes a while over a slow connection.
const BACKUP_WAIT: Duration = Duration::from_secs(30 * 60);
/// The server compresses and marks its answers for the page, not for this process.
const PASSED_ON: [HeaderName; 4] = [
    header::ACCEPT,
    header::ACCEPT_ENCODING,
    header::CONTENT_TYPE,
    header::IF_NONE_MATCH,
];
const PASSED_BACK: [HeaderName; 4] = [
    header::CONTENT_TYPE,
    header::CONTENT_ENCODING,
    header::CACHE_CONTROL,
    header::ETAG,
];
const NOTICE_INTERVAL: Duration = Duration::from_secs(30);
/// Alerts missed for longer than this, for example while the Mac slept, are old news.
const NOTICE_MAX_AGE_MS: i64 = 12 * 60 * 60 * 1000;

/// The other NIO Mate. The token is what its login page hands out; the password is not kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Remote {
    /// Scheme, host and port.
    url: String,
    token: String,
    /// The car this Mac looks at; the server remembers it as a cookie of a browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    car: Option<String>,
}

const CAR_COOKIE: &str = "nio_car=";
const TOKEN_COOKIE: &str = "dash_auth=";

/// What the server asks to keep under this name.
fn cookie_from(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|cookie| {
            let value = cookie.to_str().ok()?.strip_prefix(name)?;
            Some(value.split(';').next()?.to_string())
        })
}

pub struct Client {
    file: PathBuf,
    port: u16,
    remote: RwLock<Option<Remote>>,
    http: reqwest::Client,
    changed: Notify,
}

fn answer(status: StatusCode, body: Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    let json = HeaderValue::from_static("application/json; charset=utf-8");
    response.headers_mut().insert(header::CONTENT_TYPE, json);
    let fresh = HeaderValue::from_static("no-store");
    response.headers_mut().insert(header::CACHE_CONTROL, fresh);
    response
}

fn refused(status: StatusCode, message: &str) -> Response {
    answer(status, json!({"ok": false, "error": message}))
}

/// Accepts what people type: the scheme may be missing, a path is dropped.
fn origin_of(input: &str) -> Option<String> {
    let input = input.trim();
    let input = if input.contains("://") {
        input.to_string()
    } else {
        format!("http://{input}")
    };
    let url = url::Url::parse(&input).ok()?;
    let web = matches!(url.scheme(), "http" | "https") && url.host_str().is_some();
    (web && url.username().is_empty()).then(|| url.origin().ascii_serialization())
}

/// The addresses on a home network. Of a larger one only the closest 254, and none for a VPN.
pub fn neighbours(address: Ipv4Addr, prefix: u8) -> Vec<Ipv4Addr> {
    if !address.is_private() || prefix > 30 {
        return Vec::new();
    }
    let mask = u32::MAX << (32 - u32::from(prefix.max(24)));
    let first = u32::from(address) & mask;
    (first + 1..first | !mask).map(Ipv4Addr::from).collect()
}

/// Asks every address. The Docker version cannot announce itself: broadcasts do not leave its
/// bridge network.
pub async fn find_servers(http: &reqwest::Client, hosts: Vec<Ipv4Addr>, port: u16) -> Vec<String> {
    let turns = Arc::new(Semaphore::new(ASKED_AT_ONCE));
    let mut asked = JoinSet::new();
    for host in hosts {
        let (http, turns) = (http.clone(), turns.clone());
        asked.spawn(async move {
            let _turn = turns.acquire().await.ok()?;
            let url = format!("http://{host}:{port}");
            let request = http.get(format!("{url}/health")).timeout(NEARBY_WAIT);
            let health: Value = request.send().await.ok()?.json().await.ok()?;
            (health["ok"] == true).then_some((host, url))
        });
    }
    let mut found: Vec<_> = asked.join_all().await.into_iter().flatten().collect();
    found.sort();
    found.into_iter().map(|(_, url)| url).collect()
}

impl Client {
    pub fn open(data_dir: &Path, port: u16) -> Result<Arc<Self>, String> {
        let file = data_dir.join("server.json");
        let saved = std::fs::read(&file).ok();
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(130))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(Self {
            port,
            remote: RwLock::new(saved.and_then(|bytes| serde_json::from_slice(&bytes).ok())),
            file,
            http,
            changed: Notify::new(),
        }))
    }

    pub fn active(&self) -> bool {
        self.remote.read().unwrap().is_some()
    }

    /// Resolves when the app was connected to a server or disconnected.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    pub fn wrap(self: &Arc<Self>, app: Router) -> Router {
        app.layer(from_fn_with_state(self.clone(), handle))
    }

    fn set(&self, remote: Option<Remote>) -> Result<(), String> {
        match &remote {
            Some(remote) => {
                let bytes = serde_json::to_vec(remote).map_err(|e| e.to_string())?;
                nio_auth::write_private_atomic(&self.file, &bytes).map_err(|e| e.to_string())?;
            }
            None => match std::fs::remove_file(&self.file) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(err.to_string())
                }
                _ => {}
            },
        }
        *self.remote.write().unwrap() = remote;
        self.changed.notify_one();
        Ok(())
    }

    /// Not a new connection, so nothing starts over. The token is a new one after the password was
    /// changed from here.
    fn remember(&self, asked: &Remote, car: Option<String>, token: Option<String>) {
        let mut current = self.remote.write().unwrap();
        let Some(remote) = current.as_mut().filter(|now| now.url == asked.url) else {
            return;
        };
        let before = remote.clone();
        remote.car = car.or(remote.car.take());
        if let Some(token) = token.filter(|token| !token.is_empty()) {
            remote.token = token;
        }
        if *remote != before {
            let bytes = serde_json::to_vec(remote).unwrap_or_default();
            let _ = nio_auth::write_private_atomic(&self.file, &bytes);
        }
    }

    /// Signs in to the other NIO Mate the way its login page does.
    async fn connect(&self, address: &str, password: &str) -> Result<Remote, String> {
        let url = origin_of(address).ok_or("服务器地址不正确，例如 192.168.1.10:17861")?;
        let login = self.http.post(format!("{url}/auth/login"));
        let login = login.timeout(Duration::from_secs(15));
        let response = login
            .json(&json!({ "password": password }))
            .send()
            .await
            .map_err(|_| format!("无法连接 {url}，请检查地址，并确认这台 Mac 能访问它"))?;
        let token = cookie_from(response.headers(), TOKEN_COOKIE);
        match (response.status().as_u16(), token) {
            (303, Some(token)) => Ok(Remote {
                url,
                token,
                car: None,
            }),
            (401, _) => Err("访问密码不正确".to_string()),
            (403, _) => Err("服务器还没有创建账户，请先用浏览器打开它创建".to_string()),
            (429, _) => Err("尝试次数过多，请 10 分钟后再试".to_string()),
            _ => Err(format!("{url} 不是 NIO Mate，或版本太旧")),
        }
    }

    async fn nearby(&self) -> Response {
        let mut hosts: Vec<_> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|interface| match interface.addr {
                if_addrs::IfAddr::V4(v4) => Some(neighbours(v4.ip, v4.prefixlen)),
                if_addrs::IfAddr::V6(_) => None,
            })
            .flatten()
            .collect();
        hosts.sort();
        hosts.dedup();
        let servers = find_servers(&self.http, hosts, nio_api::PORT).await;
        answer(StatusCode::OK, json!({"ok": true, "servers": servers}))
    }

    async fn configure(&self, method: &Method, body: Body) -> Response {
        if method == Method::PUT {
            let bytes = to_bytes(body, 4096).await.unwrap_or_default();
            let input: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let text = |key: &str| input[key].as_str().unwrap_or("");
            let saved = match self.connect(text("url"), text("password")).await {
                Ok(remote) => self.set(Some(remote)),
                Err(message) => return refused(StatusCode::BAD_REQUEST, &message),
            };
            if let Err(err) = saved {
                return refused(StatusCode::INTERNAL_SERVER_ERROR, &err);
            }
        } else if method == Method::DELETE {
            if let Err(err) = self.set(None) {
                return refused(StatusCode::INTERNAL_SERVER_ERROR, &err);
            }
        } else if method != Method::GET {
            return refused(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed");
        }
        let url = self.remote.read().unwrap().as_ref().map(|r| r.url.clone());
        answer(StatusCode::OK, json!({"ok": true, "url": url}))
    }

    async fn forward(&self, remote: &Remote, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let path = parts.uri.path_and_query().map_or("/", |path| path.as_str());
        let Ok(body) = to_bytes(body, body_limit(parts.uri.path())).await else {
            return refused(StatusCode::PAYLOAD_TOO_LARGE, "请求内容过大");
        };
        let mut headers = HeaderMap::new();
        for (name, value) in &parts.headers {
            let own = name.as_str().starts_with("x-") && name != "x-client";
            if own || PASSED_ON.contains(name) {
                headers.insert(name.clone(), value.clone());
            }
        }
        // The guard accepted this page's origin, so it may stand in for the server's own page.
        if parts.headers.contains_key(header::ORIGIN) {
            if let Ok(origin) = HeaderValue::from_str(&remote.url) {
                headers.insert(header::ORIGIN, origin);
            }
        }
        let car = remote.car.as_deref().unwrap_or_default();
        let cookie = format!("{TOKEN_COOKIE}{}; {CAR_COOKIE}{car}", remote.token);
        if let Ok(cookie) = HeaderValue::from_str(&cookie) {
            headers.insert(header::COOKIE, cookie);
        }
        headers.insert("x-client", HeaderValue::from_static("1"));
        let mut request = self
            .http
            .request(parts.method, format!("{}{path}", remote.url))
            .headers(headers)
            .body(body);
        if [nio_api::BACKUP_ROUTE, nio_api::EXPORT_ROUTE].contains(&parts.uri.path()) {
            request = request.timeout(BACKUP_WAIT);
        }
        let sent = request.send().await;
        let Ok(received) = sent else {
            let message = format!("无法连接服务器 {}", remote.url);
            return refused(StatusCode::BAD_GATEWAY, &message);
        };
        let status = received.status();
        let car = cookie_from(received.headers(), CAR_COOKIE);
        let token = cookie_from(received.headers(), TOKEN_COOKIE);
        self.remember(remote, car, token);
        let kept = PASSED_BACK.map(|name| {
            let value = received.headers().get(&name).cloned();
            (name, value)
        });
        let Ok(bytes) = received.bytes().await else {
            return refused(StatusCode::BAD_GATEWAY, "服务器的回答不完整，请重试");
        };
        // The server's own refusal; a missing NIO login is a 401 without this text.
        if status == StatusCode::UNAUTHORIZED && bytes.as_ref() == br#"{"error":"unauthorized"}"# {
            let message = "访问密码已更改，或管理员取消了你的访问，请在「我的账号」重新连接";
            return refused(StatusCode::BAD_GATEWAY, message);
        }
        let mut response = (status, bytes).into_response();
        for (name, value) in kept {
            if let Some(value) = value {
                response.headers_mut().insert(name, value);
            }
        }
        let nosniff = HeaderValue::from_static("nosniff");
        response
            .headers_mut()
            .insert(header::X_CONTENT_TYPE_OPTIONS, nosniff);
        response
    }

    /// Repeats the server's alerts as notifications on this Mac. Ends with the connection.
    pub async fn relay_notices(self: Arc<Self>, queue: PathBuf) {
        let mut seen: Option<i64> = None;
        loop {
            let Some(remote) = self.remote.read().unwrap().clone() else {
                return;
            };
            if let Some(items) = self.notices(&remote).await {
                let id = |item: &Value| item["id"].as_i64().unwrap_or(0);
                let latest = items.iter().map(id).max().unwrap_or(0);
                let now = crate::persist::current_timestamp();
                for item in &items {
                    let recent = now - item["at"].as_i64().unwrap_or(0) < NOTICE_MAX_AGE_MS;
                    // The first look only finds out where the list ends.
                    if recent && seen.is_some_and(|seen| id(item) > seen) {
                        let text = |key: &str| item[key].as_str().unwrap_or("");
                        let (title, body, tag) = (text("title"), text("body"), text("tag"));
                        enqueue_desktop_notification(&queue, title, body, tag, None, now);
                    }
                }
                seen = Some(latest);
            }
            tokio::time::sleep(NOTICE_INTERVAL).await;
        }
    }

    async fn notices(&self, remote: &Remote) -> Option<Vec<Value>> {
        let request = self.http.get(format!("{}/api/notifications", remote.url));
        let cookie = format!("{TOKEN_COOKIE}{}", remote.token);
        let response = request.header(header::COOKIE, cookie).send().await.ok()?;
        let body: Value = response.error_for_status().ok()?.json().await.ok()?;
        body["items"].as_array().cloned()
    }
}

/// Answers the connection settings and updates of this app here and hands everything about cars to
/// the server.
async fn handle(State(client): State<Arc<Client>>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let remote = client.remote.read().unwrap().clone();
    let own = path == ROUTE || path == NEARBY_ROUTE;
    let shared =
        (path.starts_with("/api/") && path != nio_api::UPDATE_ROUTE) || path.starts_with("/data/");
    if !own && (remote.is_none() || !shared) {
        return next.run(request).await;
    }
    let allowed = {
        let text = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
        let writes = request.method() != Method::GET;
        let local = local_request_for_port(
            text("host"),
            text("origin"),
            request.method().as_str(),
            &path,
            text("sec-fetch-mode"),
            text("sec-fetch-site"),
            false,
            client.port,
        );
        local && (!writes || text("origin").is_some())
    };
    if !allowed {
        return refused(StatusCode::FORBIDDEN, "请从本机应用操作");
    }
    match remote {
        Some(remote) if !own => client.forward(&remote, request).await,
        _ if path == NEARBY_ROUTE => client.nearby().await,
        _ => {
            let method = request.method().clone();
            client.configure(&method, request.into_body()).await
        }
    }
}
