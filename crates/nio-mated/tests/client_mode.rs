//! The Mac app as a client: it shows another NIO Mate's data under its own address.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_mated::client::{find_servers, neighbours, Client, ROUTE};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tower::ServiceExt;

const HERE: &str = "127.0.0.1:17861";

fn installation(root: &Path, password: &str, signed_in: bool) -> Arc<nio_api::AppState> {
    let vectors = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/session/vectors.json"
    );
    let vectors: Value = serde_json::from_slice(&std::fs::read(vectors).unwrap()).unwrap();
    let account = serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    std::fs::create_dir_all(root).unwrap();
    nio_api::build_state(
        nio_api::SessionCore::memory(signed_in.then_some(account)),
        password,
        Arc::new(nio_api::NoWorkspace),
        root,
        root,
    )
}

#[tokio::test]
async fn a_connected_app_shows_the_server_until_it_is_disconnected() {
    let root = std::env::temp_dir().join(format!("nio-client-{}", nio_auth::random_uuid()));
    let server = installation(&root.join("server"), "secret", true);
    let notices =
        json!([{"id": 1, "title": "ET7 · 充电完成", "body": "", "tag": "vehicle", "at": 1}]);
    let queue = root.join("server").join(nio_api::NOTICES_FILE);
    std::fs::write(queue, notices.to_string()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let served = nio_api::router(server).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, served).await });

    let own = nio_api::router(installation(&root.join("mac"), "", false));
    let client = Client::open(&root.join("mac"), 17861).unwrap();
    let app = client.wrap(own);
    let send = |method: &'static str, path: &'static str, origin: &'static str, body: Value| {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HERE)
            .header("origin", format!("http://{origin}"))
            .header("content-type", "application/json")
            .header("x-dash", "1");
        let request = request.body(Body::from(body.to_string())).unwrap();
        let app = app.clone();
        async move {
            let response = app.oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            (status, body)
        }
    };
    let connect = |password: &str| json!({"url": address, "password": password});

    let (status, body) = send("PUT", ROUTE, HERE, connect("wrong")).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (400, Some("访问密码不正确"))
    );
    assert!(!client.active());
    assert_eq!(
        send("PUT", ROUTE, "evil.example", connect("secret"))
            .await
            .0,
        403
    );
    assert_eq!(send("PUT", ROUTE, HERE, connect("secret")).await.0, 200);

    let session = send("GET", "/api/session", HERE, Value::Null).await.1;
    assert_eq!(session["session"]["vehicles"][0]["id"], "vehicle-1");
    let alerts = send("GET", "/api/notifications", HERE, Value::Null).await.1;
    assert_eq!(alerts["items"], notices);
    assert_eq!(
        send("POST", "/api/logout", "evil.example", Value::Null)
            .await
            .0,
        403
    );
    assert_eq!(send("POST", "/api/logout", HERE, Value::Null).await.0, 202);

    // A new password signs out the other devices, not the one it was changed on.
    let change = json!({"name": "me", "current": "secret", "password": "a new secret"});
    assert_eq!(send("PUT", "/api/owner", HERE, change).await.0, 200);
    let session = send("GET", "/api/session", HERE, Value::Null).await;
    assert_eq!(session.0, 200, "{}", session.1);

    // The connection survives a restart; only the token is kept, not the password.
    let saved = std::fs::read_to_string(root.join("mac/server.json")).unwrap();
    assert!(!saved.contains("secret"));
    assert!(saved.contains("\"car\""), "this Mac keeps its own car");
    assert!(Client::open(&root.join("mac"), 17861).unwrap().active());

    assert_eq!(send("DELETE", ROUTE, HERE, Value::Null).await.0, 200);
    let session = send("GET", "/api/session", HERE, Value::Null).await.1;
    assert!(session["session"].is_null(), "back to the Mac's own login");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn finds_the_servers_on_the_home_network() {
    let around = |address: &str, prefix| neighbours(address.parse().unwrap(), prefix);
    let home = around("192.168.1.60", 24);
    assert_eq!(
        (home.len(), home[27].to_string().as_str()),
        (254, "192.168.1.28")
    );
    assert_eq!(
        around("10.8.3.4", 8).len(),
        254,
        "not a whole company network"
    );
    assert_eq!(around("100.64.0.7", 32).len(), 0, "a VPN has no neighbours");

    let root = std::env::temp_dir().join(format!("nio-nearby-{}", nio_auth::random_uuid()));
    let server = nio_api::router(installation(&root.join("server"), "secret", false));
    let served = server.into_make_service_with_connect_info::<SocketAddr>();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, served).await });
    let other = axum::Router::new().fallback(|| async { "another device" });
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other_port = elsewhere.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(elsewhere, other).await });

    let http = reqwest::Client::new();
    let here = vec!["127.0.0.1".parse().unwrap()];
    assert_eq!(
        find_servers(&http, here.clone(), port).await,
        [format!("http://127.0.0.1:{port}")]
    );
    assert!(find_servers(&http, here, other_port).await.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}
