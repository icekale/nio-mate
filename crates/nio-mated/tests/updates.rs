//! New releases are found, told once and never forwarded to a connected server.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_mated::vehicle_alerts::DispatchOptions;
use nio_mated::{updates, DaemonConfig};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const NIGHT: i64 = 1_800_028_800_000; // 00:00 in China
const NOON: i64 = NIGHT + 12 * 60 * 60 * 1000;

async fn serve(release: Value) -> String {
    let app = axum::Router::new().fallback(move || {
        let release = release.to_string();
        async move { release }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// The package for the chip this runs on, and the one that must not be offered.
const CHIPS: [&str; 2] = if cfg!(target_arch = "aarch64") {
    ["arm64", "intel"]
} else {
    ["intel", "arm64"]
};

fn release(version: &str) -> Value {
    let [ours, other] = CHIPS.map(|chip| {
        let file = format!("NIO-Mate-{version}-{chip}.dmg");
        let url =
            format!("https://github.com/icekale/nio-mate/releases/download/v{version}/{file}");
        json!({"name": file, "browser_download_url": url})
    });
    json!({
        "tag_name": format!("v{version}"), "published_at": "2026-12-28T00:00:00Z", "body": "## 更新内容",
        "assets": [{"name": "SHA256SUMS.txt", "browser_download_url": "x"}, other, ours],
    })
}

#[tokio::test]
async fn a_new_release_is_told_once_and_outside_the_quiet_hours() {
    let root = std::env::temp_dir().join(format!("nio-updates-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    let queue = root.join("queue.json");
    let mut options = DispatchOptions::from_lookup(|key| {
        (key == "NIO_ALERT_QUIET").then(|| "23:00-07:00".to_string())
    });
    options.desktop_notify_file = Some(queue.clone());
    let told = || {
        let text = std::fs::read_to_string(&queue).unwrap_or("[]".into());
        serde_json::from_str::<Vec<Value>>(&text).unwrap()
    };

    let same = serve(release(env!("CARGO_PKG_VERSION"))).await;
    updates::check(&root, &same, false).await.unwrap();
    updates::tell(&root, &options, NOON);
    assert!(updates::status(&root)["latest"].is_null());
    assert!(told().is_empty());

    let newer = serve(release("99.10.0")).await;
    updates::check(&root, &newer, false).await.unwrap();
    let latest = updates::status(&root)["latest"].clone();
    assert_eq!(latest["version"], "99.10.0");
    let package = format!("-{}.dmg", CHIPS[0]);
    assert!(latest["download"].as_str().unwrap().ends_with(&package));
    updates::tell(&root, &options, NIGHT);
    assert!(told().is_empty(), "quiet hours");
    updates::tell(&root, &options, NOON);
    updates::tell(&root, &options, NOON);
    assert_eq!(told().len(), 1);
    assert!(told()[0]["title"].as_str().unwrap().contains("v99.10.0"));

    // Already seen on the page, so there is nothing left to tell.
    let next = serve(release("99.11.0")).await;
    updates::check(&root, &next, true).await.unwrap();
    updates::tell(&root, &options, NOON);
    assert_eq!(told().len(), 1);

    // An answer that makes no sense keeps the last one.
    let broken = serve(json!({"message": "rate limit"})).await;
    assert!(updates::check(&root, &broken, true).await.is_err());
    assert_eq!(updates::status(&root)["latest"]["version"], "99.11.0");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_connected_mac_app_answers_for_itself_without_a_login() {
    let root = std::env::temp_dir().join(format!("nio-updates-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("web")).unwrap();
    let mut config = DaemonConfig::from_env();
    config.data_dir = root.clone();
    config.keys_dir = root.clone();
    config.web_dir = root.join("web");
    let server = json!({"url": "http://127.0.0.1:1", "token": "t"});
    std::fs::write(root.join("server.json"), server.to_string()).unwrap();
    let client = nio_mated::client::Client::open(&root, 17861).unwrap();
    let app = Arc::clone(&client).wrap(nio_mated::build_router(&config).unwrap());
    let request = Request::get(nio_api::UPDATE_ROUTE).header("host", "127.0.0.1:17861");
    let response = app.oneshot(request.body(Body::empty()).unwrap()).await;
    let response = response.unwrap();
    assert_eq!(response.status(), 200);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["update"]["current"], env!("CARGO_PKG_VERSION"));
    std::fs::remove_dir_all(root).unwrap();
}
