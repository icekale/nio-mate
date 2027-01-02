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
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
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

/// Answers every request like NIO's gateway answers a successful login.
fn login_gateway() -> String {
    let listener = std::net::TcpListener::bind("localhost:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 8192]);
            let body = r#"{"result_code":"success","data":{"login_info":{"token":"token-1234567890123456","account_id":"user-1"}}}"#;
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length:";
            let _ = write!(stream, "{head} {}\r\n\r\n{body}", body.len());
        }
    });
    format!("http://{address}/1100518")
}

#[test]
fn a_phone_login_is_saved_encrypted() {
    let gateway = login_gateway();
    // A finished login fetches the vehicle list over HTTPS. Point HTTPS at a closed local port
    // so the test never contacts the real gateway and does not depend on network latency.
    std::env::set_var("HTTPS_PROXY", "http://localhost:1");
    let root = std::env::temp_dir().join(format!("nio-login-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("keys")).unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web/index.html"), "ok").unwrap();
    let config = DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: gateway,
    };
    let app = build_router(&config).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/login/native")
                    .header("host", "127.0.0.1:17861")
                    .header("origin", "http://127.0.0.1:17861")
                    .header("x-dash", "1")
                    .body(Body::from(
                        r#"{"mode":"sms","mobile":"13800000000","code":"123456"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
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
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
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
            // The warnings are refused, which ends neither the poll nor the login.
            HttpResponse {
                status: 401,
                body: serde_json::to_vec(&serde_json::json!({"result_code": "auth_failed"}))
                    .unwrap(),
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
    assert_eq!(transport.requests.lock().unwrap().len(), 3);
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
    assert_eq!(bundle["version"], 2);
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

#[tokio::test]
async fn a_second_login_is_added_and_starts_without_automatic_check_ins() {
    use serde_json::json;
    let gateway = login_gateway();
    std::env::set_var("HTTPS_PROXY", "http://localhost:1");
    let root = std::env::temp_dir().join(format!("nio-second-{}", nio_auth::random_uuid()));
    for dir in ["data", "keys", "web"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let mut first: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    // The gateway signs in "user-1".
    first.login.user_id = "user-0".into();
    first.login.profile = nio_auth::derive_profile("user-0");
    let config = DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: gateway,
    };
    let shared = root.join("data/profiles").join(&first.login.profile);
    std::fs::create_dir_all(&shared).unwrap();
    let settings = "NIO_CHECKIN_AUTO=1\nNIO_VEHICLE_POLL_DAY_SEC=1234\n";
    std::fs::write(shared.join("config.env"), settings).unwrap();
    let store = nio_auth::DockerAccountStore::open(
        root.join("data/session.enc"),
        root.join("keys/session.key"),
    )
    .unwrap();
    store.write(Some(&first)).unwrap();
    let app = build_router(&config).unwrap();
    let call = |method: &str, path: &str, headers: Vec<(&str, String)>, body: &str| {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("x-dash", "1");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let app = app.clone();
        async move {
            let bytes = app.oneshot(request).await.unwrap().into_body();
            let bytes = bytes.collect().await.unwrap().to_bytes();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };
    let input = json!({"mode": "sms", "mobile": "13800000000", "code": "123456"});
    // The answer once the login is through; `account` is the one to sign in again.
    let sign_in = |account: Option<&Value>| {
        let mut input = input.clone();
        if let Some(account) = account {
            input["account"] = account.clone();
        }
        let call = &call;
        async move {
            call("POST", "/api/login/native", vec![], &input.to_string()).await;
            let mut body = Value::Null;
            for _ in 0..100 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                body = call("GET", "/api/session", vec![], "").await;
                if body["phase"] == "idle" {
                    break;
                }
            }
            body
        }
    };
    // Signing in again with somebody else's number adds nothing.
    let before = call("GET", "/api/session", vec![], "").await["accounts"].clone();
    let body = sign_in(Some(&before[0]["key"])).await;
    assert_eq!(body["accounts"], before);
    assert!(body["notice"].as_str().unwrap().contains("不是「蔚来」"));

    let body = sign_in(None).await;
    let accounts = body["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2, "the first login is still there");
    let page = body["session"]["workspaceKey"]
        .as_str()
        .unwrap()
        .to_string();

    // Everything but the switches of an account is shared.
    let config_of = |i: usize| {
        let key = accounts[i]["key"].as_str().unwrap().to_string();
        vec![("x-vehicle", page.clone()), ("x-account", key)]
    };
    let shown = |body: &Value| {
        let vehicle = &body["vehicle"];
        ["NIO_CHECKIN_AUTO", "NIO_VEHICLE_POLL_DAY_SEC"].map(|key| vehicle[key].clone())
    };
    let first = call("GET", "/api/config", config_of(0), "").await;
    assert_eq!(shown(&first), [json!("1"), json!("1234")]);
    let second = call("GET", "/api/config", config_of(1), "").await;
    assert_eq!(shown(&second), [json!(""), json!("1234")]);
    let change = r#"{"NIO_CHECKIN_AUTO":"1","NIO_VEHICLE_POLL_DAY_SEC":"600"}"#;
    call("PUT", "/api/config/vehicle", config_of(1), change).await;
    call(
        "PUT",
        "/api/config/vehicle",
        config_of(0),
        r#"{"NIO_CHECKIN_AUTO":"0"}"#,
    )
    .await;
    let first = call("GET", "/api/config", config_of(0), "").await;
    assert_eq!(shown(&first), [json!("0"), json!("600")]);
    let second = call("GET", "/api/config", config_of(1), "").await;
    assert_eq!(shown(&second), [json!("1"), json!("600")]);

    // Unbound and signed in again it is the same account, and its records go on.
    let body = call("POST", "/api/logout", config_of(1), "").await;
    assert_eq!(body["accounts"][1]["unbound"], true);
    let body = sign_in(Some(&accounts[1]["key"])).await;
    let again = body["accounts"].as_array().unwrap();
    assert_eq!((again.len(), &again[1]["unbound"]), (2, &json!(false)));
    assert_eq!(again[1]["key"], accounts[1]["key"]);
    let second = call("GET", "/api/config", config_of(1), "").await;
    assert_eq!(shown(&second), [json!("1"), json!("600")]);
    std::fs::remove_dir_all(root).unwrap();
}

/// The owner refreshes while the computer is offline. The network comes back and the car is read in
/// the background, so the line on top of every page has to go.
#[tokio::test]
async fn the_notice_of_a_failed_refresh_goes_away_with_the_next_reading() {
    use nio_fetch::{HttpRequest, HttpResponse, Transport};
    struct Online;
    impl Transport for Online {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let body = serde_json::json!({
                "result_code": "success",
                "data": {"vehicle_id": "vehicle-1", "status": {
                    "vehicle_id": "vehicle-1",
                    "soc_status": {"soc": 88.0, "remaining_range": 500.0, "remaining_actual_range": 450.0, "sample_time": 1700000100},
                    "position_status": {"latitude": 31.2304, "longitude": 121.4737, "sample_time": 1700000100},
                    "exterior_status": {"mileage": 20000.0, "vehicle_state": 0}
                }}
            });
            let warnings = request.url.path().ends_with("/alarm_for_app");
            Ok(HttpResponse {
                status: if warnings { 404 } else { 200 },
                body: serde_json::to_vec(&body).unwrap(),
            })
        }
    }

    std::env::set_var("HTTPS_PROXY", "http://localhost:1");
    let root = std::env::temp_dir().join(format!("nio-notice-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data/data")).unwrap();
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let account: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    let login = account.login.clone();
    let mut config = DaemonConfig::from_env();
    config.data_dir = root.join("data");
    config.keys_dir = root.join("keys");
    config.web_dir = root.join("web");
    config.profile = login.profile.clone();
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        std::sync::Arc::new(nio_api::NoWorkspace),
        root.join("web"),
        root.join("data/data"),
    );
    let notice = || state.core.lock().unwrap().session.notice.clone();
    let refresh = nio_api::SessionAction::Verify(Box::new(login));
    nio_mated::actions::execute_action(&state, refresh, &config).await;
    assert_eq!(
        notice(),
        "读取车辆列表失败：连不上 app.nio.com，请检查运行 NIO Mate 的设备能否上网"
    );

    let mut nobody = nio_mated::fetch::MockRenewer(None);
    let poll = nio_mated::fetch::poll_vehicle(&config, &state, &Online, &mut nobody);
    poll.await.unwrap();
    assert_eq!(
        notice(),
        "",
        "the car was read, so nothing is wrong any more"
    );

    // What a reading says nothing about stays.
    let other = "这个手机号登录的不是「蔚来」，没有改动。";
    state.core.lock().unwrap().session.notice = other.into();
    let poll = nio_mated::fetch::poll_vehicle(&config, &state, &Online, &mut nobody);
    poll.await.unwrap();
    assert_eq!(notice(), other);
    std::fs::remove_dir_all(root).unwrap();
}
