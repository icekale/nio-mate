use nio_auth::{SavedLogin, SessionMachine};
use nio_core::SHANGHAI_OFFSET_MS;
use nio_fetch::{HttpRequest, HttpResponse, Renewer, SessionClient, Transport};
use nio_mated::vehicle_extra::{
    check_vehicle_binding, enrich_journey_daily, enrich_status, extra_urls, resolve_extra_data_dir,
    ExtraContext,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STATUS_URL: &str = "https://icar.nio.com/api/2/rvs/vehicle/vehicle-1/status?field=soc";
const JOURNEY_URL: &str =
    "https://icar.nio.com/api/1/vehicle/journey_merge/status?vehicle_id=vehicle-1";
const DAILY_URL: &str =
    "https://icar.nio.com/api/1/vehicle/journeys/daily_data?vehicle_id=vehicle-1";
const NOW: i64 = 1_767_225_600_000;

struct MockTransport {
    requests: Mutex<Vec<HttpRequest>>,
    responses: Mutex<Vec<HttpResponse>>,
}

impl MockTransport {
    fn new(responses: Vec<HttpResponse>) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(responses),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request);
        let mut responses = self.responses.lock().unwrap();
        if responses.is_empty() {
            return Err("no queued response".to_string());
        }
        Ok(responses.remove(0))
    }
}

struct NoRenew;
impl Renewer for NoRenew {
    async fn renew(&mut self, _prior: &SavedLogin) -> Option<nio_auth::WebLogin> {
        None
    }
}

fn response(status: u16, body: &Value) -> HttpResponse {
    HttpResponse {
        status,
        body: serde_json::to_vec(body).unwrap(),
    }
}

fn login() -> SavedLogin {
    SavedLogin {
        token: "fake-token".into(),
        expires_at: None,
        user_id: "user-1".into(),
        partition: None,
        device_id: "fake-device".into(),
        profile: "profile-1".into(),
        cars: Vec::new(),
        vehicle_id: Some("vehicle-1".into()),
        brand: Default::default(),
        last_renewed_at: None,
    }
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nio-extra-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn journey_body(trip_id: i64, start_time: i64, odometer: f64) -> Value {
    json!({
        "result_code": "success",
        "data": {
            "ai_month_report": {"month": "2026-06"},
            "journey": {
                "trip_id": trip_id,
                "start_time": start_time,
                "end_time": start_time + 3600,
                "trip_odometer": odometer,
                "start_location": {
                    "poi": "Home",
                    "district": "Pudong",
                    "road_name": "Century Ave",
                    "poi_latitude": 31.2304,
                    "poi_longitude": 121.4737
                },
                "end_location": {
                    "poi": "Office",
                    "poi_latitude": 31.2,
                    "poi_longitude": 121.4
                }
            }
        }
    })
}

#[test]
fn success_writes_journey_daily_histories_and_auth_slots() {
    let root = temp_root("success");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![
        response(200, &journey_body(9001, 1_767_225_600, 12.5)),
        response(
            200,
            &json!({"result_code": "success", "data": {
                "daily_mileage": 23.4, "mileage": 12345.6, "activate_days": 321
            }}),
        ),
    ]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    let notes = rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_journey_daily(
            &mut client,
            &mut renewer,
            &ctx,
            Some(JOURNEY_URL),
            Some(DAILY_URL),
        )
        .await
    });

    assert_eq!(notes.len(), 2);
    assert!(notes[0].contains("记入路径"));
    let requests = transport.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].url.as_str().contains("sign="));
    assert!(requests[0].url.as_str().contains("vehicle_id=vehicle-1"));
    assert_eq!(
        requests[0].headers.get("Authorization").map(String::as_str),
        Some("Bearer fake-token")
    );

    let journey = read_json(&data_dir.join("journey.json"));
    assert_eq!(journey["ok"], true);
    assert_eq!(journey["error"], Value::Null);
    assert_eq!(journey["month"], "2026-06");
    assert_eq!(journey["at"], NOW);
    assert_eq!(journey["journey"]["trip_id"], 9001);

    let history = read_json(&data_dir.join("journey-history.json"));
    let items = history.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["trip_id"], "9001");
    assert_eq!(items[0]["start_time"], 1_767_225_600_000_i64);
    assert_eq!(items[0]["end_time"], 1_767_229_200_000_i64);
    assert_eq!(items[0]["trip_odometer"], 12.5);
    assert_eq!(items[0]["start"]["lat"], 31.2304);
    assert_eq!(items[0]["start"]["lng"], 121.4737);
    assert_eq!(items[0]["start"]["label"], "Home · Pudong · Century Ave");
    assert_eq!(items[0]["end"]["label"], "Office");

    let daily = read_json(&data_dir.join("daily.json"));
    assert_eq!(daily["ok"], true);
    assert_eq!(daily["error"], Value::Null);
    assert_eq!(daily["daily_mileage"], 23.4);
    assert_eq!(daily["mileage"], 12345.6);
    assert_eq!(daily["activate_days"], 321);
    assert_eq!(daily["at"], NOW);

    let daily_history = read_json(&data_dir.join("daily-history.json"));
    let key = nio_core::local_day_key(NOW, SHANGHAI_OFFSET_MS);
    assert_eq!(daily_history[&key]["daily_mileage"], 23.4);
    assert_eq!(daily_history[&key]["mileage"], 12345.6);
    assert_eq!(daily_history[&key]["at"], NOW);

    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(
        slots["journey"],
        json!({"ok": true, "kind": null, "at": NOW})
    );
    assert_eq!(slots["daily"], json!({"ok": true, "kind": null, "at": NOW}));
}

#[test]
fn failures_write_error_files_kinds_and_false_slots() {
    let root = temp_root("failure");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    // Pre-existing slot must be preserved.
    std::fs::write(
        data_dir.join("auth-slots.json"),
        serde_json::to_vec(&json!({"widget": {"ok": true, "kind": null, "at": 1}})).unwrap(),
    )
    .unwrap();
    let transport = MockTransport::new(vec![
        response(
            200,
            &json!({"result_code": "sign_failed", "display_msg": "bad sign"}),
        ),
        response(200, &json!({"result_code": "token_expired"})),
    ]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_journey_daily(
            &mut client,
            &mut renewer,
            &ctx,
            Some(JOURNEY_URL),
            Some(DAILY_URL),
        )
        .await;
    });

    let journey = read_json(&data_dir.join("journey.json"));
    assert_eq!(journey["ok"], false);
    assert_eq!(journey["journey"], Value::Null);
    assert!(journey["error"].as_str().unwrap().contains("签名"));
    assert!(journey.get("month").is_none());
    assert_eq!(journey["at"], NOW);

    let daily = read_json(&data_dir.join("daily.json"));
    assert_eq!(daily["ok"], false);
    assert!(daily["error"].as_str().unwrap().contains("失效"));
    assert!(daily.get("daily_mileage").is_none());
    assert_eq!(daily["at"], NOW);

    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(slots["widget"], json!({"ok": true, "kind": null, "at": 1}));
    assert_eq!(
        slots["journey"],
        json!({"ok": false, "kind": "sign", "at": NOW})
    );
    assert_eq!(
        slots["daily"],
        json!({"ok": false, "kind": "auth", "at": NOW})
    );
    assert!(!data_dir.join("journey-history.json").exists());
    assert!(!data_dir.join("daily-history.json").exists());
}

#[test]
fn vehicle_id_mismatch_is_rejected_and_not_merged() {
    let root = temp_root("mismatch");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![
        response(
            200,
            &json!({"result_code": "success", "data": {
                "vehicle_id": "vehicle-2",
                "status": {"soc_status": {"soc": 99}}
            }}),
        ),
        response(
            200,
            &json!({"result_code": "success", "data": {
                "vehicle_id": "vehicle-1",
                "status": {"vehicle_id": "vehicle-2"},
                "journey": {"trip_id": 1}
            }}),
        ),
    ]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    let mut payload = json!({"data": {"status": {"soc_status": {"soc": 42}}}});
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        let notes = enrich_status(
            &mut client,
            &mut renewer,
            &ctx,
            Some(STATUS_URL),
            &mut payload,
        )
        .await;
        assert!(notes[0].contains("补充数据与当前选车不匹配"));
        let notes =
            enrich_journey_daily(&mut client, &mut renewer, &ctx, Some(JOURNEY_URL), None).await;
        assert!(notes[0].contains("补充数据与当前选车不匹配"));
    });

    assert_eq!(payload["data"]["status"]["soc_status"]["soc"], 42);
    let journey = read_json(&data_dir.join("journey.json"));
    assert_eq!(journey["ok"], false);
    assert_eq!(journey["error"], "补充数据与当前选车不匹配");
    assert_eq!(journey["journey"], Value::Null);
    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(
        slots["status"],
        json!({"ok": false, "kind": "generic", "at": NOW})
    );
    assert_eq!(
        slots["journey"],
        json!({"ok": false, "kind": "generic", "at": NOW})
    );

    assert!(
        check_vehicle_binding(&json!({"data": {"vehicle_id": "vehicle-2"}}), "vehicle-1").is_err()
    );
    assert!(check_vehicle_binding(
        &json!({"data": {"status": {"vehicle_id": "vehicle-2"}}}),
        "vehicle-1"
    )
    .is_err());
    assert!(
        check_vehicle_binding(&json!({"data": {"vehicle_id": "vehicle-1"}}), "vehicle-1").is_ok()
    );
    assert!(check_vehicle_binding(&json!({"data": {}}), "vehicle-1").is_ok());
}

#[test]
fn status_extra_merges_object_entries_into_payload() {
    let root = temp_root("merge");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![response(
        200,
        &json!({"result_code": "success", "data": {"status": {
            "soc_status": {"soc": 80},
            "door_status": {"vehicle_lock_status": 1},
            "already_fine": "keep-me",
            "count": 3,
            "nothing": null
        }}}),
    )]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    let mut payload = json!({"data": {"status": {
        "soc_status": {"soc": 50},
        "exterior_status": {"mileage": 100}
    }}});
    let notes = rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_status(
            &mut client,
            &mut renewer,
            &ctx,
            Some(STATUS_URL),
            &mut payload,
        )
        .await
    });
    assert_eq!(notes, vec!["车况整包已合并"]);
    assert_eq!(payload["data"]["status"]["soc_status"]["soc"], 80);
    assert_eq!(
        payload["data"]["status"]["door_status"]["vehicle_lock_status"],
        1
    );
    assert_eq!(payload["data"]["status"]["exterior_status"]["mileage"], 100);
    assert!(payload["data"]["status"].get("count").is_none());
    assert!(payload["data"]["status"].get("nothing").is_none());
    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(
        slots["status"],
        json!({"ok": true, "kind": null, "at": NOW})
    );
}

#[test]
fn missing_urls_skip_network_and_write_no_files() {
    let urls = extra_urls(|_| None, Some("vehicle-1"));
    assert!(!urls.any());
    assert_eq!(urls, Default::default());

    let trimmed = extra_urls(
        |key| match key {
            "NIO_VEHICLE_STATUS_URL" => Some(format!("  {STATUS_URL}  ")),
            "NIO_JOURNEY_API_URL" => {
                Some("https://icar.nio.com/api/1/vehicle/journey_merge/status".into())
            }
            "NIO_DAILY_API_URL" => Some(DAILY_URL.replace("vehicle-1", "vehicle-2")),
            _ => None,
        },
        Some("vehicle-1"),
    );
    assert_eq!(trimmed.status.as_deref(), Some(STATUS_URL));
    assert_eq!(trimmed.journey, None);
    assert_eq!(trimmed.daily, None);
    assert_eq!(extra_urls(|_| Some(STATUS_URL.into()), None).status, None);

    let root = temp_root("noop");
    let data_dir = root.join("scoped").join("vehicle-1");
    let transport = MockTransport::new(Vec::new());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    let mut payload = json!({"data": {"status": {}}});
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        let notes = enrich_status(&mut client, &mut renewer, &ctx, None, &mut payload).await;
        assert!(notes.is_empty());
        let notes = enrich_journey_daily(&mut client, &mut renewer, &ctx, None, None).await;
        assert!(notes.is_empty());
    });
    assert!(transport.requests().is_empty());
    assert!(!data_dir.exists());
}

#[test]
fn scoped_data_dir_isolates_profiles_and_vehicles() {
    let root = temp_root("scope");
    let base = root.join("data");
    let v1 = resolve_extra_data_dir(&base, "profile-1", Some("vehicle-1"));
    let v2 = resolve_extra_data_dir(&base, "profile-1", Some("vehicle-2"));
    let other_profile = resolve_extra_data_dir(&base, "profile-2", Some("vehicle-1"));
    assert_eq!(v1, root.join("profiles/profile-1/vehicle-1"));
    assert_eq!(v2, root.join("profiles/profile-1/vehicle-2"));
    assert_eq!(other_profile, root.join("profiles/profile-2/vehicle-1"));
    assert_ne!(v1, v2);
    assert_ne!(v1, other_profile);

    // Fallback to canonical default / legacy account directory when vehicle id is absent.
    assert_eq!(
        resolve_extra_data_dir(&base, "profile-1", None),
        root.join("profiles/profile-1/default")
    );
    std::fs::create_dir_all(root.join("profiles/profile-1/account")).unwrap();
    assert_eq!(
        resolve_extra_data_dir(&base, "profile-1", None),
        root.join("profiles/profile-1/account")
    );

    // Writing extras for one vehicle leaves the sibling vehicle untouched.
    let transport = MockTransport::new(vec![response(
        200,
        &json!({"result_code": "success", "data": {"daily_mileage": 5.0}}),
    )]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        let ctx = ExtraContext {
            data_dir: &v1,
            vehicle_id: "vehicle-1",
            now: NOW,
            offset_ms: SHANGHAI_OFFSET_MS,
        };
        enrich_journey_daily(&mut client, &mut renewer, &ctx, None, Some(DAILY_URL)).await;
    });
    assert!(v1.join("daily.json").exists());
    assert!(!v2.exists());
}

#[test]
fn journey_history_replaces_same_trip_and_sorts_by_start_time() {
    let root = temp_root("history");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![
        response(200, &journey_body(2, 1_767_230_000, 10.0)),
        response(200, &journey_body(1, 1_767_220_000, 5.0)),
        response(200, &journey_body(2, 1_767_230_000, 11.5)),
    ]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        for _ in 0..3 {
            enrich_journey_daily(&mut client, &mut renewer, &ctx, Some(JOURNEY_URL), None).await;
        }
    });
    let history = read_json(&data_dir.join("journey-history.json"));
    let items = history.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["trip_id"], "1");
    assert_eq!(items[1]["trip_id"], "2");
    assert_eq!(items[1]["trip_odometer"], 11.5);
}

#[test]
fn journey_history_caps_at_1000_items() {
    let root = temp_root("cap");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let existing: Vec<Value> = (0..1000)
        .map(|i| {
            json!({
                "trip_id": format!("old-{i}"),
                "start_time": i,
                "end_time": i + 1,
                "start": {"lat": 31.0, "lng": 121.0},
                "end": {"lat": 31.1, "lng": 121.1}
            })
        })
        .collect();
    std::fs::write(
        data_dir.join("journey-history.json"),
        serde_json::to_vec(&existing).unwrap(),
    )
    .unwrap();
    let transport =
        MockTransport::new(vec![response(200, &journey_body(5000, 1_767_230_000, 7.0))]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_journey_daily(&mut client, &mut renewer, &ctx, Some(JOURNEY_URL), None).await;
    });
    let history = read_json(&data_dir.join("journey-history.json"));
    let items = history.as_array().unwrap();
    assert_eq!(items.len(), 1000);
    assert_eq!(items[0]["trip_id"], "old-1");
    assert_eq!(items[999]["trip_id"], "5000");
}

#[test]
fn generic_http_failure_writes_generic_kind() {
    let root = temp_root("generic");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![HttpResponse {
        status: 500,
        body: b"oops".to_vec(),
    }]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_journey_daily(&mut client, &mut renewer, &ctx, None, Some(DAILY_URL)).await;
    });
    let daily = read_json(&data_dir.join("daily.json"));
    assert_eq!(daily["ok"], false);
    assert!(daily["error"].as_str().unwrap().contains("500"));
    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(
        slots["daily"],
        json!({"ok": false, "kind": "generic", "at": NOW})
    );
}

#[test]
fn flat_rvs_status_pack_is_normalized_before_merge() {
    let root = temp_root("flat");
    let data_dir = root.join("data");
    let transport = MockTransport::new(vec![response(
        200,
        &json!({
            "result_code": "success",
            "data": {
                "vehicle_id": "vehicle-1",
                "soc": {"soc": 77, "remaining_range": 420},
                "tyre": {"front_left_wheel_press_bar": 2.4}
            }
        }),
    )]);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login()), NOW);
    let mut renewer = NoRenew;
    let ctx = ExtraContext {
        data_dir: &data_dir,
        vehicle_id: "vehicle-1",
        now: NOW,
        offset_ms: SHANGHAI_OFFSET_MS,
    };
    let mut payload = json!({"data": {"status": {
        "soc_status": {"soc": 50},
        "exterior_status": {"mileage": 100}
    }}});
    let notes = rt.block_on(async {
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: NOW,
        };
        enrich_status(
            &mut client,
            &mut renewer,
            &ctx,
            Some(STATUS_URL),
            &mut payload,
        )
        .await
    });
    assert_eq!(notes, vec!["车况整包已合并"]);
    assert_eq!(payload["data"]["status"]["soc_status"]["soc"], 77);
    assert_eq!(
        payload["data"]["status"]["tyre_status"]["front_left_wheel_press_bar"],
        2.4
    );
    assert_eq!(payload["data"]["status"]["exterior_status"]["mileage"], 100);
    let slots = read_json(&data_dir.join("auth-slots.json"));
    assert_eq!(
        slots["status"],
        json!({"ok": true, "kind": null, "at": NOW})
    );
}

#[test]
fn concurrent_auth_slot_writes_keep_every_entry() {
    let root = temp_root("concurrent-slots");
    let data_dir = root.join("data");
    let mut handles = Vec::new();
    for index in 0..8 {
        let dir = data_dir.clone();
        handles.push(std::thread::spawn(move || {
            nio_mated::vehicle_extra::record_auth_slot(
                &dir,
                &format!("slot-{index}"),
                index % 2 == 0,
                None,
                NOW + index,
            );
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }
    let slots = read_json(&data_dir.join("auth-slots.json"));
    let object = slots.as_object().unwrap();
    assert_eq!(object.len(), 8);
    for index in 0..8 {
        assert_eq!(object[&format!("slot-{index}")]["at"], NOW + index);
    }
}
