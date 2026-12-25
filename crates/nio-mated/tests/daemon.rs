use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_mated::{build_router, DaemonConfig};
use serde_json::Value;
use std::path::PathBuf;
use tower::ServiceExt;

#[test]
fn daemon_builds_router_and_serves_health_and_session() {
    let root = std::env::temp_dir().join(format!("nio-mated-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("keys")).unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web/index.html"), "<html>daemon</html>").unwrap();
    let config = DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
    };
    let app = build_router(&config).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .header("host", "127.0.0.1:17861")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/session")
                    .header("host", "127.0.0.1:17861")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["phase"], "idle");
        assert!(body["session"].is_null());
    });
    assert!(root.join("keys/session.key").exists());
    assert!(root.join("data/data/nio-mate.db").exists());
    let _ = PathBuf::from(&root);
    std::fs::remove_dir_all(root).unwrap();
}
