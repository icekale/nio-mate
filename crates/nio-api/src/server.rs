use crate::access::{asks_nio, level_for, may_hear, needs_trim, of_companion, trim, Caller};
use crate::delivery::{named_by_content, Browser, ASK_FIRST, KEEP};
use crate::export::Tongue;
use crate::guards::{
    cookie_header_value, create_page, from_this_machine, gate_file, home_address, home_host,
    local_request_for_port, login_client, login_csp, login_page, module_csp, no_account_page,
    page_csp, proxied, same_origin, speaks_english, tray_csp, AuthFailures, PORT,
};
use crate::mcp;
use crate::session::{is_session_route, Phase, SessionCore};
use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use nio_auth::{
    check_password, dash_auth_set_cookie, new_salt, password_key, vehicle_key, Brand, Level,
    NioCar, Owner, Reader, Rights, SavedAccount, SavedLogin, Visitors, HOME_FILE, READER_FILE,
};
use nio_store::companions::{Companion, NAMELESS};
use nio_store::earlier_accounts::{EarlierAccount, EarlierCar};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const AUTH_BODY_LIMIT: usize = 4096;
pub const BACKUP_ROUTE: &str = "/api/backup";
/// Everything about every car as a ZIP file, see `export.rs`. Only for the administrator.
pub const EXPORT_ROUTE: &str = "/api/export";
/// The records for an AI assistant with a key, see `mcp.rs`, and the key itself.
pub const MCP_ROUTE: &str = "/mcp";
pub const READER_ROUTE: &str = "/api/reader";
/// What Home Assistant reads, and where the owner makes the key for it.
pub const HOME_ROUTE: &str = "/home-assistant";
pub const HOME_KEY_ROUTE: &str = "/api/home-assistant";
const QUESTION_LIMIT: usize = 64 * 1024;

/// The most a request may bring along. The backup of a car grows with the years.
pub fn body_limit(path: &str) -> usize {
    match path {
        BACKUP_ROUTE => 256 * 1024 * 1024,
        _ => 64 * 1024 * 1024,
    }
}

/// Alerts of an installation without a desktop shell, next to the database.
pub const NOTICES_FILE: &str = "notices.json";
pub const UPDATE_ROUTE: &str = "/api/app-update";
pub const AUTO_BACKUP_ROUTE: &str = "/api/auto-backup";
const EARLIER_ROUTE: &str = "/api/earlier-accounts";
const OWNER_ROUTE: &str = "/api/owner";
const VISITORS_ROUTE: &str = "/api/visitors";
const VISITORS_FILE: &str = "visitors.json";

/// Active account/vehicle scope of the session that issued a workspace request.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceScope {
    /// Where the records of the car are.
    pub profile: String,
    /// The profile of the account that reads the car, when its records are not with that one.
    pub account: Option<String>,
    /// The profiles of all accounts this caller sees.
    pub accounts: Vec<String>,
    /// The cars that this person's accounts read, whatever the brand.
    pub own_cars: Vec<nio_auth::NioCar>,
    pub vehicle_id: Option<String>,
    pub cars: Vec<nio_auth::NioCar>,
    /// Active-session login used by session-authenticated backend requests (e.g. change sync).
    pub login: Option<nio_auth::SavedLogin>,
    /// The cars of all accounts, each with its profile. Empty means only `cars`.
    pub garage: Vec<(String, nio_auth::NioCar)>,
    /// The profile of the account that was added first; `None` means this one.
    pub settings: Option<String>,
    /// The NIO account whose check-ins and benefits are shown; `None` without one.
    pub nio: Option<String>,
    /// Profile, key and title of each NIO account this caller sees, that one first.
    pub nio_accounts: Vec<(String, String, String)>,
    /// For a visitor: only the cars listed here may be shown, whatever else has records.
    pub limited: bool,
    /// The car has left the account: the time of its last record, where everything about it ends.
    pub until: Option<i64>,
    /// Ids of the cars that are no longer read, because NIO no longer accepts their login.
    pub ended: BTreeSet<String>,
    /// Those of them whose account the owner has unbound.
    pub unbound: BTreeSet<String>,
}

impl WorkspaceScope {
    pub fn all_cars(&self) -> Vec<(String, nio_auth::NioCar)> {
        if self.garage.is_empty() {
            let own = |car: &nio_auth::NioCar| (self.profile.clone(), car.clone());
            return self.cars.iter().map(own).collect();
        }
        self.garage.clone()
    }

    /// What belongs to an account and not to a car is with this one: orders, check-ins, the layout.
    pub fn account_profile(&self) -> &str {
        self.account.as_deref().unwrap_or(&self.profile)
    }

    pub fn settings_profile(&self) -> &str {
        self.settings.as_deref().unwrap_or(self.account_profile())
    }

    /// What the owner calls this account; `None` while there is only one to speak of.
    pub fn account_title(&self) -> Option<String> {
        let mut accounts = self.nio_accounts.iter();
        let own = accounts.find(|(profile, _, _)| profile == self.account_profile());
        own.filter(|_| self.nio_accounts.len() > 1)
            .map(|(_, _, title)| title.clone())
    }

    pub fn nio_profile(&self) -> &str {
        self.nio.as_deref().unwrap_or(self.account_profile())
    }
}

#[derive(Debug, Clone)]
pub struct WorkspaceRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub scope: Option<WorkspaceScope>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl WorkspaceResponse {
    pub fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8".into(),
            body: serde_json::to_vec(&value).unwrap_or_default(),
        }
    }
}

pub trait WorkspaceHandler: Send + Sync {
    /// The owner does not want this car to be read on its own.
    fn is_paused(&self, _vehicle_id: &str) -> bool {
        false
    }

    /// The cars with records that have left these accounts; `current` are the ones they list.
    fn companions(&self, _profiles: &[String], _current: &BTreeSet<String>) -> Vec<Companion> {
        Vec::new()
    }

    /// The accounts with records that are not listed; `listed` are the profile and brand of those
    /// that are, and `current` their cars.
    fn earlier_accounts(
        &self,
        _listed: &[(String, String)],
        _current: &BTreeSet<String>,
    ) -> Result<Vec<EarlierAccount>, String> {
        Ok(Vec::new())
    }

    /// Deletes everything kept about one of them. Can take seconds.
    fn delete_account(&self, _account: &EarlierAccount) -> Result<(), String> {
        Err("当前版本不支持删除记录".to_string())
    }

    /// Whether anything is kept here that a stranger must not get to see.
    fn has_records(&self) -> bool {
        false
    }

    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>>;

    /// Answers a program that came with the key of [`Reader`].
    fn answer(&self, _asked: mcp::Asked) -> Pin<Box<dyn Future<Output = mcp::Answered> + Send>> {
        Box::pin(async { (404, None) })
    }

    /// What Home Assistant gets to know about each car; where it is only with `places`.
    fn home_cars(
        &self,
        _scope: WorkspaceScope,
        _places: bool,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Value>, String>> + Send>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct NoWorkspace;

impl WorkspaceHandler for NoWorkspace {
    fn serve(
        &self,
        _request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        Box::pin(async { WorkspaceResponse::json(404, json!({"ok": false, "error": "not_found"})) })
    }
}

pub struct CoreState {
    pub session: SessionCore,
    pub owner: Owner,
    pub visitors: Visitors,
    /// The key of AI assistants.
    pub reader: Reader,
    /// The key of Home Assistant.
    pub home: Reader,
    pub auth_failures: AuthFailures,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAction {
    Login(Value),
    /// Checks the login with this account key.
    Renew(String),
    /// Reads the cars of this login and the one that is selected in it.
    Verify(Box<nio_auth::SavedLogin>),
    /// Another car or login is shown.
    Changed,
}

/// Optional orchestrator invoked after a session write is accepted (login / verify).
pub trait SessionActions: Send + Sync {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>>;
    fn send_code(
        &self,
        _input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        Box::pin(async { Err("当前版本不支持协议登录".to_string()) })
    }
    /// The brand the login page starts with.
    fn brand(&self) -> nio_auth::Brand {
        nio_auth::Brand::Nio
    }
    /// `false` when the records are part of the container and go with it.
    fn data_mounted(&self) -> bool {
        true
    }
    /// The version of this program and a newer one, if any; asks for it first with `check`.
    fn app_update(
        &self,
        _check: bool,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        Box::pin(async { Err("当前版本不支持检查更新".to_string()) })
    }
    /// The automatic backup of everything; without `input` only how it stands.
    fn auto_backup(
        &self,
        _state: Arc<AppState>,
        _input: Option<Value>,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        Box::pin(async { Err("当前版本不支持自动备份".to_string()) })
    }
}

pub struct AppState {
    pub core: Mutex<CoreState>,
    pub workspace: Arc<dyn WorkspaceHandler>,
    pub actions: Option<Arc<dyn SessionActions>>,
    pub web_dir: PathBuf,
    pub data_dir: PathBuf,
    /// Actual loopback port served by this instance; defaults to [`PORT`] for tests/router-only use.
    pub listen_port: std::sync::atomic::AtomicU16,
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn host_of(headers: &HeaderMap) -> Option<&str> {
    header_str(headers, "host")
}

fn cookie_of(headers: &HeaderMap) -> Option<&str> {
    header_str(headers, "cookie")
}

fn reply(status: StatusCode, body: Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        "application/json; charset=utf-8".parse().unwrap(),
    );
    response
}

fn html(status: StatusCode, body: String, csp: &str) -> Response {
    let mut response = (status, body).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        "text/html; charset=utf-8".parse().unwrap(),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, csp.parse().unwrap());
    response
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn safe_join(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains('\\') || segment.contains('\0') {
            return None;
        }
        out.push(segment);
    }
    Some(out)
}

pub fn data_file_allowed(path: &str) -> bool {
    matches!(
        path,
        "/data/vehicle.json"
            | "/data/history.json"
            | "/data/change.json"
            | "/data/checkin.json"
            | "/data/checkin-history.json"
            | "/data/last-fetch.json"
            | "/data/last-fetch-change.json"
            | "/data/last-fetch-checkin.json"
            | "/data/welfare.json"
            | "/data/daily.json"
            | "/data/journey.json"
            | "/data/daily-history.json"
            | "/data/journey-history.json"
            | "/data/power.json"
            | "/data/stock-watch.json"
    )
}

fn serve_static(state: &AppState, path: &str) -> Response {
    let relative = if path == "/" { "/index.html" } else { path };
    let Some(file_path) = safe_join(&state.web_dir, relative) else {
        return reply(
            StatusCode::FORBIDDEN,
            json!({"ok": false, "error": "forbidden"}),
        );
    };
    match std::fs::read(&file_path) {
        Ok(bytes) => {
            let mime = mime_for(relative);
            let mut response = (StatusCode::OK, bytes).into_response();
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, mime.parse().unwrap());
            if path == "/modules/index.html" || path == "/react/index.html" {
                response.headers_mut().insert(
                    header::CONTENT_SECURITY_POLICY,
                    module_csp().parse().unwrap(),
                );
            }
            if path == "/tray.html" {
                response
                    .headers_mut()
                    .insert(header::CONTENT_SECURITY_POLICY, tray_csp().parse().unwrap());
            }
            let cache = if named_by_content(path) {
                KEEP
            } else {
                ASK_FIRST
            };
            response.headers_mut().insert(header::CACHE_CONTROL, cache);
            response
        }
        Err(_) => reply(StatusCode::NOT_FOUND, json!({})),
    }
}

fn serve_data(state: &AppState, path: &str) -> Response {
    if !data_file_allowed(path) {
        return reply(StatusCode::NOT_FOUND, json!({}));
    }
    let Some(file_path) = safe_join(&state.data_dir, path.trim_start_matches("/data/")) else {
        return reply(StatusCode::NOT_FOUND, json!({}));
    };
    match std::fs::read(&file_path) {
        Ok(bytes) => {
            let mut response = (StatusCode::OK, bytes).into_response();
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, mime_for(path).parse().unwrap());
            response
        }
        Err(_) => reply(StatusCode::NOT_FOUND, json!({})),
    }
}

async fn handle_request(State(state): State<Arc<AppState>>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let method = parts.method.clone();
    let method_str = method.as_str().to_string();
    let url = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/")
        .to_string();
    let path = parts.uri.path().to_string();
    let query = parts.uri.query().unwrap_or("").to_string();
    let headers = parts.headers.clone();
    let address = parts.extensions.get::<ConnectInfo<SocketAddr>>();
    let address = address.map(|ConnectInfo(address)| address.ip());
    let client = address.map(|address| address.to_string());
    let client = client.unwrap_or_default();
    let client = login_client(&client, header_str(&headers, "cf-connecting-ip"));

    let (auth_required, creatable) = {
        let core = state.core.lock().unwrap();
        (core.owner.exists(), core.owner.can_be_created())
    };
    // Their forms are sent with an origin only when the page may say where it is, also the page that
    // comes back after a wrong password.
    let login_view = (auth_required || creatable)
        && (method == Method::GET && !url.starts_with("/api/") || path.starts_with("/auth/"));
    let host_header = host_of(&headers).unwrap_or("127.0.0.1:17861").to_string();
    let browser = Browser::of(&headers);

    let mut response = route(
        &state,
        method,
        method_str,
        url,
        path,
        query,
        headers,
        address,
        &client,
        body,
        auth_required,
        creatable,
    )
    .await;
    let out_headers = response.headers_mut();
    out_headers.insert("x-content-type-options", "nosniff".parse().unwrap());
    out_headers.insert(
        header::REFERRER_POLICY,
        if login_view {
            "same-origin"
        } else {
            "no-referrer"
        }
        .parse()
        .unwrap(),
    );
    if !out_headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        out_headers.insert(
            header::CONTENT_SECURITY_POLICY,
            page_csp(&host_header).parse().unwrap(),
        );
    }
    browser.deliver(response).await
}

#[allow(clippy::too_many_arguments)]
async fn route(
    state: &Arc<AppState>,
    method: Method,
    method_str: String,
    url: String,
    path: String,
    query: String,
    headers: HeaderMap,
    address: Option<IpAddr>,
    client: &str,
    body: Body,
    auth_required: bool,
    creatable: bool,
) -> Response {
    let host = host_of(&headers).map(str::to_string);
    let origin = header_str(&headers, "origin").map(str::to_string);
    let sec_fetch_mode = header_str(&headers, "sec-fetch-mode").map(str::to_string);
    let sec_fetch_site = header_str(&headers, "sec-fetch-site").map(str::to_string);
    let port = state.listen_port.load(std::sync::atomic::Ordering::Relaxed);
    let accepted = |any_host: bool| {
        local_request_for_port(
            host.as_deref(),
            origin.as_deref(),
            &method_str,
            &url,
            sec_fetch_mode.as_deref(),
            sec_fetch_site.as_deref(),
            any_host,
            port,
        )
    };
    // Without an account this is all that keeps others out. Only tests have no address.
    let here = !auth_required
        && accepted(false)
        && !proxied(headers.keys().map(|name| name.as_str()))
        && address.is_none_or(from_this_machine);
    let mut body = body;
    if creatable && accepted(true) {
        match without_account(state, &method, &path, &headers, client, here, body).await {
            Ok(response) => return response,
            Err(unused) => body = unused,
        }
    }
    let welcome = match auth_required {
        true => accepted(true),
        false => here || path == "/health" && accepted(false),
    };
    if !welcome {
        return reply(StatusCode::FORBIDDEN, json!({}));
    }

    if path == "/health" {
        return if method == Method::GET {
            reply(StatusCode::OK, json!({"ok": true}))
        } else {
            reply(StatusCode::METHOD_NOT_ALLOWED, json!({}))
        };
    }

    if path == MCP_ROUTE {
        return answer_program(state, &method, &query, headers, body).await;
    }
    if let Some(wanted) = path.strip_prefix(HOME_ROUTE) {
        return answer_home(state, &method, wanted, &headers).await;
    }

    if auth_required && path == "/auth/login" && method == Method::POST {
        return handle_auth_login(state, client, &headers, body).await;
    }

    // The password page shows them, and phones fetch what the home screen needs without the cookie.
    if method == Method::GET && gate_file(&path) {
        return serve_static(state, &path);
    }

    let Some(caller) = caller_of(state, &headers) else {
        if path.starts_with("/api/") {
            return reply(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
        }
        return html(
            StatusCode::OK,
            login_page("", in_english(&headers)),
            login_csp(),
        );
    };
    // Left open in another tab while the account was created.
    if path == "/auth/create" && method == Method::GET {
        return to_start(None);
    }
    if auth_required && path == "/auth/logout" && method == Method::POST {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let cookie = "dash_auth=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0";
        let headers = response.headers_mut();
        headers.insert(header::SET_COOKIE, cookie.parse().unwrap());
        return response;
    }
    let asks_data = path.starts_with("/api/") || path.starts_with("/data/");
    if let Some(rights) = caller
        .limits()
        .filter(|_| asks_data || method != Method::GET)
    {
        if level_for(&method_str, &path).is_none_or(|level| rights.level < level) {
            return refused();
        }
    }
    if path == VISITORS_ROUTE || path.starts_with("/api/visitors/") {
        return handle_visitors(state, &caller, &method, &path, &headers, body).await;
    }
    // Also without a login: all accounts may be earlier ones.
    if path == EARLIER_ROUTE || path.starts_with("/api/earlier-accounts/") {
        return handle_earlier(state, &caller, &method, &path, &headers, body).await;
    }
    if path == OWNER_ROUTE {
        return handle_owner(state, &caller, client, &method, &headers, body).await;
    }

    // Also without a NIO login: one of the alerts says that the login ended.
    if path == "/api/notifications" && method == Method::GET {
        let queue = std::env::var("NIO_DESKTOP_NOTIFY_FILE").map(PathBuf::from);
        let queue = queue.unwrap_or_else(|_| state.data_dir.join(NOTICES_FILE));
        let text = std::fs::read_to_string(queue).ok();
        let items = text.and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok());
        let mut items = items.unwrap_or_default();
        if let Some(rights) = caller.limits() {
            items.retain(|item| may_hear(rights, item));
        }
        return reply(StatusCode::OK, json!({"ok": true, "items": items}));
    }

    // About this program and not about a car, so no NIO login is needed either.
    if path == UPDATE_ROUTE {
        let check = method == Method::POST;
        if !check && method != Method::GET {
            return reply(StatusCode::METHOD_NOT_ALLOWED, json!({}));
        }
        if check && origin.is_none() {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        let Some(actions) = &state.actions else {
            return reply(StatusCode::NOT_FOUND, json!({}));
        };
        return match actions.app_update(check).await {
            Ok(update) => reply(StatusCode::OK, json!({"ok": true, "update": update})),
            Err(error) => reply(
                StatusCode::BAD_GATEWAY,
                json!({"ok": false, "error": error}),
            ),
        };
    }

    let program = match path.as_str() {
        READER_ROUTE => Some(Program::Assistant),
        HOME_KEY_ROUTE => Some(Program::Home),
        _ => None,
    };
    if let Some(program) = program {
        return handle_reader(state, &caller, program, &method, &headers, body).await;
    }

    // A new installation has no login yet when it gets its data back.
    if path == AUTO_BACKUP_ROUTE {
        // It holds the logins of every account and can replace everything here.
        if caller.visitor.is_some() {
            let message = "只有创建账户的人能使用自动备份";
            return reply(
                StatusCode::FORBIDDEN,
                json!({"ok": false, "error": message}),
            );
        }
        let input = match method {
            Method::GET => None,
            Method::POST => {
                if origin.is_none() || !same_origin(host.as_deref(), origin.as_deref()) {
                    return reply(StatusCode::FORBIDDEN, json!({}));
                }
                let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
                Some(serde_json::from_slice(&bytes).unwrap_or_default())
            }
            _ => return reply(StatusCode::METHOD_NOT_ALLOWED, json!({})),
        };
        let Some(actions) = &state.actions else {
            return reply(StatusCode::NOT_FOUND, json!({}));
        };
        return match actions.auto_backup(state.clone(), input).await {
            Ok(backup) => reply(StatusCode::OK, json!({"ok": true, "backup": backup})),
            Err(error) => reply(
                StatusCode::BAD_REQUEST,
                json!({"ok": false, "error": error}),
            ),
        };
    }

    if (path.starts_with("/api/") && !is_session_route(&path)) || path.starts_with("/data/") {
        return handle_workspace(state, &caller, &method, &path, &query, &headers, body).await;
    }

    if method == Method::GET {
        if path == "/api/session" {
            let body = session_state(state, &caller, chosen_car(&headers));
            let shown = body
                .pointer("/session/workspaceKey")
                .and_then(Value::as_str);
            let shown = shown.map(str::to_string);
            let mut response = reply(StatusCode::OK, body);
            // From now on this browser stays with its car when another device looks at another one.
            if remembers_car(&headers) && remembered_car(&headers).is_none() {
                if let Some(key) = shown {
                    remember_car(&mut response, &key);
                }
            }
            return response;
        }
        if path.starts_with("/api/") {
            return reply(StatusCode::NOT_FOUND, json!({}));
        }
        if path.starts_with("/data/") {
            return serve_data(state, &path);
        }
        return serve_static(state, &path);
    }

    handle_session_write(state, &caller, &method, &path, &headers, body).await
}

/// `nio-lang` is set by the language choice in the settings, see `apps/web/i18n.js`.
fn in_english(headers: &HeaderMap) -> bool {
    let chosen = cookie_header_value(cookie_of(headers), "nio-lang");
    speaks_english(chosen, header_str(headers, "accept-language"))
}

fn said(text: &str, english: bool) -> String {
    match english {
        true => nio_core::words::english(text),
        false => text.to_string(),
    }
}

/// Back to the first page, after setting this cookie.
fn to_start(cookie: Option<&str>) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    if let Some(cookie) = cookie.and_then(|cookie| cookie.parse().ok()) {
        headers.insert(header::SET_COOKIE, cookie);
    }
    headers.insert(header::LOCATION, "/".parse().unwrap());
    response
}

/// What a form of the pages before the sign-in sent.
async fn form_of(body: Body) -> Option<impl Fn(&str) -> String> {
    let bytes = to_bytes(body, AUTH_BODY_LIMIT).await.ok()?;
    let fields: Vec<(String, String)> = url::form_urlencoded::parse(&bytes).into_owned().collect();
    Some(move |name: &str| {
        let field = fields.iter().find(|(field, _)| field == name);
        field.map(|(_, value)| value.clone()).unwrap_or_default()
    })
}

/// As long as nobody has created the account. This machine (`here`) may do everything, as always.
/// From the home network the account can be created while there is nothing to see yet; nobody else
/// gets any further. `Err` hands the request on.
async fn without_account(
    state: &Arc<AppState>,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    client: &str,
    here: bool,
    body: Body,
) -> Result<Response, Body> {
    const LATER_COOKIE: &str = "nio_later";
    let looks = method == Method::GET;
    let page = looks && !path.starts_with("/api/") && !path.starts_with("/data/");
    let creates = path == "/auth/create";
    let file = gate_file(path);
    if path == "/health" || file && here || !page && !(creates && method == Method::POST) {
        return Err(body);
    }
    if file {
        return Ok(serve_static(state, path));
    }
    if here && path == "/auth/later" {
        let cookie = format!("{LATER_COOKIE}=1; HttpOnly; SameSite=Lax; Path=/; Max-Age=31536000");
        return Ok(to_start(Some(&cookie)));
    }
    let recorded = {
        let core = state.core.lock().unwrap();
        !core.session.accounts().is_empty() || !core.visitors.list().is_empty()
    } || state.workspace.has_records();
    let mounted = state.actions.as_ref().is_none_or(|a| a.data_mounted());
    let english = in_english(headers);
    let create = |status: StatusCode, error: &str, name: &str| {
        let error = said(error, english);
        let page = create_page(&error, name, mounted, here, english);
        html(status, page, login_csp())
    };
    let proxied = proxied(headers.keys().map(|name| name.as_str()));
    let near = client.parse().is_ok_and(home_address);
    let at_home = near && !proxied && host_of(headers).is_some_and(home_host);
    if !here && (recorded || !at_home) {
        let page = no_account_page(recorded, english);
        return Ok(html(StatusCode::FORBIDDEN, page, login_csp()));
    }
    if looks {
        let later = cookie_header_value(cookie_of(headers), LATER_COOKIE).is_some();
        let asked = path == "/" && !recorded && !later;
        return match !here || creates || asked {
            true => Ok(create(StatusCode::OK, "", "")),
            false => Err(body),
        };
    }
    // Its own page always says where it comes from.
    if header_str(headers, "origin").is_none() {
        return Ok(reply(StatusCode::FORBIDDEN, json!({})));
    }
    let Some(field) = form_of(body).await else {
        return Ok(reply(StatusCode::BAD_REQUEST, json!({})));
    };
    let (name, password) = (field("name"), field("password"));
    let same = match password == field("again") {
        true => check_password(&password),
        false => Err("两次输入的密码不一样".to_string()),
    };
    let created = match same {
        Ok(()) => new_owner(state, &name, password).await,
        Err(message) => Err(message),
    };
    Ok(match created {
        Ok(token) => to_start(Some(&dash_auth_set_cookie(&token))),
        Err(message) => create(StatusCode::BAD_REQUEST, &message, &name),
    })
}

/// Creates the account and returns what its first device keeps.
async fn new_owner(state: &AppState, name: &str, password: String) -> Result<String, String> {
    if is_member_password(state, &password).await {
        return Err(TAKEN.to_string());
    }
    let salt = new_salt();
    let key = derive(password, salt.clone()).await;
    let mut core = state.core.lock().unwrap();
    core.owner.create(name, salt, key)?;
    Ok(core.owner.token().to_string())
}

const TAKEN: &str = "这个密码已经有人在用，请换一个";

/// The sign-in asks for nothing but a password, so no two people can have the same one.
async fn is_member_password(state: &AppState, password: &str) -> bool {
    let salt = {
        let core = state.core.lock().unwrap();
        if core.visitors.list().is_empty() {
            return false;
        }
        core.visitors.salt().to_string()
    };
    let key = derive(password.to_string(), salt).await;
    state.core.lock().unwrap().visitors.with_key(&key).is_some()
}

async fn is_owner_password(state: &AppState, password: &str) -> bool {
    let salt = state.core.lock().unwrap().owner.salt().to_string();
    let key = derive(password.to_string(), salt).await;
    state.core.lock().unwrap().owner.has_key(&key)
}

/// Counts this like a sign-in: a device that is signed in must not become a way to guess a password.
#[allow(clippy::result_large_err)]
fn count_guess(state: &AppState, client: &str) -> Result<(), Response> {
    let now = now_ms();
    let mut core = state.core.lock().unwrap();
    if core.auth_failures.retry_after(client, now).is_some() {
        let message = "尝试次数过多，请 10 分钟后再试";
        return Err(reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({"ok": false, "error": message}),
        ));
    }
    core.auth_failures.record_attempt(client, now);
    Ok(())
}

/// Changes the name of the owner, and the password for whoever knows the present one.
async fn handle_owner(
    state: &Arc<AppState>,
    caller: &Caller,
    client: &str,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let failed =
        |status: StatusCode, message: &str| reply(status, json!({"ok": false, "error": message}));
    if method != Method::PUT {
        return reply(StatusCode::METHOD_NOT_ALLOWED, json!({}));
    }
    let origin = header_str(headers, "origin");
    if origin.is_none() || !same_origin(host_of(headers), origin) {
        return reply(StatusCode::FORBIDDEN, json!({}));
    }
    if caller.visitor.is_some() {
        return failed(StatusCode::FORBIDDEN, "只有创建账户的人能修改");
    }
    let bytes = to_bytes(body, AUTH_BODY_LIMIT).await.unwrap_or_default();
    let input = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
    let text = |key: &str| input[key].as_str().unwrap_or("").to_string();
    let password = text("password");
    let mut key = None;
    if !password.is_empty() {
        if let Err(message) = check_password(&password) {
            return failed(StatusCode::BAD_REQUEST, &message);
        }
        if let Err(refused) = count_guess(state, client) {
            return refused;
        }
        if !is_owner_password(state, &text("current")).await {
            return failed(StatusCode::BAD_REQUEST, "当前密码不正确");
        }
        state.core.lock().unwrap().auth_failures.forgive_one(client);
        if is_member_password(state, &password).await {
            return failed(StatusCode::BAD_REQUEST, TAKEN);
        }
        let salt = state.core.lock().unwrap().owner.salt().to_string();
        key = Some(derive(password, salt).await);
    }
    let mut core = state.core.lock().unwrap();
    if let Err(message) = core.owner.change(&text("name"), key) {
        return failed(StatusCode::BAD_REQUEST, &message);
    }
    let mut response = reply(StatusCode::OK, json!({"ok": true}));
    // This device stays signed in, all others are asked for the new password.
    if let Ok(cookie) = dash_auth_set_cookie(core.owner.token()).parse() {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

fn earlier_accounts(state: &AppState) -> Result<Vec<EarlierAccount>, String> {
    let (listed, current) = {
        let core = state.core.lock().unwrap();
        let logins = core.session.accounts().iter().map(|account| &account.login);
        let cars = logins.clone().flat_map(|login| &login.cars);
        let current = cars.map(|car| car.id.clone()).collect();
        let listed = logins.map(|login| (login.profile.clone(), login.brand.as_str().to_string()));
        (listed.collect::<Vec<_>>(), current)
    };
    state.workspace.earlier_accounts(&listed, &current)
}

fn earlier_key(account: &EarlierAccount) -> String {
    vehicle_key(&account.profile, "account")
}

/// The accounts that are listed again with it: one for each brand of its cars.
fn accounts_again(
    account: &EarlierAccount,
    chosen: Option<Brand>,
) -> Result<Vec<SavedAccount>, &'static str> {
    let brand_of = |car: &EarlierCar| car.brand.as_deref().and_then(Brand::from_name);
    let mut brands: Vec<(Brand, Vec<NioCar>)> = Vec::new();
    // A car that had left is a former car as soon as an account of this person is listed, and so is
    // one nothing is known about.
    for car in account
        .cars
        .iter()
        .filter(|car| !car.left && !car.elsewhere)
    {
        let Some(brand) = brand_of(car) else {
            continue;
        };
        let car = NioCar {
            id: car.id.clone(),
            name: car.name.clone().unwrap_or_else(|| NAMELESS.to_string()),
            model: car.model.clone(),
            image: car.image.clone(),
        };
        match brands.iter_mut().find(|(known, _)| *known == brand) {
            Some((_, cars)) => cars.push(car),
            None => brands.push((brand, vec![car])),
        }
    }
    if brands.is_empty() {
        let known = account.cars.iter().find_map(brand_of);
        let brand = known.or(chosen).ok_or("请选择这是哪个品牌的账号")?;
        brands.push((brand, Vec::new()));
    }
    let again =
        |(brand, cars)| SavedAccount::without_login(brand, &account.profile, cars, now_ms());
    Ok(brands.into_iter().map(again).collect())
}

/// Whether someone signed in with it since it was found.
fn listed_again(session: &SessionCore, account: &EarlierAccount) -> bool {
    let mut logins = session.accounts().iter().map(|account| &account.login);
    logins.any(|login| {
        let brand = !account.shared || account.brands().contains(login.brand.as_str());
        login.profile == account.profile && brand
    })
}

async fn delete_earlier(state: Arc<AppState>, account: EarlierAccount) -> Result<(), String> {
    let (work, gone) = (state.clone(), account.clone());
    let deleted = tokio::task::spawn_blocking(move || work.workspace.delete_account(&gone)).await;
    let mut core = state.core.lock().unwrap();
    core.busy = false;
    let deleted = deleted.unwrap_or_else(|err| Err(err.to_string()));
    if deleted.is_ok() {
        for car in &account.cars {
            core.session.forget_reading(&account.profile, &car.id);
        }
    }
    deleted
}

/// Accounts that were signed out or taken off the list: shows their records again or deletes them.
async fn handle_earlier(
    state: &Arc<AppState>,
    caller: &Caller,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let failed =
        |status: StatusCode, message: &str| reply(status, json!({"ok": false, "error": message}));
    if caller.visitor.is_some() {
        return failed(StatusCode::FORBIDDEN, "只有看板的主人能管理以前账号的记录");
    }
    let key = path.strip_prefix("/api/earlier-accounts/");
    if method != Method::GET {
        let origin = header_str(headers, "origin");
        if origin.is_none() || !same_origin(host_of(headers), origin) {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        {
            let core = state.core.lock().unwrap();
            if core.session.phase != Phase::Idle || core.busy {
                return failed(StatusCode::CONFLICT, "正在更新车辆，请稍后重试");
            }
        }
        let found = match earlier_accounts(state) {
            Ok(found) => found,
            Err(err) => return failed(StatusCode::INTERNAL_SERVER_ERROR, &err),
        };
        let account = found
            .into_iter()
            .find(|a| Some(earlier_key(a).as_str()) == key);
        let Some(account) = account else {
            return failed(StatusCode::NOT_FOUND, "这个账号已经不在这里了，请刷新页面");
        };
        match *method {
            Method::POST => {
                let bytes = to_bytes(body, AUTH_BODY_LIMIT).await.unwrap_or_default();
                let input = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
                let chosen = input["brand"].as_str().and_then(Brand::from_name);
                let again = match accounts_again(&account, chosen) {
                    Ok(again) => again,
                    Err(message) => return failed(StatusCode::BAD_REQUEST, message),
                };
                let mut core = state.core.lock().unwrap();
                for account in again {
                    // Signed in meanwhile.
                    if core
                        .session
                        .account_by_key(&account.login.account_key())
                        .is_some()
                    {
                        continue;
                    }
                    if let Err(err) = core.session.persist(Some(account)) {
                        return failed(StatusCode::INTERNAL_SERVER_ERROR, &err);
                    }
                }
            }
            Method::DELETE => {
                {
                    // Nobody signs in again with this account in the meantime.
                    let mut core = state.core.lock().unwrap();
                    let idle = core.session.phase == Phase::Idle && !core.busy;
                    if !idle || listed_again(&core.session, &account) {
                        return failed(StatusCode::CONFLICT, "正在更新车辆，请稍后重试");
                    }
                    core.busy = true;
                }
                // Goes on when the page is closed.
                let deleted = tokio::spawn(delete_earlier(state.clone(), account)).await;
                if let Err(err) = deleted.unwrap_or_else(|err| Err(err.to_string())) {
                    return failed(StatusCode::INTERNAL_SERVER_ERROR, &err);
                }
            }
            _ => return reply(StatusCode::METHOD_NOT_ALLOWED, json!({})),
        }
        if let Some(actions) = state.actions.clone() {
            actions
                .dispatch(state.clone(), SessionAction::Changed)
                .await;
        }
    }
    let accounts = match earlier_accounts(state) {
        Ok(accounts) => accounts,
        Err(err) => return failed(StatusCode::INTERNAL_SERVER_ERROR, &err),
    };
    let car = |account: &EarlierAccount, car: &EarlierCar| {
        json!({
            "key": vehicle_key(&account.profile, &car.id),
            "name": car.name,
            "model": car.model,
            "brand": car.brand,
            "left": car.left,
            "elsewhere": car.elsewhere,
            "trips": car.trips,
            "firstAt": car.first_at,
            "lastAt": car.last_at,
        })
    };
    let account = |account: &EarlierAccount| {
        let cars = account.cars.iter().map(|item| car(account, item));
        json!({
            "key": earlier_key(account),
            "brands": account.brands(),
            "cars": cars.collect::<Vec<_>>(),
            "checkins": account.checkins,
            "orders": account.orders,
            "shared": account.shared,
            // The others have no page: their car is shown with the account that lists it now.
            "showable": account.cars.iter().any(|car| !car.elsewhere),
        })
    };
    let accounts: Vec<_> = accounts.iter().map(account).collect();
    reply(StatusCode::OK, json!({"ok": true, "accounts": accounts}))
}

/// `None` when neither the owner's password nor one of a family member was given.
fn caller_of(state: &AppState, headers: &HeaderMap) -> Option<Caller> {
    let core = state.core.lock().unwrap();
    if !core.owner.exists() {
        return Some(Caller::default());
    }
    let token = cookie_header_value(cookie_of(headers), "dash_auth")?;
    if core.owner.has_token(token) {
        return Some(Caller::default());
    }
    let visitor = core.visitors.with_token(token)?.clone();
    Some(Caller {
        visitor: Some(visitor),
    })
}

fn refused() -> Response {
    let message = "你没有这项权限，请联系管理员";
    reply(
        StatusCode::FORBIDDEN,
        json!({"ok": false, "error": message}),
    )
}

/// Lists, adds, changes and removes the people the administrator lets in.
async fn handle_visitors(
    state: &Arc<AppState>,
    caller: &Caller,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let failed = |message: &str| {
        reply(
            StatusCode::BAD_REQUEST,
            json!({"ok": false, "error": message}),
        )
    };
    let id = path.strip_prefix("/api/visitors/").map(str::to_string);
    if method != Method::GET {
        let origin = header_str(headers, "origin");
        if origin.is_none() || !same_origin(host_of(headers), origin) {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        let (protected, salt) = {
            let core = state.core.lock().unwrap();
            (core.owner.exists(), core.visitors.salt().to_string())
        };
        // Everyone who reaches a dashboard without an account is the administrator.
        if !protected {
            return failed("创建账户后，才能添加家庭成员");
        }
        let saved = match (method.as_str(), &id) {
            ("DELETE", Some(id)) => state.core.lock().unwrap().visitors.remove(id),
            ("POST", None) | ("PUT", Some(_)) => {
                let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
                let input = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
                let password = input["password"].as_str().unwrap_or("").to_string();
                let Ok(rights) = serde_json::from_value::<Rights>(input) else {
                    return failed("请求内容格式不正确");
                };
                let given = (!password.is_empty()).then_some(password.as_str());
                if let Err(message) = Visitors::check(&rights, given) {
                    return failed(&message);
                }
                if !password.is_empty() {
                    // The answer tells whether somebody has this password. A wrong guess is one
                    // that is saved, so none is forgiven. The family has one limit together: an
                    // administrator can add another one and go on as that.
                    let who = match caller.visitor {
                        Some(_) => "member:family",
                        None => "member:owner",
                    };
                    if let Err(refused) = count_guess(state, who) {
                        return refused;
                    }
                    if is_owner_password(state, &password).await {
                        return failed("不能和管理员的密码相同");
                    }
                }
                let given = (!password.is_empty()).then_some(password);
                let key = match given.clone() {
                    Some(password) => derive(password, salt).await,
                    None => String::new(),
                };
                let password = given.as_deref().map(|password| (password, key.as_str()));
                let mut core = state.core.lock().unwrap();
                core.visitors.put(id.as_deref(), rights, password)
            }
            _ => return reply(StatusCode::METHOD_NOT_ALLOWED, json!({})),
        };
        if let Err(message) = saved {
            return failed(&message);
        }
    }
    let companions = companions_for(state, &Caller::default());
    let core = state.core.lock().unwrap();
    let visitor = |visitor: &nio_auth::Visitor| {
        let mut shown = json!(visitor.rights);
        shown["id"] = json!(visitor.id);
        shown
    };
    let visitors: Vec<_> = core.visitors.list().iter().map(visitor).collect();
    let (mut cars, accounts) = core.session.shareable();
    cars.extend(companions.iter().filter(|(car, _)| !car.hidden).map(|(car, login)| {
        json!({
            "key": vehicle_key(&car.profile, &car.id),
            "name": car.name.as_ref().map_or(NAMELESS.into(), |name| format!("{name}（{NAMELESS}）")),
            "account": login.account_key(),
        })
    }));
    reply(
        StatusCode::OK,
        json!({
            "ok": true, "visitors": visitors, "cars": cars, "accounts": accounts,
            // `mine`: only the owner can change it, an administrator among the family cannot.
            "owner": {"name": core.owner.name(), "mine": caller.visitor.is_none()},
        }),
    )
}

/// Each has a key of its own, so that one can be taken back without the other.
#[derive(Clone, Copy, PartialEq)]
enum Program {
    Assistant,
    Home,
}

impl Program {
    fn reader(self, core: &mut CoreState) -> &mut Reader {
        match self {
            Self::Assistant => &mut core.reader,
            Self::Home => &mut core.home,
        }
    }
}

/// Makes the key for other programs, changes what it opens, or removes it. It goes on working
/// whatever becomes of the one who made it, so only the owner may.
async fn handle_reader(
    state: &AppState,
    caller: &Caller,
    program: Program,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let failed =
        |status: StatusCode, error: &str| reply(status, json!({"ok": false, "error": error}));
    if caller.visitor.is_some() {
        let message = match program {
            Program::Assistant => "只有创建账户的人能使用 AI 查询",
            Program::Home => "只有创建账户的人能接入 Home Assistant",
        };
        return failed(StatusCode::FORBIDDEN, message);
    }
    let origin = header_str(headers, "origin");
    let mut made = None;
    if method == Method::POST {
        if origin.is_none() || !same_origin(host_of(headers), origin) {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        let bytes = to_bytes(body, AUTH_BODY_LIMIT).await.unwrap_or_default();
        let input = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        let mut core = state.core.lock().unwrap();
        let reader = program.reader(&mut core);
        // An assistant passes on what it reads. Home Assistant is at home, and has a map.
        let places = program == Program::Home;
        let saved = match (input["on"].as_bool(), input["places"].as_bool()) {
            (Some(true), _) => reader.turn_on(places).map(|key| made = Some(key)),
            (Some(false), _) => reader.turn_off(),
            (None, Some(places)) => reader.allow_places(places),
            (None, None) => Err("请求内容格式不正确".to_string()),
        };
        if let Err(error) = saved {
            return failed(StatusCode::BAD_REQUEST, &error);
        }
    } else if method != Method::GET {
        return reply(StatusCode::METHOD_NOT_ALLOWED, json!({}));
    }
    let mut core = state.core.lock().unwrap();
    let key = program.reader(&mut core).key();
    let mut reader = json!({
        "on": key.is_some(),
        "places": key.is_some_and(|key| key.places),
        "usedAt": key.and_then(|key| key.used_at),
    });
    if let (Some(key), Some(origin)) = (made, origin) {
        reader["key"] = json!(key);
        // Where this device finds the server, also through the Mac app.
        reader["address"] = match program {
            Program::Assistant => json!(format!("{origin}{MCP_ROUTE}")),
            Program::Home => json!(origin),
        };
    }
    reply(StatusCode::OK, json!({"ok": true, "reader": reader}))
}

/// What the key that came with a request opens, and the cars there are; or the refusal. The key
/// stands for the owner, but only for reading and only for what it opens.
#[allow(clippy::result_large_err)]
fn opened(
    state: &AppState,
    program: Program,
    headers: &HeaderMap,
) -> Result<(nio_auth::Key, Option<WorkspaceScope>), Response> {
    let given = header_str(headers, "authorization").and_then(|given| given.split_once(' '));
    let given = given.filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"));
    let mut core = state.core.lock().unwrap();
    let reader = program.reader(&mut core);
    if reader.key().is_none() {
        return Err(reply(StatusCode::NOT_FOUND, json!({"error": "not_found"})));
    }
    let Some(key) = given.and_then(|(_, key)| reader.with_key(key.trim(), now_ms())) else {
        let mut response = reply(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
        let bearer = "Bearer".parse().unwrap();
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, bearer);
        return Err(response);
    };
    let login = core.session.shown(None);
    let scope = login.map(|login| scope_of(&core.session, login, false));
    Ok((key, scope))
}

async fn answer_program(
    state: &AppState,
    method: &Method,
    query: &str,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (key, scope) = match opened(state, Program::Assistant, &headers) {
        Ok(opened) => opened,
        Err(refused) => return refused,
    };
    if method != Method::POST {
        return reply(StatusCode::METHOD_NOT_ALLOWED, json!({}));
    }
    let Ok(body) = to_bytes(body, QUESTION_LIMIT).await else {
        return reply(StatusCode::PAYLOAD_TOO_LARGE, json!({}));
    };
    let mut pairs = url::form_urlencoded::parse(query.as_bytes());
    let asked = mcp::Asked {
        headers,
        body: body.to_vec(),
        tongue: Tongue {
            english: pairs.any(|(key, value)| key == "lang" && value == "en"),
        },
        places: key.places,
        scope,
        now: now_ms(),
    };
    let (status, answer) = state.workspace.answer(asked).await;
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    match answer {
        Some(answer) => reply(status, answer),
        None => status.into_response(),
    }
}

/// The cars for Home Assistant, and a picture of each. Answered from what is kept here; nothing is
/// asked from NIO except for a picture that was never loaded.
async fn answer_home(
    state: &AppState,
    method: &Method,
    wanted: &str,
    headers: &HeaderMap,
) -> Response {
    let (key, scope) = match opened(state, Program::Home, headers) {
        Ok(opened) => opened,
        Err(refused) => return refused,
    };
    if method != Method::GET {
        return reply(StatusCode::METHOD_NOT_ALLOWED, json!({}));
    }
    if wanted == "/cars" {
        let cars = match scope {
            Some(scope) => state.workspace.home_cars(scope, key.places).await,
            None => Ok(Vec::new()),
        };
        return match cars {
            Ok(cars) => reply(
                StatusCode::OK,
                json!({"schema_version": 1, "app_version": env!("CARGO_PKG_VERSION"), "cars": cars}),
            ),
            Err(error) => reply(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"ok": false, "error": error}),
            ),
        };
    }
    let wanted = wanted.strip_prefix("/cars/");
    let Some(id) = wanted.and_then(|rest| rest.strip_suffix("/picture")) else {
        return reply(StatusCode::NOT_FOUND, json!({"error": "not_found"}));
    };
    let found = {
        let core = state.core.lock().unwrap();
        core.session.login_by_key(id).and_then(|login| {
            let wanted = login.vehicle_id.as_deref();
            let car = login
                .cars
                .iter()
                .find(|car| Some(car.id.as_str()) == wanted);
            Some((car?.clone(), scope_of(&core.session, login, false)))
        })
    };
    let Some((car, scope)) = found else {
        return reply(StatusCode::NOT_FOUND, json!({"error": "not_found"}));
    };
    let own = state.workspace.serve(WorkspaceRequest {
        method: "GET".into(),
        path: format!("/api/car-images/{id}"),
        query: String::new(),
        headers: Vec::new(),
        body: Vec::new(),
        scope: Some(scope),
    });
    let own = own.await;
    if own.status == 200 {
        let kind = [(header::CONTENT_TYPE, own.content_type)];
        return (StatusCode::OK, kind, own.body).into_response();
    }
    match model_picture(&state.web_dir, &car) {
        Some(model) => serve_static(state, &format!("/cars/{model}.webp")),
        None => reply(StatusCode::NOT_FOUND, json!({"error": "not_found"})),
    }
}

/// The name of the picture of this model in the web folder, for a car without one of its own.
pub fn model_picture(web_dir: &Path, car: &NioCar) -> Option<String> {
    let plain = |label: &str| {
        let label: String = label.split_whitespace().collect();
        let label = label.to_uppercase().replace("TOURING", "T");
        label.replace("萤火虫", "FIREFLY")
    };
    let files = std::fs::read_dir(web_dir.join("cars")).ok()?.flatten();
    let models: Vec<String> = files
        .filter_map(|file| {
            Some(
                file.file_name()
                    .to_str()?
                    .strip_suffix(".webp")?
                    .to_string(),
            )
        })
        .collect();
    let labels = [car.model.as_deref(), Some(car.name.as_str())];
    labels.into_iter().flatten().map(plain).find_map(|label| {
        let fits = models
            .iter()
            .filter(|model| label.contains(&model.to_uppercase()));
        // An ET5T is not an ET5.
        fits.max_by_key(|model| model.len()).cloned()
    })
}

async fn derive(password: String, salt: String) -> String {
    let work = tokio::task::spawn_blocking(move || password_key(&password, &salt));
    work.await.unwrap_or_default()
}

fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as i64)
}

async fn handle_auth_login(
    state: &Arc<AppState>,
    client: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let now = now_ms();
    let english = in_english(headers);
    {
        let mut core = state.core.lock().unwrap();
        if let Some(retry) = core.auth_failures.retry_after(client, now) {
            let minutes = retry.div_ceil(60);
            let error = format!("尝试次数过多，请 {minutes} 分钟后再试");
            let mut response = html(
                StatusCode::TOO_MANY_REQUESTS,
                login_page(&said(&error, english), english),
                login_csp(),
            );
            response
                .headers_mut()
                .insert("retry-after", retry.to_string().parse().unwrap());
            return response;
        }
        core.auth_failures.record_attempt(client, now);
    }
    let Ok(bytes) = to_bytes(body, AUTH_BODY_LIMIT).await else {
        return reply(StatusCode::BAD_REQUEST, json!({}));
    };
    let text = String::from_utf8_lossy(&bytes);
    let content_type = header_str(headers, "content-type").unwrap_or("");
    let password = if content_type.contains("application/json") {
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("password")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default()
    } else {
        url::form_urlencoded::parse(text.as_bytes())
            .find(|(k, _)| k == "password")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default()
    };
    let mut cookie = None;
    if is_owner_password(state, &password).await {
        let mut core = state.core.lock().unwrap();
        core.auth_failures.clear(client);
        cookie = Some(dash_auth_set_cookie(core.owner.token()));
    } else {
        let salt = {
            let core = state.core.lock().unwrap();
            let salt = core.visitors.salt().to_string();
            (!core.visitors.list().is_empty()).then_some(salt)
        };
        if let Some(salt) = salt {
            let key = derive(password, salt).await;
            let mut core = state.core.lock().unwrap();
            let visitor = core.visitors.with_key(&key);
            cookie = visitor.map(|visitor| dash_auth_set_cookie(&visitor.token));
            if cookie.is_some() {
                core.auth_failures.forgive_one(client);
            }
        }
    }
    let Some(cookie) = cookie else {
        return html(
            StatusCode::UNAUTHORIZED,
            login_page(&said("访问密码不正确", english), english),
            login_csp(),
        );
    };
    to_start(Some(&cookie))
}

/// Remembers which car this browser shows, so that every device can look at another one.
const CAR_COOKIE: &str = "nio_car";

/// The Mac app shows the car that is current in its own service. Connected to another NIO Mate it
/// is one device among others.
fn remembers_car(headers: &HeaderMap) -> bool {
    header_str(headers, "x-desktop") != Some("1") || header_str(headers, "x-client") == Some("1")
}

fn remembered_car(headers: &HeaderMap) -> Option<&str> {
    let key = cookie_header_value(cookie_of(headers), CAR_COOKIE);
    key.filter(|key| !key.is_empty() && remembers_car(headers))
}

/// The car this request is about: the page says it, or the browser remembers it.
fn chosen_car(headers: &HeaderMap) -> Option<&str> {
    let named = header_str(headers, "x-vehicle").filter(|key| !key.is_empty());
    named.or_else(|| remembered_car(headers))
}

fn remember_car(response: &mut Response, key: &str) {
    let cookie = format!("{CAR_COOKIE}={key}; HttpOnly; SameSite=Lax; Path=/; Max-Age=31536000");
    if let Ok(cookie) = cookie.parse() {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
}

/// Belongs to a NIO account and not to a car.
fn nio_account_route(path: &str) -> bool {
    matches!(
        path,
        "/api/checkin-history"
            | "/api/fetch-checkin"
            | "/api/welfare"
            | "/api/welfare/refresh"
            | "/data/checkin.json"
            | "/data/checkin-history.json"
            | "/data/last-fetch-checkin.json"
            | "/data/welfare.json"
    ) || stock_route(path)
}

/// One stock watch runs for all accounts, next to the data of the car that is shown first.
fn stock_route(path: &str) -> bool {
    path.starts_with("/api/stock-watch") || path == "/data/stock-watch.json"
}

/// The cars that have left the accounts, as far as this caller may see them, each with the login its
/// records belong to. Reads the database, so not to be called with the session locked.
fn companions_for(state: &AppState, caller: &Caller) -> Vec<(Companion, SavedLogin)> {
    let (logins, current) = {
        let core = state.core.lock().unwrap();
        let cars = core.session.accounts().iter();
        let cars = cars.flat_map(|account| account.login.cars.iter().map(|car| car.id.clone()));
        (core.session.logins(), cars.collect::<BTreeSet<_>>())
    };
    let mut profiles: Vec<_> = logins.iter().map(|login| login.profile.clone()).collect();
    profiles.sort();
    profiles.dedup();
    let seen = |car: &Companion| {
        caller.limits().is_none_or(|rights| {
            let key = vehicle_key(&car.profile, &car.id);
            rights.level >= Level::All && rights.cars.contains(&key)
        })
    };
    let cars = state.workspace.companions(&profiles, &current).into_iter();
    cars.filter(seen)
        .filter_map(|car| {
            let mut own = logins.iter().filter(|login| login.profile == car.account);
            let brand = |login: &&SavedLogin| car.brand.as_deref() == Some(login.brand.as_str());
            let login = own.clone().find(brand).or(own.next())?.clone();
            Some((car, login))
        })
        .collect()
}

fn listed_car(car: &Companion) -> NioCar {
    NioCar {
        id: car.id.clone(),
        name: car.name.clone().unwrap_or_else(|| NAMELESS.to_string()),
        model: car.model.clone(),
        image: car.image.clone(),
    }
}

/// Only what belongs to this car is left of the orders of the whole account.
fn orders_of(car: &str, body: &[u8]) -> Option<Vec<u8>> {
    let mut change: Value = serde_json::from_slice(body).ok()?;
    let result = change.get_mut("resultData")?;
    let orders = result.get_mut("data")?.as_array_mut()?;
    orders.retain(|order| order["vehicleId"].as_str().map(str::trim) == Some(car));
    let count = orders.len();
    result["total"] = json!(count);
    serde_json::to_vec(&change).ok()
}

/// The session as the pages of this caller see it, with a mark on every paused car.
fn session_state(state: &AppState, caller: &Caller, key: Option<&str>) -> Value {
    let (mut body, protected, todo) = {
        let core = state.core.lock().unwrap();
        let body = match caller.limits() {
            Some(rights) => core.session.seen_by(rights).public_state(key),
            None => core.session.public_state(key),
        };
        let todo = match caller.visitor {
            None if core.owner.can_be_created() => Some("missing"),
            None if core.owner.exists() && core.owner.name().is_empty() => Some("unnamed"),
            _ => None,
        };
        (body, core.owner.exists(), todo)
    };
    let rights = caller.visitor.as_ref().map(|visitor| &visitor.rights);
    body["access"] = json!({
        "level": rights.map_or(Level::Admin, |rights| rights.level),
        "name": rights.map(|rights| &rights.name),
        // Without an account there is nobody to tell apart.
        "protected": protected,
    });
    // What only the owner can do: create the account, or name the one that was made from
    // `NIO_WEB_PASSWORD`.
    if let Some(todo) = todo {
        body["access"]["owner"] = json!(todo);
    }
    let brand = state.actions.as_ref().map(|actions| actions.brand());
    body["loginBrand"] = json!(brand.unwrap_or_default());
    let cars = body.pointer_mut("/session/vehicles");
    for car in cars.and_then(Value::as_array_mut).into_iter().flatten() {
        let id = car["id"].as_str().unwrap_or_default();
        if state.workspace.is_paused(id) {
            car["paused"] = json!(true);
        }
    }
    if body["session"].is_object() {
        let cars = companions_for(state, caller).into_iter().map(|(car, _)| {
            json!({
                "id": car.id,
                "key": vehicle_key(&car.profile, &car.id),
                "name": car.name,
                "model": car.model,
                "image": listed_car(&car).image_path(&car.profile),
                "brand": car.brand,
                "hidden": car.hidden,
                "firstAt": car.first_at,
                "lastAt": car.last_at,
            })
        });
        body["session"]["companions"] = cars.collect();
    }
    body
}

/// What a request about the car of this login is about; `limited` for a visitor.
fn scope_of(session: &SessionCore, login: SavedLogin, limited: bool) -> WorkspaceScope {
    let nio = session.nio_login(&login).map(|login| login.profile);
    let car = login.vehicle_id.as_deref();
    let keeper = car.map_or(login.profile.as_str(), |car| {
        session.keeper(&login.profile, car)
    });
    let accounts = session.accounts().iter();
    WorkspaceScope {
        profile: keeper.to_string(),
        account: Some(login.profile.clone()),
        accounts: accounts.map(|a| a.login.profile.clone()).collect(),
        own_cars: session.cars_of_person(&login.profile),
        vehicle_id: login.vehicle_id.clone(),
        cars: login.cars.clone(),
        garage: session.garage(),
        settings: session.settings_profile().map(str::to_string),
        nio_accounts: session.nio_accounts(nio.as_deref()),
        nio,
        limited,
        until: None,
        ended: session.cars_ended(),
        unbound: session.cars_unbound(),
        login: Some(login),
    }
}

async fn handle_workspace(
    state: &Arc<AppState>,
    caller: &Caller,
    method: &Method,
    path: &str,
    query: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    // Pictures say in their address which car they show.
    let pictured = (method == Method::GET)
        .then(|| {
            let photo = path.starts_with("/api/vehicle-photos/").then(|| {
                url::form_urlencoded::parse(query.as_bytes())
                    .find(|(k, _)| k == "vehicle")
                    .map(|(_, v)| v.into_owned())
            });
            let picture = path.strip_prefix("/api/car-images/").map(str::to_string);
            photo.flatten().or(picture)
        })
        .flatten();
    let x_vehicle = header_str(headers, "x-vehicle").filter(|value| !value.is_empty());
    let named = pictured.as_deref().or(x_vehicle);
    let mut denied = false;
    // What a visitor may see of this answer.
    let mut limits = None;
    let (signed_in, ended, phase, scope) = {
        let core = state.core.lock().unwrap();
        let seen = caller.limits().map(|rights| core.session.seen_by(rights));
        let session = seen.as_ref().unwrap_or(&core.session);
        // Desktop main-window requests use the shown car implicitly; pages name theirs.
        let login = match named {
            Some(key) => session.login_by_key(key),
            None if header_str(headers, "x-desktop") == Some("1") => {
                session.shown(remembered_car(headers))
            }
            None => None,
        };
        let login = login.and_then(|login| {
            if let Some(account) = header_str(headers, "x-account") {
                return session.login_of_account(account);
            }
            if stock_route(path) {
                let first = core.session.first_working();
                let first = first.or_else(|| core.session.shown(None))?;
                return core.session.nio_login(&first).or(Some(first));
            }
            match nio_account_route(path) {
                true => session.nio_login(&login).or(Some(login)),
                false => Some(login),
            }
        });
        if let (Some(rights), Some(login)) = (caller.limits(), &login) {
            let shared = match stock_route(path) {
                true => !rights.accounts.is_empty(),
                false => session.shares(&login.account_key()),
            };
            let of_account = nio_account_route(path) || path == "/api/analytics";
            // Without a car the answer would be about records from before cars were told apart.
            denied = match of_account {
                true => !shared,
                false => login.vehicle_id.is_none(),
            };
            // The panel shows the check-in of the NIO account, whatever car it is about.
            let shared = match path {
                "/api/tray" => session.nio_login(login).is_some(),
                _ => shared,
            };
            let cars: Vec<_> = session
                .garage()
                .into_iter()
                .map(|(_, car)| car.id)
                .collect();
            limits = Some((rights, shared, cars));
        }
        let account = login.as_ref().map(SavedLogin::account_key);
        let account = account.and_then(|key| session.account_by_key(&key));
        let ended = account.and_then(|account| match (account.expired(), account.unbound()) {
            (_, true) => Some("这个账号已解除绑定，重新登录后才能更新"),
            (true, _) => Some("登录已失效，请重新登录"),
            _ => None,
        });
        let limited = caller.limits().is_some();
        let scope = login.map(|login| scope_of(session, login, limited));
        let signed_in = !session.accounts().is_empty();
        (signed_in, ended, session.phase, scope)
    };
    let companion = named
        .filter(|_| signed_in && scope.is_none())
        .and_then(|key| {
            let mut cars = companions_for(state, caller).into_iter();
            cars.find(|(car, _)| vehicle_key(&car.profile, &car.id) == key)
        });
    if companion.is_some() && !of_companion(method.as_str(), path) {
        return match path.starts_with("/data/") {
            true => reply(StatusCode::NOT_FOUND, json!({})),
            false => reply(
                StatusCode::FORBIDDEN,
                json!({"ok": false, "error": "这辆车已经不在账号里，只能查看以前的记录"}),
            ),
        };
    }
    let companion_id = companion.as_ref().map(|(car, _)| car.id.clone());
    let scope = scope.or(companion.map(|(car, login)| {
        let core = state.core.lock().unwrap();
        let seen = caller.limits().map(|rights| core.session.seen_by(rights));
        let mut garage = seen.as_ref().unwrap_or(&core.session).garage();
        garage.push((car.profile.clone(), listed_car(&car)));
        WorkspaceScope {
            profile: car.profile.clone(),
            account: Some(car.account.clone()),
            vehicle_id: Some(car.id.clone()),
            cars: vec![listed_car(&car)],
            garage,
            settings: core.session.settings_profile().map(str::to_string),
            limited: caller.limits().is_some(),
            until: Some(car.last_at),
            login: Some(login),
            ..Default::default()
        }
    }));
    if !signed_in {
        if path.starts_with("/data/") {
            return reply(StatusCode::NOT_FOUND, json!({}));
        }
        return reply(StatusCode::UNAUTHORIZED, json!({}));
    }
    if denied {
        return refused();
    }
    if let Some(why) = ended.filter(|_| asks_nio(method.as_str(), path)) {
        return reply(StatusCode::UNAUTHORIZED, json!({"ok": false, "error": why}));
    }
    if method != Method::GET {
        let host = host_of(headers);
        let origin = header_str(headers, "origin");
        if origin.is_none() || !same_origin(host, origin) {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        if phase != Phase::Idle {
            return reply(
                StatusCode::CONFLICT,
                json!({"error": "正在更新车辆，请稍后重试"}),
            );
        }
    }
    if scope.is_none() {
        if path.starts_with("/api/car-images/") {
            return reply(StatusCode::NOT_FOUND, json!({}));
        }
        return reply(
            StatusCode::CONFLICT,
            json!({"error": "当前车辆已切换，请刷新页面"}),
        );
    }
    if path.starts_with("/data/") && !data_file_allowed(path) {
        return reply(StatusCode::NOT_FOUND, json!({}));
    }
    let Ok(bytes) = to_bytes(body, body_limit(path)).await else {
        let message = json!({"ok": false, "error": "文件过大，或没有传完整"});
        return reply(StatusCode::PAYLOAD_TOO_LARGE, message);
    };
    let req = WorkspaceRequest {
        method: method.as_str().to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers: headers
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|v| (k.as_str().to_string(), v.to_string()))
            })
            .collect(),
        body: bytes.to_vec(),
        scope,
    };
    let mut out = state.workspace.serve(req).await;
    if let Some(car) = companion_id.filter(|_| path == "/data/change.json" && out.status == 200) {
        out.body = orders_of(&car, &out.body).unwrap_or_else(|| b"{}".to_vec());
    }
    if let Some((rights, shared, cars)) = limits.filter(|_| needs_trim(path)) {
        if out.status == 200 {
            let Ok(mut body) = serde_json::from_slice::<Value>(&out.body) else {
                return reply(StatusCode::NOT_FOUND, json!({}));
            };
            trim(path, rights, shared, &cars, &mut body);
            out.body = body.to_string().into_bytes();
        }
    }
    let picture = method == Method::GET && out.content_type.starts_with("image/");
    let mut response = (
        StatusCode::from_u16(out.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        out.body,
    )
        .into_response();
    if picture {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, ASK_FIRST);
    }
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, out.content_type.parse().unwrap());
    response
}

async fn handle_session_write(
    state: &Arc<AppState>,
    caller: &Caller,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let host = host_of(headers);
    let origin = header_str(headers, "origin");
    let x_dash = header_str(headers, "x-dash");
    if method != Method::POST
        || origin.is_none()
        || !same_origin(host, origin)
        || x_dash != Some("1")
    {
        return reply(StatusCode::FORBIDDEN, json!({}));
    }
    if !is_session_route(path) {
        return reply(StatusCode::NOT_FOUND, json!({}));
    }
    if path == "/api/login/code" {
        {
            let core = state.core.lock().unwrap();
            if core.session.phase != Phase::Idle || core.busy {
                return reply(StatusCode::CONFLICT, json!({}));
            }
        }
        let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
        let input: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        let Some(actions) = state.actions.as_ref() else {
            return reply(
                StatusCode::NOT_IMPLEMENTED,
                json!({"error": "当前版本不支持协议登录"}),
            );
        };
        return match actions.send_code(input).await {
            Ok(result) => reply(StatusCode::OK, result),
            Err(message) => reply(StatusCode::BAD_GATEWAY, json!({"error": message})),
        };
    }
    let input = if matches!(path, "/api/login/native" | "/api/account-name") {
        let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => value,
            Err(_) => return reply(StatusCode::BAD_REQUEST, json!({"error": "请求格式无效"})),
        }
    } else if path == "/api/logout" {
        // Earlier versions of the apps send nothing.
        let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
        serde_json::from_slice::<Value>(&bytes).unwrap_or_default()
    } else {
        Value::Null
    };
    let failed = || reply(StatusCode::INTERNAL_SERVER_ERROR, json!({}));
    let missing = || reply(StatusCode::NOT_FOUND, json!({}));
    let mut chosen = chosen_car(headers).map(str::to_string);
    let mut action = None;
    let mut running = None;
    {
        let mut core = state.core.lock().unwrap();
        let seen = caller.limits().map(|rights| core.session.seen_by(rights));
        // Looking at another car waits for nothing.
        if path == "/api/select" {
            let wanted = header_str(headers, "x-vehicle").unwrap_or("");
            let session = seen.as_ref().unwrap_or(&core.session);
            let Some(login) = session.login_by_key(wanted) else {
                return missing();
            };
            // What a visitor looks at says nothing about where other devices should start.
            if seen.is_none() {
                if core.session.show_first(&login).is_err() {
                    return failed();
                }
                action = Some(SessionAction::Changed);
            }
            chosen = Some(wanted.to_string());
        } else if core.session.phase != Phase::Idle || core.busy {
            return reply(StatusCode::CONFLICT, json!({}));
        }
        // The account the page means, or the one of the car it shows.
        let session = seen.as_ref().unwrap_or(&core.session);
        let shown = session.shown(chosen.as_deref());
        let account = match header_str(headers, "x-account") {
            Some(key) => core.session.account_by_key(key),
            None => match &shown {
                Some(login) => core.session.account_by_key(&login.account_key()),
                None => core.session.account(),
            },
        };
        let account = account.map(|account| account.login.account_key());
        match path {
            "/api/select" => {}
            "/api/login/native" => {
                core.session.start_login();
                action = Some(SessionAction::Login(input));
            }
            "/api/logout" => {
                let Some(account) = account else {
                    return missing();
                };
                let done = match input["forget"] == true {
                    true => core.session.remove(&account),
                    false => core.session.unbind(&account, now_ms()),
                };
                if done.is_err() {
                    return failed();
                }
                core.session.notice.clear();
                action = Some(SessionAction::Changed);
            }
            "/api/account-name" => {
                let name = input["name"].as_str().unwrap_or("").trim();
                let name: String = name.chars().take(20).collect();
                let name = (!name.is_empty()).then_some(name);
                let renamed = account
                    .is_some_and(|key| core.session.update(&key, |account| account.name = name));
                if !renamed {
                    return missing();
                }
            }
            "/api/renew" => {
                let Some(account) = account else {
                    return missing();
                };
                let saved = core.session.account_by_key(&account);
                if saved.is_some_and(nio_auth::SavedAccount::unbound) {
                    return reply(StatusCode::UNAUTHORIZED, json!({}));
                }
                action = Some(SessionAction::Renew(account));
                running = Some(Phase::Renewing);
            }
            "/api/verify" => {
                let login = match header_str(headers, "x-account") {
                    Some(key) if seen.is_none() => core.session.login_of_account(key),
                    _ => shown,
                };
                let Some(login) = login else {
                    return missing();
                };
                if session.ended(&login) {
                    return reply(StatusCode::UNAUTHORIZED, json!({}));
                }
                action = Some(SessionAction::Verify(Box::new(login)));
                running = Some(Phase::Verifying);
            }
            _ => return missing(),
        }
        // Claim the session before the action task starts, so nothing else can slip in between.
        if let Some(phase) = running.filter(|_| state.actions.is_some()) {
            core.session.phase = phase;
        }
    }
    let response_body = session_state(state, caller, chosen.as_deref());
    if let (Some(actions), Some(action)) = (state.actions.clone(), action) {
        let state_for_action = state.clone();
        tokio::spawn(async move {
            actions.dispatch(state_for_action, action).await;
        });
    }
    let mut response = reply(StatusCode::ACCEPTED, response_body);
    if path == "/api/select" {
        remember_car(&mut response, &chosen.unwrap_or_default());
    }
    response
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new().fallback(handle_request).with_state(state)
}

pub fn build_state(
    session: SessionCore,
    owner: impl Into<Owner>,
    workspace: Arc<dyn WorkspaceHandler>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    state_with_actions(session, owner, workspace, None, web_dir, data_dir)
}

pub fn build_state_with_actions(
    session: SessionCore,
    owner: impl Into<Owner>,
    workspace: Arc<dyn WorkspaceHandler>,
    actions: Arc<dyn SessionActions>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    state_with_actions(session, owner, workspace, Some(actions), web_dir, data_dir)
}

fn state_with_actions(
    session: SessionCore,
    owner: impl Into<Owner>,
    workspace: Arc<dyn WorkspaceHandler>,
    actions: Option<Arc<dyn SessionActions>>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    Arc::new(AppState {
        core: Mutex::new(CoreState {
            session,
            owner: owner.into(),
            visitors: Visitors::open(data_dir.as_ref().join(VISITORS_FILE)),
            reader: Reader::open(data_dir.as_ref().join(READER_FILE)),
            home: Reader::open(data_dir.as_ref().join(HOME_FILE)),
            auth_failures: AuthFailures::default(),
            busy: false,
        }),
        workspace,
        actions,
        web_dir: web_dir.as_ref().to_path_buf(),
        data_dir: data_dir.as_ref().to_path_buf(),
        listen_port: std::sync::atomic::AtomicU16::new(PORT),
    })
}

/// Starts the session server. Docker keeps the historical `0.0.0.0` bind; the desktop daemon
/// sets `NIO_BIND_HOST=127.0.0.1` so only loopback can reach it.
/// Serves `app`, which is [`router`] or something built around it.
pub async fn serve(app: Router, state: Arc<AppState>, port: u16) -> std::io::Result<()> {
    state
        .listen_port
        .store(port, std::sync::atomic::Ordering::Relaxed);
    let host = std::env::var("NIO_BIND_HOST")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await
}

pub fn default_port() -> u16 {
    PORT
}

pub fn cookie_value<'a>(cookie_header: Option<&'a str>, name: &str) -> Option<&'a str> {
    cookie_header_value(cookie_header, name)
}
