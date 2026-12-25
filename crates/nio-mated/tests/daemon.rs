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

#[test]
fn persist_vehicle_writes_files_and_store_rows() {
    use nio_mated::persist::persist_vehicle;
    use nio_store::Store;
    use serde_json::json;

    let root = std::env::temp_dir().join(format!("nio-persist-{}", nio_auth::random_uuid()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let payload = json!({
        "result_code": "success",
        "data": {
            "vehicle_id": "vehicle-1",
            "status": {
                "vehicle_id": "vehicle-1",
                "soc_status": {"soc": 76.5, "remaining_range": 420.0, "remaining_actual_range": 380.0, "sample_time": 1700000000, "charge_state": 1, "charging_power": 7000},
                "position_status": {"latitude": 31.2304, "longitude": 121.4737, "sample_time": 1700000000},
                "exterior_status": {"mileage": 12345.0, "vehicle_state": 0},
                "hvac_status": {"temperature": 22.0, "outside_temperature": 18.0},
                "fota_status": {"current_version": "2.4.0"}
            }
        }
    });
    let result = persist_vehicle(
        &store,
        &data,
        "c6c289e49e9c05b214586038",
        "vehicle-1",
        &payload,
        "status",
        1_700_000_000_000,
    )
    .unwrap();
    assert_eq!(result.snapshot.soc, 76.5);
    assert_eq!(result.snapshot.ts, 1_700_000_000_000);
    assert_eq!(result.history.len(), 1);
    assert!(data.join("vehicle.json").exists());
    assert!(data.join("history.json").exists());
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(data.join("last-fetch.json")).unwrap())
            .unwrap();
    assert_eq!(meta["ok"], true);
    let drives = store
        .list_drives("c6c289e49e9c05b214586038", "vehicle-1", None)
        .unwrap();
    assert!(drives.is_empty());
    let snapshots = store
        .analytics_summary("c6c289e49e9c05b214586038")
        .unwrap()
        .snapshots;
    assert_eq!(snapshots, 1);

    // Duplicate sample is deduplicated in history and re-persisted safely.
    let again = persist_vehicle(
        &store,
        &data,
        "c6c289e49e9c05b214586038",
        "vehicle-1",
        &payload,
        "status",
        1_700_000_000_000,
    )
    .unwrap();
    assert_eq!(again.history.len(), 1);

    // Mismatched vehicle and invalid SOC are rejected.
    let mut wrong = payload.clone();
    wrong["data"]["vehicle_id"] = json!("vehicle-2");
    wrong["data"]["status"]["vehicle_id"] = json!("vehicle-2");
    assert!(persist_vehicle(
        &store,
        &data,
        "c6c289e49e9c05b214586038",
        "vehicle-1",
        &wrong,
        "status",
        1_700_000_000_000
    )
    .is_err());
    let mut bad_soc = payload.clone();
    bad_soc["data"]["status"]["soc_status"]["soc"] = json!(120);
    assert!(persist_vehicle(
        &store,
        &data,
        "c6c289e49e9c05b214586038",
        "vehicle-1",
        &bad_soc,
        "status",
        1_700_000_000_000
    )
    .is_err());
    std::fs::remove_dir_all(root).unwrap();
}
