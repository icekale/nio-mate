use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const POLL_ENV: &str = "NIO_DRIVE_TRACKING=0\nNIO_VEHICLE_POLL_DAY_SEC=1800\nNIO_VEHICLE_POLL_NIGHT_SEC=3600\nNIO_VEHICLE_POLL_DRIVING_SEC=900\nNIO_CHANGE_POLL_INTERVAL=86400\n";

struct Fixture {
    root: PathBuf,
    base: PathBuf,
    ws: DaemonWorkspace,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture(env_content: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("nio-tray-{}", nio_auth::random_uuid()));
    let base = root.join("data");
    std::fs::create_dir_all(&base).unwrap();
    let env_file = root.join("config.env");
    std::fs::write(&env_file, env_content).unwrap();
    let store = Store::open_file(&base.join("nio-mate.db")).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p", "v")),
        env_file,
        root.join("card-layout.json"),
        base.clone(),
    );
    Fixture { root, base, ws }
}

fn no_scope() -> Option<WorkspaceScope> {
    None
}

async fn tray(ws: &DaemonWorkspace, scope: Option<WorkspaceScope>) -> Value {
    let request = WorkspaceRequest {
        method: "GET".into(),
        path: "/api/tray".into(),
        query: String::new(),
        headers: vec![],
        body: vec![],
        scope,
    };
    let res = ws.serve(request).await;
    assert_eq!(res.status, 200);
    serde_json::from_slice(&res.body).unwrap()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn shanghai_minutes(now: i64) -> i64 {
    (now + nio_fetch::poll::shanghai_offset()).rem_euclid(86_400_000) / 60_000
}

fn today_key(now: i64) -> String {
    nio_core::local_day_key(now, nio_fetch::poll::shanghai_offset())
}

#[tokio::test]
async fn empty_data_dir_yields_safe_defaults_and_poll_info() {
    let f = fixture(POLL_ENV);
    let now = now_ms();
    let board = tray(&f.ws, no_scope()).await;

    assert_eq!(board["ok"], true);
    assert_eq!(board["account"]["loggedIn"], false);
    assert_eq!(board["account"]["carName"], Value::Null);
    assert_eq!(board["account"]["carModel"], Value::Null);
    assert_eq!(board["account"]["cars"], json!([]));
    assert_eq!(board["account"]["vehicleId"], Value::Null);
    assert_eq!(board["vehicle"]["soc"], Value::Null);
    assert_eq!(board["vehicle"]["range"], Value::Null);
    assert_eq!(board["vehicle"]["locked"], Value::Null);
    assert_eq!(board["vehicle"]["openDoors"], Value::Null);
    assert_eq!(board["vehicle"]["ok"], Value::Null);
    assert_eq!(board["vehicle"]["at"], Value::Null);
    assert_eq!(board["vehicle"]["error"], Value::Null);
    assert_eq!(board["checkin"]["checkedIn"], false);
    assert_eq!(board["checkin"]["continuousDays"], 0);
    assert_eq!(board["checkin"]["credit"], Value::Null);
    assert_eq!(board["checkin"]["claimable"], 0);
    assert_eq!(board["checkin"]["boxes"], 0);
    assert_eq!(board["checkin"]["welfareAt"], Value::Null);
    assert_eq!(board["checkin"]["welfareError"], Value::Null);

    let day = (540..=1020).contains(&shanghai_minutes(now));
    assert_eq!(
        board["poll"]["vehicleReason"],
        if day { "day" } else { "night" }
    );
    assert_eq!(
        board["poll"]["vehicleReasonLabel"],
        if day { "白天" } else { "夜间" }
    );
    assert_eq!(
        board["poll"]["vehicleIntervalSec"],
        if day { 1800 } else { 3600 }
    );
    assert_eq!(board["poll"]["changeIntervalSec"], 86400);
    for slot in ["vehicle", "change", "checkin", "welfare"] {
        assert_eq!(
            board["schedule"][slot],
            json!({"nextAt": null, "intervalSec": null, "detail": null})
        );
    }
    assert_eq!(board["running"]["all"], false);
    assert_eq!(board["logs"], json!([]));
}

#[tokio::test]
async fn aggregates_vehicle_today_checkin_welfare_and_logs() {
    let f = fixture(POLL_ENV);
    let now = now_ms();
    let today = today_key(now);
    std::fs::write(
        f.base.join("vehicle.json"),
        json!({
            "data": { "status": {
                "soc_status": { "soc": 52, "remaining_range": 276, "remaining_actual_range": 240, "charge_state": 0, "charging_power": 0 },
                "exterior_status": { "vehicle_state": 2, "mileage": 15871 },
                "hvac_status": { "temperature": 24, "outside_temperature": 31 },
                "door_status": { "vehicle_lock_status": 1, "door_ajar_front_left_status": 1, "tailgate_ajar_status": 0 }
            } }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        f.base.join("last-fetch.json"),
        json!({"ok": true, "at": now - 600_000, "error": null}).to_string(),
    )
    .unwrap();
    std::fs::write(
        f.base.join("checkin.json"),
        json!({"checked_in": true, "continuous_days": 7, "run_day": today}).to_string(),
    )
    .unwrap();
    std::fs::write(
        f.base.join("welfare.json"),
        json!({"snapshot": {
            "ok": true, "at": now - 60_000, "error": null,
            "checkin": { "checkedIn": true, "canCompensate": false, "continuousDays": 7, "accumulateDays": 30, "credit": 120, "tip": null },
            "calendar": [],
            "tasks": [],
            "claimable": [{ "id": "a" }, { "id": "b" }],
            "boxes": [{ "planId": "p1" }],
            "center": { "credit": "1024", "medals": [], "communities": [], "tasks": [{ "id": "t1", "state": "claimable" }, { "id": " ", "state": "claimable" }, { "id": "t2", "state": "claimed" }] },
            "auto": {}
        }})
        .to_string(),
    )
    .unwrap();
    let logs: Vec<Value> = (0..5)
        .map(|i| {
            json!({
                "at": 1_700_000_000_000i64 + i * 1000,
                "slot": if i == 4 { "welfare" } else { "vehicle" },
                "level": if i == 4 { "error" } else { "success" },
                "message": format!("m{i}"),
                "detail": {"ignored": true}
            })
        })
        .collect();
    std::fs::write(f.base.join("fetch-log.json"), json!(logs).to_string()).unwrap();

    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["vehicle"]["soc"], 52);
    assert_eq!(board["vehicle"]["range"], 276);
    assert_eq!(board["vehicle"]["actualRange"], 240);
    assert_eq!(board["vehicle"]["vehicleState"], 2);
    assert_eq!(board["vehicle"]["chargeState"], 0);
    assert_eq!(board["vehicle"]["chargingPower"], 0);
    assert_eq!(board["vehicle"]["mileage"], 15871);
    assert_eq!(board["vehicle"]["insideTemp"], 24);
    assert_eq!(board["vehicle"]["outsideTemp"], 31);
    assert_eq!(board["vehicle"]["locked"], true);
    assert_eq!(board["vehicle"]["openDoors"], 1);
    assert_eq!(board["vehicle"]["ok"], true);
    assert_eq!(board["vehicle"]["at"], now - 600_000);
    assert_eq!(board["vehicle"]["error"], Value::Null);

    assert_eq!(board["checkin"]["checkedIn"], true);
    assert_eq!(board["checkin"]["continuousDays"], 7);
    assert_eq!(board["checkin"]["credit"], 1024);
    assert_eq!(board["checkin"]["claimable"], 3);
    assert_eq!(board["checkin"]["boxes"], 1);
    assert_eq!(board["checkin"]["welfareAt"], now - 60_000);
    assert_eq!(board["checkin"]["welfareError"], Value::Null);

    let logs = board["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 4);
    assert_eq!(
        logs[0],
        json!({"at": 1_700_000_004_000i64, "slot": "welfare", "level": "error", "message": "m4"})
    );
    assert_eq!(
        logs[3],
        json!({"at": 1_700_000_001_000i64, "slot": "vehicle", "level": "success", "message": "m1"})
    );
}

#[tokio::test]
async fn stale_checkin_is_ignored_and_welfare_fills_fallback() {
    let f = fixture(POLL_ENV);
    let now = now_ms();
    let today = today_key(now);
    std::fs::write(
        f.base.join("checkin.json"),
        json!({"checked_in": true, "continuous_days": 7, "run_day": "2020-01-01"}).to_string(),
    )
    .unwrap();
    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["checkin"]["checkedIn"], false);
    assert_eq!(board["checkin"]["continuousDays"], 0);
    assert_eq!(board["checkin"]["claimable"], 0);
    assert_eq!(board["checkin"]["credit"], Value::Null);

    std::fs::write(
        f.base.join("welfare.json"),
        json!({"ok": true, "at": now, "error": "partial", "checkin": {"checkedIn": true, "continuousDays": 3, "credit": 88}, "claimable": [], "boxes": [], "center": {"tasks": [{"state": "claimable"}, {"id": "t1", "state": "claimable"}]}}).to_string(),
    )
    .unwrap();
    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["checkin"]["checkedIn"], true);
    assert_eq!(board["checkin"]["continuousDays"], 3);
    assert_eq!(board["checkin"]["credit"], 88);
    assert_eq!(board["checkin"]["claimable"], 1);
    assert_eq!(board["checkin"]["welfareError"], "partial");
    assert_eq!(board["checkin"]["welfareAt"], now);

    // Checked in elsewhere after the daily query: the later welfare check knows better.
    std::fs::write(
        f.base.join("checkin.json"),
        json!({"checked_in": false, "continuous_days": 2, "run_day": today}).to_string(),
    )
    .unwrap();
    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["checkin"]["checkedIn"], true);
    assert_eq!(board["checkin"]["continuousDays"], 3);

    // Welfare recorded on another day must not count as today's checkin.
    let stale_at = now - 2 * 86_400_000;
    std::fs::remove_file(f.base.join("checkin.json")).unwrap();
    std::fs::write(
        f.base.join("welfare.json"),
        json!({"snapshot": {"ok": true, "at": stale_at, "checkin": {"checkedIn": true, "continuousDays": 4}, "claimable": [], "boxes": [], "center": {"tasks": []}}}).to_string(),
    )
    .unwrap();
    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["checkin"]["checkedIn"], false);
    assert_eq!(board["checkin"]["continuousDays"], 4);
    assert_ne!(today, today_key(stale_at));
}

#[tokio::test]
async fn corrupt_and_missing_files_fall_back_to_defaults() {
    let f = fixture("GARBAGE\n# comment\nNIO_VEHICLE_POLL_DAY_SEC=abc\n");
    std::fs::write(f.base.join("vehicle.json"), "{not json").unwrap();
    std::fs::write(f.base.join("last-fetch.json"), "[]").unwrap();
    std::fs::write(f.base.join("checkin.json"), "not json").unwrap();
    std::fs::write(f.base.join("welfare.json"), r#"{"snapshot":{"ok":"yes"}}"#).unwrap();
    std::fs::write(f.base.join("fetch-log.json"), r#"{"not":"an array"}"#).unwrap();

    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["vehicle"]["soc"], Value::Null);
    assert_eq!(board["vehicle"]["locked"], Value::Null);
    assert_eq!(board["vehicle"]["openDoors"], Value::Null);
    assert_eq!(board["vehicle"]["ok"], Value::Null);
    assert_eq!(board["checkin"]["checkedIn"], false);
    assert_eq!(board["checkin"]["continuousDays"], 0);
    assert_eq!(board["checkin"]["welfareAt"], Value::Null);
    assert_eq!(board["logs"], json!([]));

    // Without any configuration drive tracking is on.
    assert_eq!(board["poll"]["vehicleIntervalSec"], 300);
    assert_eq!(board["poll"]["changeIntervalSec"], 86400);
}

#[tokio::test]
async fn scoped_data_resolves_vehicle_and_account_directories() {
    let f = fixture(POLL_ENV);
    let now = now_ms();
    let today = today_key(now);
    let account_dir = f.root.join("profiles/profile-a");
    let vehicle_dir = account_dir.join("v1");
    std::fs::create_dir_all(&vehicle_dir).unwrap();

    // Base-level files that must be ignored when a scope is active.
    std::fs::write(
        f.base.join("vehicle.json"),
        r#"{"data":{"status":{"soc_status":{"soc":99}}}}"#,
    )
    .unwrap();
    std::fs::write(
        f.base.join("checkin.json"),
        json!({"checked_in": false, "continuous_days": 1, "run_day": today}).to_string(),
    )
    .unwrap();
    // Vehicle-level data.
    std::fs::write(
        vehicle_dir.join("vehicle.json"),
        r#"{"data":{"status":{"soc_status":{"soc":11},"exterior_status":{"vehicle_state":1}}}}"#,
    )
    .unwrap();
    std::fs::write(
        vehicle_dir.join("last-fetch.json"),
        json!({"ok": true, "at": now - 5000}).to_string(),
    )
    .unwrap();
    std::fs::write(
        vehicle_dir.join("fetch-log.json"),
        json!([{"at": now - 1000, "slot": "vehicle", "level": "info", "message": "scoped"}])
            .to_string(),
    )
    .unwrap();
    // Account-level data lives one directory above the vehicle dir.
    std::fs::write(
        account_dir.join("checkin.json"),
        json!({"checked_in": true, "continuous_days": 5, "run_day": today}).to_string(),
    )
    .unwrap();
    std::fs::write(
        account_dir.join("welfare.json"),
        json!({"snapshot": {"ok": true, "at": now - 1000, "claimable": [], "boxes": [], "center": {"credit": 500, "tasks": []}}}).to_string(),
    )
    .unwrap();

    let scope = WorkspaceScope {
        profile: "profile-a".into(),
        vehicle_id: Some("v1".into()),
        cars: vec![],
        login: None,
        ..Default::default()
    };
    let board = tray(&f.ws, Some(scope)).await;
    assert_eq!(board["vehicle"]["soc"], 11);
    assert_eq!(board["vehicle"]["ok"], true);
    assert_eq!(board["checkin"]["checkedIn"], true);
    assert_eq!(board["checkin"]["continuousDays"], 5);
    assert_eq!(board["checkin"]["credit"], 500);
    assert_eq!(board["logs"][0]["message"], "scoped");
    assert_eq!(board["account"]["loggedIn"], true);
    assert_eq!(board["account"]["vehicleId"], "v1");
    // Driving state forces the driving interval.
    assert_eq!(board["poll"]["vehicleReason"], "driving");
    assert_eq!(board["poll"]["vehicleReasonLabel"], "行驶中");
    assert_eq!(board["poll"]["vehicleIntervalSec"], 900);

    // Without a vehicle id the canonical default vehicle dir is used.
    let default_dir = account_dir.join("default");
    std::fs::create_dir_all(&default_dir).unwrap();
    std::fs::write(
        default_dir.join("vehicle.json"),
        r#"{"data":{"status":{"soc_status":{"soc":22}}}}"#,
    )
    .unwrap();
    let scope = WorkspaceScope {
        profile: "profile-a".into(),
        vehicle_id: None,
        cars: vec![],
        login: None,
        ..Default::default()
    };
    let board = tray(&f.ws, Some(scope)).await;
    assert_eq!(board["vehicle"]["soc"], 22);
}

#[tokio::test]
async fn account_summary_follows_request_scope_cars_and_vehicle() {
    let f = fixture(&format!("{POLL_ENV}\nNIO_PAUSED_CARS=v2\n"));
    let cars = vec![
        nio_auth::NioCar {
            id: "v1".into(),
            name: "ES6".into(),
            model: Some("2024".into()),
            image: None,
        },
        nio_auth::NioCar {
            id: "v2".into(),
            name: "ET5".into(),
            model: None,
            image: None,
        },
    ];
    let board = tray(
        &f.ws,
        Some(WorkspaceScope {
            profile: "profile-a".into(),
            vehicle_id: Some("v1".into()),
            cars: cars.clone(),
            login: None,
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(board["account"]["loggedIn"], true);
    assert_eq!(board["account"]["vehicleId"], "v1");
    assert_eq!(board["account"]["carName"], "ES6");
    assert_eq!(board["account"]["carModel"], "2024");
    assert_eq!(board["account"]["cars"].as_array().unwrap().len(), 2);
    assert_eq!(board["account"]["cars"][1]["name"], "ET5");
    let paused = |i: usize| board["account"]["cars"][i]["paused"].clone();
    assert_eq!((paused(0), paused(1)), (Value::Null, json!(true)));

    // A vehicle switch is reflected on the next request (no startup snapshot).
    let switched = tray(
        &f.ws,
        Some(WorkspaceScope {
            profile: "profile-a".into(),
            vehicle_id: Some("v2".into()),
            cars,
            login: None,
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(switched["account"]["vehicleId"], "v2");
    assert_eq!(switched["account"]["carName"], "ET5");
    assert_eq!(switched["account"]["carModel"], Value::Null);
}

#[tokio::test]
async fn every_car_of_the_account_has_its_own_reading() {
    let f = fixture(POLL_ENV);
    let car = |id: &str| nio_auth::NioCar {
        id: id.into(),
        name: id.into(),
        model: None,
        image: None,
    };
    for (id, soc) in [("v1", 47), ("v2", 88)] {
        let dir = f.root.join("profiles/profile-a").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("vehicle.json"),
            json!({"data": {"status": {
                "soc_status": {"soc": soc},
                "position_status": {"latitude": 31.2, "longitude": 121.5},
            }}})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("last-fetch.json"),
            json!({"ok": id == "v1", "at": soc, "error": null}).to_string(),
        )
        .unwrap();
    }
    let board = tray(
        &f.ws,
        Some(WorkspaceScope {
            profile: "profile-a".into(),
            vehicle_id: Some("v1".into()),
            cars: vec![car("v1"), car("v2"), car("v3")],
            login: None,
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(
        board["cars"],
        json!([
            {"id": "v1", "at": 47, "ok": true, "error": null, "status": {"soc_status": {"soc": 47}}},
            {"id": "v2", "at": 88, "ok": false, "error": null, "status": {"soc_status": {"soc": 88}}},
            {"id": "v3", "at": null, "ok": null, "error": null, "status": null},
        ])
    );
}

#[tokio::test]
async fn tray_shows_new_log_entries() {
    let f = fixture(POLL_ENV);
    // Nothing listens here: a proxied request would fail instead of returning the board.
    assert_eq!(tray(&f.ws, no_scope()).await["logs"], json!([]));

    nio_mated::fetch_log::append(&f.base, "change", "success", "账本 3 条", None);
    let board = tray(&f.ws, no_scope()).await;
    assert_eq!(board["logs"][0]["slot"], "change");
    assert_eq!(board["logs"][0]["message"], "账本 3 条");
}

#[tokio::test]
async fn every_nio_account_has_its_own_line_for_the_check_in() {
    let f = fixture(POLL_ENV);
    let day = nio_core::local_day_key(nio_mated::checkin::now_ms(), nio_core::SHANGHAI_OFFSET_MS);
    for (profile, days) in [("profile-a", 12), ("profile-b", 3)] {
        let dir = f.root.join("profiles").join(profile);
        std::fs::create_dir_all(dir.join("v1")).unwrap();
        let checkin = json!({"checked_in": true, "continuous_days": days, "run_day": day});
        std::fs::write(dir.join("checkin.json"), checkin.to_string()).unwrap();
    }
    let named = |profile: &str, title: &str| (profile.to_string(), title.into(), title.into());
    let board = tray(
        &f.ws,
        Some(WorkspaceScope {
            profile: "profile-a".into(),
            vehicle_id: Some("v1".into()),
            nio: Some("profile-a".into()),
            nio_accounts: vec![named("profile-a", "我"), named("profile-b", "家人")],
            ..Default::default()
        }),
    )
    .await;
    let lines = board["checkins"].as_array().unwrap().iter();
    let lines: Vec<_> = lines.map(|l| (&l["title"], &l["continuousDays"])).collect();
    assert_eq!(
        lines,
        [(&json!("我"), &json!(12)), (&json!("家人"), &json!(3))]
    );
    assert_eq!(board["checkin"]["continuousDays"], 12);
}
