use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tower::ServiceExt;

fn vectors() -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/session/vectors.json"),
        )
        .unwrap(),
    )
    .unwrap()
}

fn account() -> nio_auth::SavedAccount {
    serde_json::from_value(vectors()["shapes"]["savedAccount"].clone()).unwrap()
}

fn temp_root(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nio-api-{name}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(dir.join("web")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("web/index.html"), "<html>ok</html>").unwrap();
    std::fs::write(dir.join("web/app.js"), "console.log(1)").unwrap();
    std::fs::write(dir.join("data/vehicle.json"), "{\"ok\":true}").unwrap();
    dir
}

struct EchoWorkspace;
impl WorkspaceHandler for EchoWorkspace {
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        Box::pin(async move {
            WorkspaceResponse::json(
                200,
                json!({"ok": true, "path": request.path, "method": request.method}),
            )
        })
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8_lossy(&bytes).to_string()
}

fn state(
    password: &str,
    workspace: Arc<dyn WorkspaceHandler>,
    root: &std::path::Path,
) -> Arc<AppState> {
    build_state(
        SessionCore::memory(Some(account())),
        password,
        workspace,
        root.join("web"),
        root.join("data"),
    )
}

fn req(method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:17861");
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

#[test]
fn guards_match_contract() {
    assert!(local_request(
        Some("127.0.0.1:17861"),
        None,
        "GET",
        "/health",
        None,
        None,
        false
    ));
    assert!(!local_request(
        Some("evil:17861"),
        None,
        "GET",
        "/health",
        None,
        None,
        false
    ));
    assert!(local_request(
        Some("dash.example"),
        Some("https://dash.example"),
        "GET",
        "/",
        None,
        Some("same-origin"),
        true
    ));
    assert!(!local_request(
        Some("dash.example"),
        Some("https://evil.example"),
        "GET",
        "/",
        None,
        None,
        true
    ));
    assert!(local_request(
        Some("dash.example"),
        None,
        "GET",
        "/",
        Some("navigate"),
        Some("cross-site"),
        true
    ));
    assert!(!local_request(
        Some("dash.example"),
        None,
        "GET",
        "/x",
        None,
        Some("cross-site"),
        true
    ));
    assert!(password_matches("abc", "abc"));
    assert!(!password_matches("abc", "abd"));
    let mut failures = AuthFailures::default();
    for _ in 0..10 {
        failures.record_failure("1.2.3.4", 1_000);
    }
    assert_eq!(failures.retry_after("1.2.3.4", 1_000), Some(600));
    assert_eq!(failures.retry_after("1.2.3.4", 601_001), None);
    failures.clear("1.2.3.4");
    assert_eq!(failures.retry_after("1.2.3.4", 1_001), None);
}

#[tokio::test]
async fn open_mode_serves_health_static_data_and_session_state() {
    let root = temp_root("open");
    let app = router(state("", Arc::new(EchoWorkspace), &root));

    let res = app
        .clone()
        .oneshot(req("GET", "/health", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await, json!({"ok": true}));

    let res = app.clone().oneshot(req("GET", "/", &[], "")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_text(res).await, "<html>ok</html>");

    let res = app
        .clone()
        .oneshot(req("GET", "/app.js", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/javascript");

    let res = app
        .clone()
        .oneshot(req("GET", "/../secret", &[], ""))
        .await
        .unwrap();
    assert!(res.status() == StatusCode::NOT_FOUND || res.status() == StatusCode::FORBIDDEN);

    let res = app
        .clone()
        .oneshot(req(
            "GET",
            "/data/vehicle.json",
            &[("x-vehicle", "55a9ba452fda01959a6639e7")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(req(
            "GET",
            "/data/unknown.json",
            &[("x-vehicle", "55a9ba452fda01959a6639e7")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let res = app
        .clone()
        .oneshot(req("GET", "/api/session", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["phase"], "idle");
    assert_eq!(body["session"]["result"], "initial");
    assert_eq!(
        body["session"]["vehicles"][0]["key"],
        "55a9ba452fda01959a6639e7"
    );
    assert!(!body.to_string().contains("vector-token-0123456789"));

    let res = app
        .clone()
        .oneshot(req(
            "GET",
            "/api/unknown",
            &[("x-vehicle", "55a9ba452fda01959a6639e7")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["path"], "/api/unknown");

    let res = app
        .clone()
        .oneshot(req("GET", "/api/unknown", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn password_mode_gates_api_and_sets_auth_cookie() {
    let root = temp_root("auth");
    let app = router(state("secret-pw", Arc::new(EchoWorkspace), &root));

    let res = app
        .clone()
        .oneshot(req("GET", "/api/session", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(res).await, json!({"error": "unauthorized"}));

    let res = app.clone().oneshot(req("GET", "/", &[], "")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(body_text(res).await.contains("访问密码"));

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/auth/login",
            &[("content-type", "application/x-www-form-urlencoded")],
            "password=wrong",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/auth/login",
            &[("content-type", "application/x-www-form-urlencoded")],
            "password=secret-pw",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let set_cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_string();
    let token = nio_auth::dash_auth_token("secret-pw");
    assert_eq!(
        set_cookie,
        format!("dash_auth={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000")
    );
    assert_eq!(res.headers()[header::LOCATION], "/");

    let cookie = format!("dash_auth={token}");
    let res = app
        .clone()
        .oneshot(req("GET", "/api/session", &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    for _ in 0..10 {
        let _ = app
            .clone()
            .oneshot(req(
                "POST",
                "/auth/login",
                &[("content-type", "application/x-www-form-urlencoded")],
                "password=wrong",
            ))
            .await
            .unwrap();
    }
    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/auth/login",
            &[("content-type", "application/x-www-form-urlencoded")],
            "password=secret-pw",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(res.headers().contains_key("retry-after"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn session_writes_require_origin_and_x_dash_and_issue_view_cookie() {
    let root = temp_root("writes");
    let app = router(state("", Arc::new(EchoWorkspace), &root));

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/login",
            &[("origin", "http://127.0.0.1:17861")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/login",
            &[("origin", "http://127.0.0.1:17861"), ("x-dash", "1")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let view_cookie = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_string();
    assert!(view_cookie.starts_with("dash_view="));
    assert!(view_cookie.contains("HttpOnly; SameSite=Strict; Path=/; Max-Age=300"));
    let owner = view_cookie.split(';').next().unwrap().to_string();

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/cancel",
            &[
                ("origin", "http://127.0.0.1:17861"),
                ("x-dash", "1"),
                ("cookie", &owner),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/logout",
            &[("origin", "http://127.0.0.1:17861"), ("x-dash", "1")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let body = body_json(res).await;
    assert!(body["session"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn workspace_writes_check_origin_and_phase() {
    let root = temp_root("workspace-write");
    let state = state("", Arc::new(EchoWorkspace), &root);
    let key = "55a9ba452fda01959a6639e7";
    let app = router(state.clone());
    let res = app
        .clone()
        .oneshot(req("POST", "/api/trigger", &[("x-vehicle", key)], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/trigger",
            &[("x-vehicle", key), ("origin", "http://127.0.0.1:17861")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    state.core.lock().unwrap().session.phase = Phase::Renewing;
    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/trigger",
            &[("x-vehicle", key), ("origin", "http://127.0.0.1:17861")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn no_workspace_returns_404_for_unknown_api() {
    let root = temp_root("no-workspace");
    let app = router(state("", Arc::new(NoWorkspace), &root));
    let res = app
        .clone()
        .oneshot(req(
            "GET",
            "/api/drives",
            &[("x-vehicle", "55a9ba452fda01959a6639e7")],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn screen_requires_login_phase_owner_and_websocket_headers() {
    let root = temp_root("screen");
    let state = state("", Arc::new(EchoWorkspace), &root);
    let app = router(state.clone());
    let res = app
        .clone()
        .oneshot(req("GET", "/screen", &[], ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    {
        let mut core = state.core.lock().unwrap();
        core.session.phase = Phase::Login;
        core.session.owner = Some("owner-1".into());
    }
    let res = app
        .clone()
        .oneshot(req(
            "GET",
            "/screen",
            &[
                ("origin", "http://127.0.0.1:17861"),
                ("upgrade", "websocket"),
                ("connection", "Upgrade"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "13"),
                ("cookie", "dash_view=owner-1"),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(
        res.headers()["sec-websocket-accept"],
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
    assert!(state.core.lock().unwrap().viewer);
    std::fs::remove_dir_all(root).unwrap();
}

type RenewalSeen = Arc<std::sync::Mutex<Vec<(String, usize, Option<i64>)>>>;

struct RecordingActions {
    seen: RenewalSeen,
}

impl SessionActions for RecordingActions {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        if let SessionAction::ApplyRenewal(login) = action {
            self.seen
                .lock()
                .unwrap()
                .push((login.user_id, login.token.len(), login.expires_at));
        }
        state.core.lock().unwrap().session.finish_visit();
        Box::pin(async {})
    }
}

#[tokio::test]
async fn desktop_renewal_apply_requires_x_desktop_and_dispatches_web_login() {
    let root = temp_root("renew-apply");
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let actions = Arc::new(RecordingActions { seen: seen.clone() });
    let app = router(build_state_with_actions(
        SessionCore::memory(Some(account())),
        "",
        Arc::new(EchoWorkspace),
        actions,
        root.join("web"),
        root.join("data"),
    ));
    let body = r#"{"token":"token-1234567890123456","expiresAt":1900000000000,"userId":"user-1"}"#;

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/renew/apply",
            &[("origin", "http://127.0.0.1:17861"), ("x-dash", "1")],
            body,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/renew/apply",
            &[
                ("origin", "http://127.0.0.1:17861"),
                ("x-dash", "1"),
                ("x-desktop", "1"),
            ],
            "{",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/renew/apply",
            &[
                ("origin", "http://127.0.0.1:17861"),
                ("x-dash", "1"),
                ("x-desktop", "1"),
            ],
            body,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let state_body = body_json(res).await;
    assert_eq!(state_body["phase"], "renewing");
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        &[("user-1".to_string(), 22, Some(1_900_000_000_000))]
    );
    std::fs::remove_dir_all(root).unwrap();
}
