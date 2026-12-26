use crate::guards::{
    auth_cookie_header, cookie_header_value, local_request_for_port, login_csp, login_page,
    may_access, module_csp, page_csp, password_matches, same_origin, AuthFailures, PORT,
};
use crate::session::{is_session_route, Phase, SessionCore};
use axum::body::{to_bytes, Body};
use axum::extract::State;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use nio_auth::{dash_auth_token, dash_view_set_cookie};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const AUTH_BODY_LIMIT: usize = 4096;

/// Active account/vehicle scope of the session that issued a workspace request.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceScope {
    pub profile: String,
    pub vehicle_id: Option<String>,
    pub cars: Vec<nio_auth::NioCar>,
    /// Active-session login used by session-authenticated backend requests (e.g. change sync).
    pub login: Option<nio_auth::SavedLogin>,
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
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>>;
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
    pub web_password: String,
    pub auth_failures: AuthFailures,
    pub busy: bool,
    pub viewer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAction {
    Login,
    NativeLogin(Value),
    Renew,
    ApplyRenewal(nio_auth::WebLogin),
    Verify,
    Select(String),
}

/// Optional orchestrator invoked after a session write is accepted (login sidecar / verify).
pub trait SessionActions: Send + Sync {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>>;
    fn cancel(&self) {}
    fn send_code(
        &self,
        _input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        Box::pin(async { Err("当前版本不支持协议登录".to_string()) })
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
            if mime.starts_with("image/") {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    "private, max-age=86400".parse().unwrap(),
                );
            }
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
    if request.uri().path() == "/screen" {
        return handle_screen(state, request).await;
    }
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

    let web_password = state.core.lock().unwrap().web_password.clone();
    let auth_required = !web_password.trim().is_empty();
    let login_view = auth_required && method == Method::GET && !url.starts_with("/api/");
    let host_header = host_of(&headers).unwrap_or("127.0.0.1:17861").to_string();

    let mut response = route(
        &state,
        method,
        method_str,
        url,
        path,
        query,
        headers,
        body,
        &web_password,
        auth_required,
    )
    .await;
    let out_headers = response.headers_mut();
    out_headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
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
    response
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
    body: Body,
    web_password: &str,
    auth_required: bool,
) -> Response {
    let host = host_of(&headers).map(str::to_string);
    let origin = header_str(&headers, "origin").map(str::to_string);
    let sec_fetch_mode = header_str(&headers, "sec-fetch-mode").map(str::to_string);
    let sec_fetch_site = header_str(&headers, "sec-fetch-site").map(str::to_string);
    if !local_request_for_port(
        host.as_deref(),
        origin.as_deref(),
        &method_str,
        &url,
        sec_fetch_mode.as_deref(),
        sec_fetch_site.as_deref(),
        auth_required,
        state.listen_port.load(std::sync::atomic::Ordering::Relaxed),
    ) {
        return reply(StatusCode::FORBIDDEN, json!({}));
    }

    if path == "/health" {
        return if method == Method::GET {
            reply(StatusCode::OK, json!({"ok": true}))
        } else {
            reply(StatusCode::METHOD_NOT_ALLOWED, json!({}))
        };
    }

    if auth_required && path == "/auth/login" && method == Method::POST {
        return handle_auth_login(state, &headers, body, web_password).await;
    }

    let cookie = cookie_of(&headers).map(str::to_string);
    if auth_required && !may_access(cookie.as_deref(), web_password) {
        if path.starts_with("/api/") {
            return reply(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
        }
        return html(StatusCode::OK, login_page(""), login_csp());
    }

    if (path.starts_with("/api/") && !is_session_route(&path)) || path.starts_with("/data/") {
        return handle_workspace(state, &method, &path, &query, &headers, body).await;
    }

    if method == Method::GET {
        if path == "/api/session" {
            let core = state.core.lock().unwrap();
            return reply(StatusCode::OK, core.session.public_state(cookie.as_deref()));
        }
        if path.starts_with("/api/") {
            return reply(StatusCode::NOT_FOUND, json!({}));
        }
        if path.starts_with("/data/") {
            return serve_data(state, &path);
        }
        return serve_static(state, &path);
    }

    handle_session_write(state, &method, &path, &headers, cookie.as_deref(), body).await
}

async fn handle_auth_login(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    body: Body,
    web_password: &str,
) -> Response {
    let client = "unknown".to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    {
        let core = state.core.lock().unwrap();
        if let Some(retry) = core.auth_failures.retry_after(&client, now) {
            let mut response = html(
                StatusCode::TOO_MANY_REQUESTS,
                login_page("尝试次数过多，请稍后再试"),
                login_csp(),
            );
            response
                .headers_mut()
                .insert("retry-after", retry.to_string().parse().unwrap());
            return response;
        }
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
    if !password_matches(&password, web_password) {
        state
            .core
            .lock()
            .unwrap()
            .auth_failures
            .record_failure(&client, now);
        return html(
            StatusCode::UNAUTHORIZED,
            login_page("访问密码不正确"),
            login_csp(),
        );
    }
    state.core.lock().unwrap().auth_failures.clear(&client);
    let mut response = StatusCode::SEE_OTHER.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        auth_cookie_header(web_password).parse().unwrap(),
    );
    response
        .headers_mut()
        .insert(header::LOCATION, "/".parse().unwrap());
    response
}

async fn handle_workspace(
    state: &Arc<AppState>,
    method: &Method,
    path: &str,
    query: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let (active, phase, key, scope) = {
        let core = state.core.lock().unwrap();
        let session = &core.session;
        (
            session.has_active_account(),
            session.phase,
            session.workspace_key(),
            session.account().map(|account| WorkspaceScope {
                profile: account.login.profile.clone(),
                vehicle_id: account.login.vehicle_id.clone(),
                cars: account.login.cars.clone(),
                login: Some(account.login.clone()),
            }),
        )
    };
    if !active {
        if path.starts_with("/data/") {
            return reply(StatusCode::NOT_FOUND, json!({}));
        }
        return reply(StatusCode::UNAUTHORIZED, json!({}));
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
    let x_vehicle = header_str(headers, "x-vehicle").filter(|value| !value.is_empty());
    let bound_photo = method == Method::GET
        && path.starts_with("/api/vehicle-photos/")
        && url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "vehicle")
            .map(|(_, v)| v.into_owned())
            .as_deref()
            == key.as_deref();
    // Desktop main-window requests use the currently selected vehicle implicitly. Explicit
    // X-Vehicle headers (iframe modules / after a switch) must still match the active scope.
    if let Some(requested) = x_vehicle {
        if Some(requested) != key.as_deref() && !bound_photo {
            return reply(
                StatusCode::CONFLICT,
                json!({"error": "当前车辆已切换，请刷新页面"}),
            );
        }
    } else if header_str(headers, "x-desktop") != Some("1") && !bound_photo {
        return reply(
            StatusCode::CONFLICT,
            json!({"error": "当前车辆已切换，请刷新页面"}),
        );
    }
    if path.starts_with("/data/") && !data_file_allowed(path) {
        return reply(StatusCode::NOT_FOUND, json!({}));
    }
    let bytes = to_bytes(body, 64 * 1024 * 1024).await.unwrap_or_default();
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
    let out = state.workspace.serve(req).await;
    let mut response = (
        StatusCode::from_u16(out.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        out.body,
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, out.content_type.parse().unwrap());
    response
}

async fn handle_session_write(
    state: &Arc<AppState>,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    cookie: Option<&str>,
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
    if path == "/api/renew/apply" {
        if header_str(headers, "x-desktop") != Some("1") {
            return reply(StatusCode::FORBIDDEN, json!({}));
        }
        let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
        let login: nio_auth::WebLogin = match serde_json::from_slice(&bytes) {
            Ok(login) => login,
            Err(_) => {
                return reply(
                    StatusCode::BAD_REQUEST,
                    json!({"error": "续期凭据格式无效"}),
                )
            }
        };
        let response_body;
        {
            let mut core = state.core.lock().unwrap();
            if core.session.phase != Phase::Idle || core.busy {
                return reply(StatusCode::CONFLICT, json!({}));
            }
            if core.session.account().is_none() {
                return reply(StatusCode::NOT_FOUND, json!({}));
            }
            let Some(actions) = state.actions.clone() else {
                return reply(
                    StatusCode::NOT_IMPLEMENTED,
                    json!({"error": "当前版本不支持会话续期"}),
                );
            };
            core.session.phase = Phase::Renewing;
            response_body = core.session.public_state(cookie);
            let state_for_action = state.clone();
            tokio::spawn(async move {
                actions
                    .dispatch(state_for_action, SessionAction::ApplyRenewal(login))
                    .await;
            });
        }
        return reply(StatusCode::ACCEPTED, response_body);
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
    let native_input = if path == "/api/login/native" {
        let bytes = to_bytes(body, 64 * 1024).await.unwrap_or_default();
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => Some(value),
            Err(_) => return reply(StatusCode::BAD_REQUEST, json!({"error": "请求格式无效"})),
        }
    } else {
        None
    };
    if path == "/api/cancel" {
        let mut core = state.core.lock().unwrap();
        if core.session.own_login(cookie) && core.session.owner.is_some() {
            core.session.finish_visit();
            drop(core);
            if let Some(actions) = state.actions.as_ref() {
                actions.cancel();
            }
            return reply(StatusCode::ACCEPTED, json!({}));
        }
        return reply(StatusCode::FORBIDDEN, json!({}));
    }
    let mut pending_action = None;
    let mut running = None;
    let mut login_owner = None;
    let response_body;
    {
        let mut core = state.core.lock().unwrap();
        if core.session.phase != Phase::Idle || core.busy {
            return reply(StatusCode::CONFLICT, json!({}));
        }
        match path {
            "/api/login" => {
                login_owner = Some(core.session.start_login());
                pending_action = Some(SessionAction::Login);
            }
            "/api/login/native" => {
                core.session.start_native_login();
                pending_action = Some(SessionAction::NativeLogin(
                    native_input.unwrap_or(Value::Null),
                ));
            }
            "/api/logout" => {
                if core.session.logout().is_err() {
                    return reply(StatusCode::INTERNAL_SERVER_ERROR, json!({}));
                }
            }
            "/api/renew" => {
                if core.session.account().is_none() {
                    return reply(StatusCode::NOT_FOUND, json!({}));
                }
                pending_action = Some(SessionAction::Renew);
                running = Some(Phase::Renewing);
            }
            "/api/verify" => {
                if core.session.account().is_none() {
                    return reply(StatusCode::NOT_FOUND, json!({}));
                }
                pending_action = Some(SessionAction::Verify);
                running = Some(Phase::Verifying);
            }
            "/api/select" => {
                let Some(account) = core.session.account() else {
                    return reply(StatusCode::NOT_FOUND, json!({}));
                };
                if matches!(account.result, nio_auth::AccountResult::Reauth) {
                    return reply(StatusCode::NOT_FOUND, json!({}));
                }
                let requested = header_str(headers, "x-vehicle").unwrap_or("");
                let found =
                    account.login.cars.iter().any(|car| {
                        nio_auth::vehicle_key(&account.login.profile, &car.id) == requested
                    });
                if !found {
                    return reply(StatusCode::NOT_FOUND, json!({}));
                }
                let selected = account
                    .login
                    .cars
                    .iter()
                    .find(|car| nio_auth::vehicle_key(&account.login.profile, &car.id) == requested)
                    .map(|car| car.id.clone())
                    .unwrap_or_default();
                pending_action = Some(SessionAction::Select(selected));
                running = Some(Phase::Verifying);
            }
            _ => return reply(StatusCode::NOT_FOUND, json!({})),
        }
        // Claim the session before the action task starts, so nothing else can slip in between.
        if let Some(phase) = running.filter(|_| state.actions.is_some()) {
            core.session.phase = phase;
        }
        response_body = core.session.public_state(cookie);
    }
    if let (Some(actions), Some(action)) = (state.actions.clone(), pending_action) {
        let state_for_action = state.clone();
        tokio::spawn(async move {
            actions.dispatch(state_for_action, action).await;
        });
    }
    let mut response = reply(StatusCode::ACCEPTED, response_body);
    if let Some(owner) = login_owner {
        response.headers_mut().insert(
            header::SET_COOKIE,
            dash_view_set_cookie(&owner).parse().unwrap(),
        );
    }
    response
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new().fallback(handle_request).with_state(state)
}

pub fn build_state(
    session: SessionCore,
    web_password: impl Into<String>,
    workspace: Arc<dyn WorkspaceHandler>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    state_with_actions(session, web_password, workspace, None, web_dir, data_dir)
}

pub fn build_state_with_actions(
    session: SessionCore,
    web_password: impl Into<String>,
    workspace: Arc<dyn WorkspaceHandler>,
    actions: Arc<dyn SessionActions>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    state_with_actions(
        session,
        web_password,
        workspace,
        Some(actions),
        web_dir,
        data_dir,
    )
}

fn state_with_actions(
    session: SessionCore,
    web_password: impl Into<String>,
    workspace: Arc<dyn WorkspaceHandler>,
    actions: Option<Arc<dyn SessionActions>>,
    web_dir: impl AsRef<Path>,
    data_dir: impl AsRef<Path>,
) -> Arc<AppState> {
    Arc::new(AppState {
        core: Mutex::new(CoreState {
            session,
            web_password: web_password.into(),
            auth_failures: AuthFailures::default(),
            busy: false,
            viewer: false,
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
pub async fn serve(state: Arc<AppState>, port: u16) -> std::io::Result<()> {
    state
        .listen_port
        .store(port, std::sync::atomic::Ordering::Relaxed);
    let host = std::env::var("NIO_BIND_HOST")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    axum::serve(listener, router(state)).await
}

pub fn default_port() -> u16 {
    PORT
}

pub fn auth_token_for(web_password: &str) -> String {
    dash_auth_token(web_password)
}

pub fn cookie_value<'a>(cookie_header: Option<&'a str>, name: &str) -> Option<&'a str> {
    cookie_header_value(cookie_header, name)
}

fn websocket_accept(key: &str) -> String {
    use base64::Engine;
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

/// `/screen`: raw TCP splice to the local x11vnc WebSocket bridge (127.0.0.1:5900),
/// preserving the binary subprotocol and all handshake headers.
async fn handle_screen(state: Arc<AppState>, mut request: Request<Body>) -> Response {
    let headers = request.headers().clone();
    let web_password = state.core.lock().unwrap().web_password.clone();
    let auth_required = !web_password.trim().is_empty();
    let host = host_of(&headers).map(str::to_string);
    let origin = header_str(&headers, "origin").map(str::to_string);
    let cookie = cookie_of(&headers).map(str::to_string);
    let sec_fetch_mode = header_str(&headers, "sec-fetch-mode").map(str::to_string);
    let sec_fetch_site = header_str(&headers, "sec-fetch-site").map(str::to_string);
    if !local_request_for_port(
        host.as_deref(),
        origin.as_deref(),
        "GET",
        "/screen",
        sec_fetch_mode.as_deref(),
        sec_fetch_site.as_deref(),
        auth_required,
        state.listen_port.load(std::sync::atomic::Ordering::Relaxed),
    ) || origin.is_none()
        || !same_origin(host.as_deref(), origin.as_deref())
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if auth_required && !may_access(cookie.as_deref(), &web_password) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let key = header_str(&headers, "sec-websocket-key")
        .unwrap_or("")
        .to_string();
    let upgrade_header = header_str(&headers, "upgrade").unwrap_or("");
    if key.is_empty() || !upgrade_header.eq_ignore_ascii_case("websocket") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    {
        let mut core = state.core.lock().unwrap();
        if core.session.phase != Phase::Login
            || !core.session.own_login(cookie.as_deref())
            || core.viewer
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        core.viewer = true;
    }
    let protocol = header_str(&headers, "sec-websocket-protocol").map(str::to_string);
    let protocol_for_task = protocol.clone();
    let version = header_str(&headers, "sec-websocket-version")
        .unwrap_or("13")
        .to_string();
    let accept = websocket_accept(&key);
    let on_upgrade = hyper::upgrade::on(&mut request);
    let state_for_task = state.clone();
    tokio::spawn(async move {
        let upgraded = match on_upgrade.await {
            Ok(upgraded) => upgraded,
            Err(_) => {
                state_for_task.core.lock().unwrap().viewer = false;
                return;
            }
        };
        let mut stream = match tokio::net::TcpStream::connect(("127.0.0.1", 5900)).await {
            Ok(stream) => stream,
            Err(_) => {
                state_for_task.core.lock().unwrap().viewer = false;
                return;
            }
        };
        let mut handshake = vec![
            "GET / HTTP/1.1".to_string(),
            "Host: localhost:5900".to_string(),
            "Upgrade: websocket".to_string(),
            "Connection: Upgrade".to_string(),
            "Origin: http://localhost:5900".to_string(),
            format!("Sec-WebSocket-Key: {key}"),
            format!("Sec-WebSocket-Version: {version}"),
        ];
        if let Some(protocol) = protocol_for_task.as_ref() {
            handshake.push(format!("Sec-WebSocket-Protocol: {protocol}"));
        }
        let text = format!("{}\r\n\r\n", handshake.join("\r\n"));
        if tokio::io::AsyncWriteExt::write_all(&mut stream, text.as_bytes())
            .await
            .is_err()
        {
            state_for_task.core.lock().unwrap().viewer = false;
            return;
        }
        // x11vnc natively speaks WebSocket; consume its 101 handshake response before splicing.
        let mut response_head = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tokio::io::AsyncReadExt::read(&mut stream, &mut byte),
            )
            .await
            {
                Ok(Ok(0)) | Ok(Err(_)) | Err(_) => {
                    state_for_task.core.lock().unwrap().viewer = false;
                    return;
                }
                Ok(Ok(_)) => {
                    response_head.push(byte[0]);
                    if response_head.ends_with(b"\r\n\r\n") {
                        break;
                    }
                    if response_head.len() > 8192 {
                        state_for_task.core.lock().unwrap().viewer = false;
                        return;
                    }
                }
            }
        }
        if !response_head.starts_with(b"HTTP/1.1 101") {
            state_for_task.core.lock().unwrap().viewer = false;
            return;
        }
        let mut upgraded = hyper_util::rt::TokioIo::new(upgraded);
        let _ = tokio::io::copy_bidirectional(&mut upgraded, &mut stream).await;
        state_for_task.core.lock().unwrap().viewer = false;
    });

    let mut response = StatusCode::SWITCHING_PROTOCOLS.into_response();
    let out = response.headers_mut();
    out.insert(header::UPGRADE, "websocket".parse().unwrap());
    out.insert(header::CONNECTION, "Upgrade".parse().unwrap());
    out.insert("sec-websocket-accept", accept.parse().unwrap());
    if let Some(protocol) = protocol {
        if let Ok(value) = protocol.parse() {
            out.insert("sec-websocket-protocol", value);
        }
    }
    response
}
