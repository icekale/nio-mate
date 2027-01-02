use nio_fetch::{HttpRequest, HttpResponse, Renewer, Transport};
use serde_json::{json, Value};

struct MockTransport {
    status: Value,
    warnings: Value,
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let warnings = request.url.path().ends_with("/alarm_for_app");
        let body = if warnings {
            &self.warnings
        } else {
            &self.status
        };
        Ok(HttpResponse {
            status: 200,
            body: serde_json::to_vec(body).unwrap(),
        })
    }
}

struct NoRenew;
impl Renewer for NoRenew {
    async fn renew(&mut self, _prior: &nio_auth::SavedLogin) -> Option<nio_auth::WebLogin> {
        None
    }
}

#[test]
fn poll_vehicle_dispatches_vehicle_alerts_once_per_activation() {
    let root = std::env::temp_dir().join(format!("nio-alert-poll-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    let queue = root.join("desktop-notifications.json");
    std::env::set_var("NIO_DESKTOP_NOTIFY_FILE", &queue);
    std::env::remove_var("NIO_NOTIFY_WEBHOOK");
    std::env::remove_var("NIO_ALERT_LOW_SOC");
    std::env::remove_var("NIO_ALERT_COOLDOWN_MIN");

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
    let config = nio_mated::DaemonConfig {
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
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        std::sync::Arc::new(nio_api::NoWorkspace),
        root.join("web"),
        root.join("data/data"),
    );
    let payload = json!({
        "result_code": "success",
        "data": {
            "vehicle_id": "vehicle-1",
            "status": {
                "vehicle_id": "vehicle-1",
                "soc_status": {"soc": 15.0, "remaining_range": 80.0, "remaining_actual_range": 60.0, "sample_time": 1700000200, "charge_state": 0},
                "position_status": {"latitude": 31.2304, "longitude": 121.4737, "sample_time": 1700000200},
                "exterior_status": {"mileage": 20000.0, "vehicle_state": 2},
                "door_status": {
                    "vehicle_lock_status": 0,
                    "door_ajar_front_left_status": 1,
                    "engine_hood_ajar_status": 1,
                    "tailgate_ajar_status": 1
                },
                "hvac_status": {"temperature": 21.0, "outside_temperature": 17.0}
            }
        }
    });
    let transport = MockTransport {
        status: payload,
        warnings: json!({
            "result_code": "success",
            "data": {"wti_alarm": [{"wti_code": "WTIL-1", "wti_info": {"app_display": "左前轮胎压力低"}}]}
        }),
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let poll_twice = || {
        let mut renewer = NoRenew;
        rt.block_on(async {
            for _ in 0..2 {
                nio_mated::fetch::poll_vehicle(&config, &state, &transport, &mut renewer)
                    .await
                    .unwrap();
            }
        });
        let items = std::fs::read_to_string(&queue).unwrap();
        serde_json::from_str::<Vec<Value>>(&items).unwrap()
    };
    let alerts = root
        .join("data/profiles")
        .join(&config.profile)
        .join("vehicle-1")
        .join("vehicle-alerts.json");
    let read_state =
        || serde_json::from_str::<Value>(&std::fs::read_to_string(&alerts).unwrap()).unwrap();

    let items = poll_twice();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], 1);
    assert_eq!(items[0]["title"], "车辆电量偏低");
    assert_eq!(items[0]["body"], "当前电量 15%，实际续航 60 km");
    assert_eq!(items[0]["tag"], "vehicle");
    assert_eq!(items[1]["id"], 2);
    assert_eq!(items[1]["title"], "车辆报警");
    assert_eq!(items[1]["body"], "左前轮胎压力低");

    // First read as unlocked five minutes ago.
    let mut state_json = read_state();
    let since = state_json["since"]["unlocked"].as_i64().unwrap();
    state_json["since"]["unlocked"] = json!(since - 5 * 60_000);
    std::fs::write(&alerts, state_json.to_string()).unwrap();
    let items = poll_twice();
    assert_eq!(items.len(), 3);
    assert_eq!(items[2]["title"], "车辆未上锁");

    let state_json = read_state();
    assert_eq!(state_json["active"]["low_battery"], true);
    assert_eq!(state_json["active"]["unlocked"], true);
    assert!(state_json["notifiedAt"]["low_battery"].as_i64().unwrap() > 0);

    std::env::remove_var("NIO_DESKTOP_NOTIFY_FILE");
    std::fs::remove_dir_all(root).unwrap();
}
