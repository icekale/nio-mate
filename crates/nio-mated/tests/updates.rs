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

const COPIES: &str = "https://niomate.net/download";

/// Nothing listens there.
const NOWHERE: &str = "http://127.0.0.1:1";

fn github(version: &str) -> String {
    format!("https://github.com/icekale/nio-mate/releases/download/v{version}")
}

fn release(version: &str) -> Value {
    release_at(version, &github(version))
}

fn release_at(version: &str, place: &str) -> Value {
    let asset = |file: String| json!({"name": file, "browser_download_url": format!("{place}/{file}"), "digest": "sha256:ab12"});
    let [ours, other] = CHIPS.map(|chip| asset(format!("NIO-Mate-{version}-{chip}.dmg")));
    let phone = asset(format!("NIO-Mate-{version}-android.apk"));
    json!({
        "tag_name": format!("v{version}"), "published_at": "2026-12-28T00:00:00Z", "body": "## 更新内容",
        "assets": [{"name": "SHA256SUMS.txt", "browser_download_url": "x"}, other, ours, phone],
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
    updates::check(&root, [NOWHERE, &same], false)
        .await
        .unwrap();
    updates::tell(&root, &options, NOON);
    assert!(updates::status(&root)["latest"].is_null());
    assert!(told().is_empty());

    let newer = serve(release("99.10.0")).await;
    updates::check(&root, [NOWHERE, &newer], false)
        .await
        .unwrap();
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
    updates::check(&root, [NOWHERE, &next], true).await.unwrap();
    updates::tell(&root, &options, NOON);
    assert_eq!(told().len(), 1);

    // An answer that makes no sense keeps the last one.
    let broken = serve(json!({"message": "rate limit"})).await;
    assert!(updates::check(&root, [NOWHERE, &broken], true)
        .await
        .is_err());
    assert_eq!(updates::status(&root)["latest"]["version"], "99.11.0");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_newer_answer_counts_and_the_copy_when_both_agree() {
    let root = std::env::temp_dir().join(format!("nio-updates-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    let old = serve(release_at("99.9.0", COPIES)).await;
    let copy = serve(release_at("99.10.0", COPIES)).await;
    let original = serve(release("99.10.0")).await;
    let look = async |sources: [&str; 2]| {
        updates::check(&root, sources, true).await.unwrap();
        let status = updates::status(&root);
        let download = status["latest"]["download"].as_str().unwrap().to_string();
        assert_eq!(status["latest"]["version"], status["android"]["version"]);
        assert_eq!(status["android"]["sha256"], "ab12");
        (download, status["android"]["urls"].clone())
    };
    let apk = "NIO-Mate-99.10.0-android.apk";
    let from_github = format!("{}/{apk}", github("99.10.0"));

    let (download, urls) = look([&copy, &original]).await;
    assert!(download.starts_with(COPIES), "{download}");
    assert_eq!(urls, json!([format!("{COPIES}/{apk}"), from_github]));
    // The homepage was not published after the release.
    let (download, urls) = look([&old, &original]).await;
    assert!(download.starts_with(&github("99.10.0")), "{download}");
    assert_eq!(urls, json!([from_github]));
    // One of the two cannot be reached.
    assert!(look([&copy, NOWHERE]).await.0.starts_with(COPIES));
    assert!(look([NOWHERE, &original]).await.0.contains("github.com"));
    assert!(updates::check(&root, [NOWHERE, NOWHERE], true)
        .await
        .is_err());

    // The server is up to date and the phone may not be.
    let same = serve(release_at(env!("CARGO_PKG_VERSION"), COPIES)).await;
    updates::check(&root, [&same, NOWHERE], true).await.unwrap();
    let status = updates::status(&root);
    assert!(status["latest"].is_null());
    assert_eq!(status["android"]["version"], env!("CARGO_PKG_VERSION"));

    // Packages from anywhere else are not passed on.
    let other = serve(release_at("99.12.0", "https://example.com/download")).await;
    updates::check(&root, [&other, NOWHERE], true)
        .await
        .unwrap();
    let status = updates::status(&root);
    assert!(status["latest"]["download"].is_null() && status["android"].is_null());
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
