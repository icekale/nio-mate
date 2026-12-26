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
        sidecar: nio_mated::sidecar::SidecarRunner::from_env(),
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

#[test]
fn login_action_runs_sidecar_and_persists_session() {
    use std::os::unix::fs::PermissionsExt;
    // A finished login fetches the vehicle list over HTTPS. Point HTTPS at a closed local port
    // so the test never contacts the real gateway and does not depend on network latency.
    std::env::set_var("HTTPS_PROXY", "http://localhost:1");
    let root = std::env::temp_dir().join(format!("nio-login-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("keys")).unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web/index.html"), "ok").unwrap();
    let bridge = root.join("fake-bridge.sh");
    std::fs::write(
        &bridge,
        "#!/bin/sh\nread line\nprintf '%s\\n' '{\"type\":\"done\",\"result\":{\"login\":{\"token\":\"token-1234567890123456\",\"expiresAt\":null,\"userId\":\"user-1\"},\"state\":{\"cookies\":[],\"origins\":[]}}}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&bridge, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut sidecar = nio_mated::sidecar::SidecarRunner::from_env();
    sidecar.program = "/bin/sh".into();
    sidecar.bridge_script = bridge;
    sidecar.browser_script = PathBuf::from("unused");
    let config = DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
        sidecar,
    };
    let app = build_router(&config).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/login")
                    .header("host", "127.0.0.1:17861")
                    .header("origin", "http://127.0.0.1:17861")
                    .header("x-dash", "1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        assert!(res.headers().contains_key("set-cookie"));
        let mut body = Value::Null;
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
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
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            body = serde_json::from_slice(&bytes).unwrap();
            if body["phase"] == "idle" && !body["session"].is_null() {
                break;
            }
        }
        assert_eq!(body["phase"], "idle");
        assert_eq!(body["session"]["result"], "initial");
        assert_eq!(
            body["session"]["workspaceKey"],
            nio_auth::vehicle_key(&nio_auth::derive_profile("user-1"), "account")
        );
        assert!(!body.to_string().contains("token-1234567890123456"));
    });
    // Session is persisted encrypted and reloadable.
    let reloaded = nio_auth::DockerAccountStore::open(
        root.join("data/session.enc"),
        root.join("keys/session.key"),
    )
    .unwrap()
    .read()
    .unwrap()
    .unwrap();
    assert_eq!(reloaded.login.user_id, "user-1");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn poll_vehicle_renews_and_persists_with_mock_transport() {
    use nio_fetch::{HttpRequest, HttpResponse, Renewer, Transport};
    use std::sync::Mutex;

    struct MockTransport {
        responses: Mutex<Vec<HttpResponse>>,
        requests: Mutex<Vec<HttpRequest>>,
    }
    impl Transport for MockTransport {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.requests.lock().unwrap().push(request);
            Ok(self.responses.lock().unwrap().remove(0))
        }
    }
    struct Renewer1(Option<nio_auth::WebLogin>);
    impl Renewer for Renewer1 {
        async fn renew(&mut self, _prior: &nio_auth::SavedLogin) -> Option<nio_auth::WebLogin> {
            self.0.clone()
        }
    }

    let root = std::env::temp_dir().join(format!("nio-poll-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    let vectors: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/session/vectors.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let account: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    let config = DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: account.login.profile.clone(),
        vehicle_id: "vehicle-1".into(),
        sidecar: nio_mated::sidecar::SidecarRunner::from_env(),
    };
    let outcome_vehicle = account.login.vehicle_id.clone();
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        std::sync::Arc::new(nio_api::NoWorkspace),
        root.join("web"),
        root.join("data/data"),
    );
    let payload = serde_json::json!({
        "result_code": "success",
        "data": {
            "vehicle_id": "vehicle-1",
            "status": {
                "vehicle_id": "vehicle-1",
                "soc_status": {"soc": 88.0, "remaining_range": 500.0, "remaining_actual_range": 450.0, "sample_time": 1700000100},
                "position_status": {"latitude": 31.2304, "longitude": 121.4737, "sample_time": 1700000100},
                "exterior_status": {"mileage": 20000.0, "vehicle_state": 0},
                "hvac_status": {"temperature": 21.0, "outside_temperature": 17.0}
            }
        }
    });
    let transport = MockTransport {
        responses: Mutex::new(vec![
            HttpResponse {
                status: 401,
                body: serde_json::to_vec(&serde_json::json!({"result_code": "token_expired"}))
                    .unwrap(),
            },
            HttpResponse {
                status: 200,
                body: serde_json::to_vec(&payload).unwrap(),
            },
        ]),
        requests: Mutex::new(vec![]),
    };
    let mut renewer = Renewer1(Some(nio_auth::WebLogin {
        token: "renewed-token-123456".into(),
        expires_at: None,
        user_id: "user-1".into(),
        partition: None,
    }));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let outcome = rt
        .block_on(nio_mated::fetch::poll_vehicle(
            &config,
            &state,
            &transport,
            &mut renewer,
        ))
        .unwrap();
    assert!(outcome.renewed);
    assert_eq!(outcome.source, "status");
    assert_eq!(outcome.snapshot.soc, 88.0);
    assert_eq!(transport.requests.lock().unwrap().len(), 2);
    assert_eq!(
        state
            .core
            .lock()
            .unwrap()
            .session
            .account()
            .unwrap()
            .login
            .token,
        "renewed-token-123456"
    );
    let log_dir = nio_mated::vehicle_extra::resolve_extra_data_dir(
        &root.join("data/data"),
        &config.profile,
        outcome_vehicle.as_deref(),
    );
    let logs = nio_mated::fetch_log::read_logs(&log_dir);
    let entry = logs.last().unwrap();
    assert_eq!(entry["slot"], "vehicle");
    assert_eq!(entry["level"], "success");
    assert_eq!(
        entry["message"],
        "采样 2023-11-15 06:15:00 · 电量 88% · 标准续航 500km · 实际 450km · 里程 20,000km"
    );
    assert_eq!(entry["detail"]["sampleTime"], "2023-11-14T22:15:00Z");
    assert!(log_dir.join("vehicle.json").exists());
    assert!(log_dir.join("history.json").exists());
    assert!(!root.join("data/data/vehicle.json").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn daemon_workspace_serves_config_layout_trigger_and_fetch_log() {
    use nio_api::{WorkspaceHandler, WorkspaceRequest};
    use nio_mated::workspace::DaemonWorkspace;
    use nio_store::Store;
    use std::sync::Arc;

    let root = std::env::temp_dir().join(format!("nio-ws-{}", nio_auth::random_uuid()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let store = Store::open_file(&data.join("nio-mate.db")).unwrap();
    let env_file = root.join("profiles/p/config.env");
    std::fs::create_dir_all(env_file.parent().unwrap()).unwrap();
    std::fs::write(
        &env_file,
        "NIO_VEHICLE_ACCESS_TOKEN=secret-token\nNIO_VEHICLE_POLL_DAY_SEC=600\nNIO_CHANGE_ACCESS_TOKEN=change-secret\n",
    )
    .unwrap();
    let ws = DaemonWorkspace::new(
        Arc::new(nio_api::StoreWorkspace::new(store, "p", "v")),
        env_file.clone(),
        root.join("card-layout.json"),
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let req = |method: &str, path: &str, query: &str, body: &str| WorkspaceRequest {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            headers: vec![],
            body: body.as_bytes().to_vec(),
            scope: None,
        };
        let res = ws.serve(req("GET", "/api/config", "", "")).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["vehicle"]["NIO_VEHICLE_ACCESS_TOKEN"], "••••••••");
        assert_eq!(body["vehicle"]["NIO_VEHICLE_POLL_DAY_SEC"], "600");
        assert!(!String::from_utf8_lossy(&res.body).contains("secret-token"));

        let res = ws
            .serve(req(
                "PUT",
                "/api/config/vehicle",
                "",
                r#"{"NIO_VEHICLE_POLL_DAY_SEC":"900","NIO_VEHICLE_ACCESS_TOKEN":"••••••••"}"#,
            ))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(
            body["updated"],
            serde_json::json!(["NIO_VEHICLE_POLL_DAY_SEC"])
        );
        let text = std::fs::read_to_string(&env_file).unwrap();
        assert!(text.contains("NIO_VEHICLE_POLL_DAY_SEC=900"));
        assert!(text.contains("NIO_VEHICLE_ACCESS_TOKEN=secret-token"));

        let res = ws
            .serve(req("PUT", "/api/card-layout", "", r#"{"cards":["a"]}"#))
            .await;
        assert_eq!(res.status, 200);
        let res = ws.serve(req("GET", "/api/card-layout", "", "")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&res.body).unwrap()["cards"][0],
            "a"
        );

        let res = ws.serve(req("POST", "/trigger/vehicle", "", "")).await;
        assert_eq!(res.status, 200);
        assert_eq!(
            serde_json::from_slice::<Value>(&res.body).unwrap()["target"],
            "vehicle"
        );
        let res = ws.serve(req("GET", "/api/fetch-log", "", "")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&res.body).unwrap()["running"]["vehicle"],
            true
        );

        let res = ws
            .serve(req("GET", "/api/geocode/reverse", "lat=x&lng=1", ""))
            .await;
        assert_eq!(res.status, 400);
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn daemon_workspace_proxies_sidecar_routes_same_origin() {
    use nio_api::{WorkspaceHandler, WorkspaceRequest};
    use nio_mated::workspace::DaemonWorkspace;
    use nio_store::Store;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let n = socket.read(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf[..n]).to_string();
        assert!(text.starts_with("GET /api/card-layout?x=1 "));
        let body = "{\"ok\":true}";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });

    let root = std::env::temp_dir().join(format!("nio-proxy-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let mut ws = DaemonWorkspace::new(
        Arc::new(nio_api::StoreWorkspace::new(store, "p", "v")),
        root.join("config.env"),
        root.join("layout.json"),
    );
    ws.sidecar_url = Some(format!("http://127.0.0.1:{port}"));
    let res = ws
        .serve(WorkspaceRequest {
            method: "GET".into(),
            path: "/api/card-layout".into(),
            query: "x=1".into(),
            headers: vec![("x-vehicle".into(), "k".into())],
            body: vec![],
            scope: None,
        })
        .await;
    assert_eq!(res.status, 200);
    let body: Value = serde_json::from_slice(&res.body).unwrap();
    assert_eq!(body["ok"], true);
    server.await.unwrap();

    // Stock-watch is served by Rust directly even while a sidecar is configured.
    let res = ws
        .serve(WorkspaceRequest {
            method: "GET".into(),
            path: "/api/stock-watch".into(),
            query: "".into(),
            headers: vec![],
            body: vec![],
            scope: None,
        })
        .await;
    assert_eq!(res.status, 200);
    let body: Value = serde_json::from_slice(&res.body).unwrap();
    assert!(body["items"].is_array());
    assert!(body.get("ok").is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn daemon_workspace_serves_backup_storage_files_and_tray() {
    use nio_api::{WorkspaceHandler, WorkspaceRequest};
    use nio_mated::workspace::DaemonWorkspace;
    use nio_store::Store;
    use std::sync::Arc;

    let root = std::env::temp_dir().join(format!("nio-backup-{}", nio_auth::random_uuid()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("vehicle.json"),
        r#"{"data":{"status":{"soc_status":{"soc":77.5},"exterior_status":{"mileage":1000}}}}"#,
    )
    .unwrap();
    std::fs::write(
        data.join("last-fetch.json"),
        r#"{"ok":true,"at":1700000000000}"#,
    )
    .unwrap();
    let store = Store::open_file(&data.join("nio-mate.db")).unwrap();
    let ws = DaemonWorkspace::new(
        Arc::new(nio_api::StoreWorkspace::new(store, "p", "v")),
        root.join("profiles/p/config.env"),
        root.join("card-layout.json"),
    );
    let req = |method: &str, path: &str, body: &str| WorkspaceRequest {
        method: method.into(),
        path: path.into(),
        query: "".into(),
        headers: vec![],
        body: body.as_bytes().to_vec(),
        scope: None,
    };
    let res = ws.serve(req("GET", "/api/backup", "")).await;
    assert_eq!(res.status, 200);
    let bundle: Value = serde_json::from_slice(&res.body).unwrap();
    assert_eq!(bundle["format"], "nio-mate-backup");
    assert_eq!(bundle["version"], 1);
    assert!(bundle["files"]["vehicle.json"].is_object());

    std::fs::remove_file(data.join("vehicle.json")).unwrap();
    let res = ws
        .serve(req("POST", "/api/backup", &bundle.to_string()))
        .await;
    assert_eq!(res.status, 200);
    let body: Value = serde_json::from_slice(&res.body).unwrap();
    assert!(body["imported"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "vehicle.json"));
    assert!(data.join("vehicle.json").exists());

    let res = ws.serve(req("GET", "/api/storage-files", "")).await;
    assert_eq!(res.status, 200);
    let body: Value = serde_json::from_slice(&res.body).unwrap();
    assert!(body["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["id"] == "vehicle.json" && f["exists"] == true));

    let res = ws.serve(req("GET", "/api/tray", "")).await;
    assert_eq!(res.status, 200);
    let body: Value = serde_json::from_slice(&res.body).unwrap();
    assert_eq!(body["vehicle"]["soc"], 77.5);
    assert_eq!(body["vehicle"]["ok"], true);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn protocol_login_runs_helper_and_parses_result() {
    let dir = std::env::temp_dir().join(format!("nio-protocol-login-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("login.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ncat >/dev/null\nprintf '{\"ok\":true,\"result\":{\"token\":\"tok-1234567890123456\",\"expiresAt\":1700000000000,\"userId\":\"u1\",\"tokenType\":\"Bearer\"}}\\n'\n",
    )
    .unwrap();
    let mut runner = nio_mated::sidecar::SidecarRunner::from_env();
    runner.program = "/bin/sh".into();
    runner.login_script = script;
    let result = runner
        .protocol_login(&serde_json::json!({"action": "login"}))
        .unwrap();
    assert_eq!(result["token"], "tok-1234567890123456");
    assert_eq!(result["userId"], "u1");
    std::fs::remove_dir_all(dir).unwrap();
}
