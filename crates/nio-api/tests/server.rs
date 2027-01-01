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
    let mut failures = AuthFailures::default();
    for _ in 0..10 {
        failures.record_attempt("1.2.3.4", 1_000);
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
    let policy = res.headers()[header::CONTENT_SECURITY_POLICY].clone();
    assert!(policy.to_str().unwrap().contains("manifest-src 'self'"));
    let page = body_text(res).await;
    assert!(page.contains("访问密码"));

    // The files of that page are public, everything else still leads to the page itself.
    for (icon, kind) in [
        ("icon.svg", "image/svg+xml"),
        ("apple-touch-icon.png", "image/png"),
        ("manifest.webmanifest", "application/manifest+json"),
        ("road.svg", "image/svg+xml"),
    ] {
        std::fs::write(root.join("web").join(icon), "icon").unwrap();
        assert!(page.contains(&format!("=\"/{icon}\"")));
        let res = app
            .clone()
            .oneshot(req("GET", &format!("/{icon}"), &[], ""))
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CONTENT_TYPE], kind);
        assert_eq!(body_text(res).await, "icon");
    }
    let res = app
        .clone()
        .oneshot(req("GET", "/app.js", &[], ""))
        .await
        .unwrap();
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

    let send = |from: &str, visitor: Option<String>, given: &str| {
        let form = [("content-type", "application/x-www-form-urlencoded")];
        let mut request = req("POST", "/auth/login", &form, &format!("password={given}"));
        if let Some(visitor) = visitor {
            let headers = request.headers_mut();
            headers.insert("cf-connecting-ip", visitor.parse().unwrap());
        }
        let address: std::net::SocketAddr = format!("{from}:50000").parse().unwrap();
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(address));
        app.clone().oneshot(request)
    };
    let attempt = |from: &str, given: &str| send(from, None, given);
    for _ in 0..10 {
        let _ = attempt("192.168.1.8", "wrong").await.unwrap();
    }
    let res = attempt("192.168.1.8", "secret-pw").await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(res.headers().contains_key("retry-after"));
    let page = body_text(res).await;
    assert!(page.contains("请 10 分钟后再试"), "says how long to wait");
    let res = attempt("192.168.1.9", "secret-pw").await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::SEE_OTHER,
        "others can still log in"
    );

    // Behind Cloudflare Tunnel everybody connects from the same address.
    let visit = |n: usize, given: &str| send("172.17.0.1", Some(format!("203.0.113.{n}")), given);
    for _ in 0..10 {
        let _ = visit(1, "wrong").await.unwrap();
    }
    let res = visit(1, "secret-pw").await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let res = visit(2, "secret-pw").await.unwrap();
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    // Someone who can reach the port could make up a new visitor for every guess.
    for n in 3..93 {
        let _ = visit(n, "wrong").await.unwrap();
    }
    let res = visit(93, "wrong").await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn session_writes_require_origin_and_x_dash() {
    let root = temp_root("writes");
    let state = state("", Arc::new(EchoWorkspace), &root);
    let app = router(state.clone());

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/login/native",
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
            "/api/login/native",
            &[("origin", "http://127.0.0.1:17861"), ("x-dash", "1")],
            "{}",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    // A second request while the first is still running is turned away.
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
    assert_eq!(res.status(), StatusCode::CONFLICT);
    state.core.lock().unwrap().session.finish_visit();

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
    assert_eq!(body["session"]["unbound"], true);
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
async fn pages_are_sent_once_and_data_is_never_kept() {
    let root = temp_root("delivery");
    std::fs::create_dir_all(root.join("web/react")).unwrap();
    let code = "console.log('NIO Mate');\n".repeat(200);
    for name in ["app.js", "react/chunk-SX2TO4XE.js"] {
        std::fs::write(root.join("web").join(name), &code).unwrap();
    }
    struct Trips;
    impl WorkspaceHandler for Trips {
        fn serve(
            &self,
            _request: WorkspaceRequest,
        ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
            let drives = vec!["示例路线"; 500];
            Box::pin(async move { WorkspaceResponse::json(200, json!({ "drives": drives })) })
        }
    }
    let state = state("secret", Arc::new(Trips), &root);
    let token = format!("dash_auth={}", nio_auth::dash_auth_token("secret"));
    let get = |path: &'static str, more: &[(&str, &str)]| {
        let mut headers = vec![("accept-encoding", "gzip, br"), ("x-desktop", "1")];
        headers.extend_from_slice(more);
        let mut request = req("GET", path, &headers, "");
        let host = "nas.example:17861".parse().unwrap();
        request.headers_mut().insert(header::HOST, host);
        let app = router(state.clone());
        async move {
            let response = app.oneshot(request).await.unwrap();
            let (parts, body) = response.into_parts();
            let text = |name| {
                let value = parts.headers.get(name).map(|v| v.to_str().unwrap());
                value.unwrap_or("").to_string()
            };
            (
                parts.status.as_u16(),
                text(header::CACHE_CONTROL),
                text(header::CONTENT_ENCODING),
                text(header::ETAG),
                body.collect().await.unwrap().to_bytes(),
            )
        }
    };

    let (status, cache, coding, tag, body) = get("/app.js", &[("cookie", &token)]).await;
    assert_eq!((status, coding.as_str()), (200, "gzip"));
    assert_eq!(cache, "private, no-cache");
    let mut plain = String::new();
    let mut reader = flate2::read::GzDecoder::new(body.as_ref());
    std::io::Read::read_to_string(&mut reader, &mut plain).unwrap();
    assert_eq!(plain, code);

    let known = [("cookie", token.as_str()), ("if-none-match", tag.as_str())];
    let (status, .., body) = get("/app.js", &known).await;
    assert_eq!((status, body.len()), (304, 0));
    std::fs::write(root.join("web/app.js"), "console.log(2)").unwrap();
    assert_eq!(get("/app.js", &known).await.0, 200, "a new version");
    let (status, cache, .., tag, _) = get("/app.js", &known[1..]).await;
    assert_eq!((status, cache.as_str()), (200, "no-store"));
    assert_eq!(tag, "", "without the password it is the login page");

    let (_, cache, ..) = get("/react/chunk-SX2TO4XE.js", &known[..1]).await;
    assert!(cache.contains("immutable"));
    let (status, cache, coding, tag, _) = get("/api/drives", &known[..1]).await;
    assert_eq!((status, coding.as_str()), (200, "gzip"));
    assert_eq!((cache.as_str(), tag.as_str()), ("no-store", ""));
    let (.., coding, _, _) = get("/health", &[]).await;
    assert_eq!(coding, "");
}

#[tokio::test]
async fn only_a_backup_may_be_large_and_too_much_is_told() {
    let root = temp_root("large");
    let app = router(state("", Arc::new(EchoWorkspace), &root));
    let key = nio_api::SessionCore::memory(Some(account())).public_state(None);
    let key = key["session"]["workspaceKey"].as_str().unwrap().to_string();
    let origin = ("origin", "http://127.0.0.1:17861");
    let headers = [origin, ("x-vehicle", key.as_str())];
    let large = " ".repeat(65 * 1024 * 1024);
    for (path, status) in [("/api/backup", 200), ("/api/drive-rules", 413)] {
        let response = app
            .clone()
            .oneshot(req("POST", path, &headers, &large))
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), status, "{path}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
