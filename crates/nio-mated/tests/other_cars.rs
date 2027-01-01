//! Cars that are not selected are recorded too.

use nio_fetch::{HttpRequest, HttpResponse, Transport};
use nio_mated::fetch::{poll_car, run_scheduler, CarPoll, NoRenewer};
use nio_mated::DaemonConfig;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Widget {
    body: Value,
    paths: Mutex<Vec<String>>,
}

impl Transport for Widget {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let path = request.url.path().to_string();
        let refused = json!({"result_code": "auth_failed"});
        let live = path.starts_with("/api/2/rvs/");
        let body = if live { &refused } else { &self.body };
        self.paths.lock().unwrap().push(path);
        Ok(HttpResponse {
            status: 200,
            body: serde_json::to_vec(body).unwrap(),
        })
    }
}

/// An account with `vehicle-1` selected and `vehicle-2` next to it.
fn two_cars(config_env: &str) -> (PathBuf, DaemonConfig, Arc<nio_api::AppState>) {
    let root = std::env::temp_dir().join(format!("nio-cars-{}", nio_auth::random_uuid()));
    let vectors = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/session/vectors.json"
    );
    let vectors: Value = serde_json::from_slice(&std::fs::read(vectors).unwrap()).unwrap();
    let mut account = vectors["shapes"]["savedAccount"].clone();
    account["login"]["cars"] = json!([
        {"id": "vehicle-1", "name": "ES9"}, {"id": "vehicle-2", "name": "ET7"}
    ]);
    let mut account: nio_auth::SavedAccount = serde_json::from_value(account).unwrap();
    account.login.expires_at = None;
    let profile = account.login.profile.clone();
    let profile_dir = root.join("data/profiles").join(&profile);
    std::fs::create_dir_all(&profile_dir).unwrap();
    std::fs::write(root.join("data/settings.env"), config_env).unwrap();
    let config = DaemonConfig {
        port: 0,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile,
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
    };
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        Arc::new(nio_api::NoWorkspace),
        root.join("web"),
        root.join("data/data"),
    );
    (root, config, state)
}

#[tokio::test]
async fn another_car_is_stored_and_reported_without_touching_the_selected_one() {
    let queue = std::env::temp_dir().join(format!("nio-queue-{}.json", nio_auth::random_uuid()));
    let env = format!("NIO_DESKTOP_NOTIFY_FILE={}\n", queue.display());
    let (root, config, state) = two_cars(&env);
    let transport = Widget {
        body: json!({"result_code": "success", "data": {"status": {
            "vehicle_id": "vehicle-2",
            "soc_status": {"soc": 15, "remaining_range": 80, "sample_time": 1_700_000_200},
            "exterior_status": {"mileage": 20000, "vehicle_state": 1},
            "position_status": {"latitude": 31.2, "longitude": 121.5}
        }}}),
        paths: Mutex::default(),
    };
    let mut car = CarPoll {
        vehicle_id: Some("vehicle-2".into()),
        log_success: true,
        try_status: true,
    };
    let first = poll_car(&config, &state, &transport, &mut NoRenewer, &car).await;
    assert!(first.unwrap().status_refused);
    // Once refused, the live status is not asked for with every sample.
    car.try_status = false;
    let again = poll_car(&config, &state, &transport, &mut NoRenewer, &car).await;
    again.unwrap();
    let paths = transport.paths.lock().unwrap().clone();
    let live = paths.iter().filter(|path| path.starts_with("/api/2/rvs/"));
    assert_eq!((live.count(), paths.len()), (1, 3));

    let store = nio_store::Store::open_data_dir(&root.join("data/data")).unwrap();
    let states = |id| {
        store
            .list_vehicle_states(&config.profile, id, None)
            .unwrap()
    };
    assert_eq!(
        (states("vehicle-1").len(), states("vehicle-2").len()),
        (0, 1)
    );
    {
        let core = state.core.lock().unwrap();
        let shown = core.session.public_state(None);
        let reading = &shown["session"]["verification"];
        assert!(reading.is_null(), "shown for vehicle-1");
        let selected = core.session.account().unwrap().login.vehicle_id.clone();
        assert_eq!(selected.as_deref(), Some("vehicle-1"));
    }
    let alerts: Value = serde_json::from_slice(&std::fs::read(&queue).unwrap()).unwrap();
    assert_eq!(alerts[0]["title"], "ET7 · 车辆电量偏低");
    std::fs::remove_file(queue).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

/// Answers like ONVO: `Some` body for a request with the extra fields, `None` turns that request
/// down. The warnings request is answered apart.
struct Onvo {
    with_tyres: Option<Value>,
    asked_for_tyres: Mutex<Vec<bool>>,
    asked_fields: Mutex<Vec<String>>,
    warnings: Mutex<usize>,
}

impl Transport for Onvo {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let body = if request.url.path().ends_with("/alarm_for_app") {
            *self.warnings.lock().unwrap() += 1;
            json!({
                "result_code": "success",
                "data": {"wti_alarm": [{"wti_code": "WTIL-158", "wti_info": {"app_display": "左前轮胎压力低"}}]}
            })
            .to_string()
        } else {
            let fields: Vec<String> = request
                .url
                .query_pairs()
                .filter(|(key, _)| key == "field")
                .map(|(_, value)| value.into_owned())
                .collect();
            let tyres = fields.iter().any(|field| field == "tyre");
            self.asked_for_tyres.lock().unwrap().push(tyres);
            self.asked_fields.lock().unwrap().push(fields.join(","));
            let known = include_str!("../../../fixtures/onvo/status.json");
            match (tyres, &self.with_tyres) {
                (false, _) => known.to_string(),
                (true, Some(body)) => body.to_string(),
                (true, None) => json!({"result_code": "invalid_param"}).to_string(),
            }
        };
        Ok(HttpResponse {
            status: 200,
            body: body.into_bytes(),
        })
    }
}

#[tokio::test]
async fn an_onvo_car_shows_its_tyres_or_at_least_what_it_showed_before() {
    let mut full: Value =
        serde_json::from_str(include_str!("../../../fixtures/onvo/status.json")).unwrap();
    full["data"]["status"]["tyre_status"] = json!({"front_left_wheel_press_bar": 2.5});
    for (with_tyres, with_tyres_none, pressure, asked, warnings) in [
        (Some(full), false, json!(2.5), vec![true, true], 2usize),
        // Turned down once, the next poll leaves the extra fields out.
        (None, true, Value::Null, vec![true, false, false], 2),
    ] {
        let (root, config, state) = two_cars("");
        {
            let mut core = state.core.lock().unwrap();
            let mut account = core.session.account().unwrap().clone();
            account.login.brand = nio_auth::Brand::Onvo;
            account.login.cars.truncate(1);
            account.login.cars[0].id = "onvo-veh-1".into();
            account.login.vehicle_id = Some("onvo-veh-1".into());
            core.session = nio_api::SessionCore::memory(Some(account));
        }
        let transport = Onvo {
            with_tyres,
            asked_for_tyres: Mutex::default(),
            asked_fields: Mutex::default(),
            warnings: Mutex::default(),
        };
        let mut car = CarPoll {
            vehicle_id: None,
            log_success: true,
            try_status: true,
        };
        for _ in 0..2 {
            let polled = poll_car(&config, &state, &transport, &mut NoRenewer, &car).await;
            let polled = polled.unwrap();
            assert_eq!(polled.snapshot.soc, 62.0);
            car.try_status = !polled.status_refused;
        }
        assert_eq!(*transport.asked_for_tyres.lock().unwrap(), asked);
        // Every field the ONVO app itself asks for, and the same eight once it said no.
        let fields = transport.asked_fields.lock().unwrap();
        let first: Vec<&str> = fields[0].split(',').collect();
        assert_eq!(first.len(), 24);
        for name in [
            "light", "window", "fota", "maintain", "heating", "mix_auth", "tyre", "key", "lv_batt",
        ] {
            assert!(first.contains(&name), "{name}");
        }
        if with_tyres_none {
            assert_eq!(fields[1].split(',').count(), 8);
        }
        assert_eq!(*transport.warnings.lock().unwrap(), warnings);
        let dir = nio_mated::vehicle_extra::resolve_extra_data_dir(
            &root.join("data/data"),
            &config.profile,
            Some("onvo-veh-1"),
        );
        let saved = std::fs::read(dir.join("vehicle.json")).unwrap();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        let tyres = &saved["data"]["status"]["tyre_status"];
        assert_eq!(tyres["front_left_wheel_press_bar"], pressure);
        let alarm = saved["data"]["alarm"].as_array().unwrap();
        assert_eq!(alarm.len(), 1);
        assert_eq!(alarm[0]["wti_code"], "WTIL-158");
        assert_eq!(alarm[0]["wti_info"]["app_display"], "左前轮胎压力低");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Answers like Firefly, whose sections are not in a `status` block.
struct Firefly;

impl Transport for Firefly {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        assert_eq!(request.url.host_str(), Some("icar.firefly.com.cn"));
        let body = if request.url.path().ends_with("/alarm_for_app") {
            let app = request.url.query_pairs();
            let app = app.into_owned().find(|(key, _)| key == "origin_app_id");
            assert_eq!(app.unwrap().1, nio_fetch::FIREFLY_LOGIN_APP_ID);
            json!({
                "result_code": "success",
                "data": {"wti_alarm": [{"wti_code": "WTIL-158", "wti_info": {"app_display": "左前轮胎压力低"}}]}
            })
            .to_string()
        } else {
            include_str!("../../../fixtures/firefly/status.json").to_string()
        };
        Ok(HttpResponse {
            status: 200,
            body: body.into_bytes(),
        })
    }
}

#[tokio::test]
async fn a_firefly_car_shows_its_warnings() {
    let (root, config, state) = two_cars("");
    {
        let mut core = state.core.lock().unwrap();
        let mut account = core.session.account().unwrap().clone();
        account.login.brand = nio_auth::Brand::Firefly;
        account.login.cars.truncate(1);
        account.login.cars[0].id = "firefly-veh-1".into();
        account.login.vehicle_id = Some("firefly-veh-1".into());
        core.session = nio_api::SessionCore::memory(Some(account));
    }
    let car = CarPoll {
        vehicle_id: None,
        log_success: true,
        try_status: true,
    };
    poll_car(&config, &state, &Firefly, &mut NoRenewer, &car)
        .await
        .unwrap();
    let dir = nio_mated::vehicle_extra::resolve_extra_data_dir(
        &root.join("data/data"),
        &config.profile,
        Some("firefly-veh-1"),
    );
    let saved = std::fs::read(dir.join("vehicle.json")).unwrap();
    let saved: Value = serde_json::from_slice(&saved).unwrap();
    assert!(saved["data"]["status"]["soc_status"].is_object());
    assert_eq!(saved["data"]["alarm"][0]["wti_code"], "WTIL-158");
    std::fs::remove_dir_all(root).unwrap();
}

/// Every request goes to a local port that drops the connection, so the attempts show in the logs.
#[tokio::test(flavor = "multi_thread")]
async fn the_scheduler_polls_other_cars_only_while_tracking_is_on_and_waits_for_a_chosen_car() {
    let listener = std::net::TcpListener::bind(("localhost", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || listener.incoming().for_each(drop));
    std::env::set_var("HTTPS_PROXY", format!("http://localhost:{port}"));

    let attempts = |settings: &'static str, chosen: bool| async move {
        let (root, config, state) = two_cars(settings);
        if !chosen {
            let mut core = state.core.lock().unwrap();
            let mut account = core.session.account().unwrap().clone();
            account.login.vehicle_id = None;
            core.session.persist(Some(account)).unwrap();
        }
        let cars = root.join("data/profiles").join(&config.profile);
        let cancel = Arc::new(AtomicBool::new(false));
        let scheduler = tokio::spawn(run_scheduler(config, state, cancel.clone()));
        tokio::time::sleep(Duration::from_secs(9)).await;
        cancel.store(true, Ordering::Relaxed);
        let _ = tokio::time::timeout(Duration::from_secs(8), scheduler).await;
        let failed = ["vehicle-1", "vehicle-2", "default"].map(|id| {
            let logs = nio_mated::fetch_log::read_logs(&cars.join(id));
            let errors = logs.iter().filter(|e| {
                (e["slot"] == "vehicle" && e["level"] == "error")
                    || (id == "default" && e["slot"] == "change")
            });
            errors.count()
        });
        let _ = std::fs::remove_dir_all(root);
        failed
    };
    // The same person's ONVO login and a family member's: their cars and orders are read as well.
    let more_logins = async {
        let (root, config, state) = two_cars("NIO_DRIVE_TRACKING=1\n");
        for (brand, profile, car) in [
            (nio_auth::Brand::Onvo, config.profile.as_str(), "vehicle-3"),
            (nio_auth::Brand::Nio, "family", "vehicle-4"),
        ] {
            let mut core = state.core.lock().unwrap();
            let mut account = core.session.accounts()[0].clone();
            account.login.brand = brand;
            account.login.profile = profile.into();
            account.login.cars.truncate(1);
            account.login.cars[0].id = car.into();
            account.login.vehicle_id = Some(car.into());
            core.session.persist(Some(account)).unwrap();
        }
        let profiles = root.join("data/profiles");
        let cars = [
            profiles.join(&config.profile).join("vehicle-3"),
            profiles.join("family/vehicle-4"),
        ];
        let cancel = Arc::new(AtomicBool::new(false));
        let scheduler = tokio::spawn(run_scheduler(config, state, cancel.clone()));
        tokio::time::sleep(Duration::from_secs(17)).await;
        cancel.store(true, Ordering::Relaxed);
        let _ = tokio::time::timeout(Duration::from_secs(8), scheduler).await;
        let failed = cars.map(|dir| {
            let logs = nio_mated::fetch_log::read_logs(&dir);
            ["vehicle", "change"].map(|slot| {
                let failed = |e: &&Value| e["slot"] == slot && e["level"] == "error";
                logs.iter().filter(failed).count()
            })
        });
        let _ = std::fs::remove_dir_all(root);
        failed
    };
    let (on, off, unchosen, paused, paused_selected, more) = tokio::join!(
        attempts("NIO_DRIVE_TRACKING=1\n", true),
        attempts("NIO_DRIVE_TRACKING=0\n", true),
        attempts("NIO_DRIVE_TRACKING=0\n", false),
        attempts("NIO_PAUSED_CARS=vehicle-2\n", true),
        attempts("NIO_PAUSED_CARS=\"gone, vehicle-1\"\n", true),
        more_logins
    );
    assert_eq!(more, [[1, 1], [1, 1]]);
    assert_eq!((on, off, unchosen), ([1, 1, 0], [1, 0, 0], [0, 0, 0]));
    assert_eq!((paused, paused_selected), ([1, 0, 0], [0, 1, 0]));
}

#[tokio::test]
async fn a_car_handed_to_another_account_goes_on_with_its_trips_and_files() {
    let root = std::env::temp_dir().join(format!("nio-handed-{}", nio_auth::random_uuid()));
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let account = |profile: &str, cars: Value| -> nio_auth::SavedAccount {
        let mut saved = vectors["shapes"]["savedAccount"].clone();
        saved["login"]["profile"] = json!(profile);
        saved["login"]["userId"] = json!(profile);
        saved["login"]["vehicleId"] = cars[0]["id"].clone();
        saved["login"]["cars"] = cars;
        saved["login"]["expiresAt"] = Value::Null;
        serde_json::from_value(saved).unwrap()
    };
    let config = DaemonConfig {
        port: 0,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
    };
    let es6 = json!([{"id": "es6", "name": "ES6"}]);
    let state = nio_mated::build_daemon_state(&config).unwrap();
    let persist = |account| {
        let mut core = state.core.lock().unwrap();
        core.session.persist(Some(account)).unwrap();
    };
    let poll = async |at: i64, soc: i64| {
        let transport = Widget {
            body: json!({"result_code": "success", "data": {"status": {
                "vehicle_id": "es6",
                "soc_status": {"soc": soc, "remaining_range": 300, "sample_time": at},
                "exterior_status": {"mileage": 20000, "vehicle_state": 2},
                "position_status": {"latitude": 31.2, "longitude": 121.5}
            }}}),
            paths: Mutex::default(),
        };
        let car = CarPoll {
            vehicle_id: Some("es6".into()),
            log_success: true,
            try_status: true,
        };
        let polled = poll_car(&config, &state, &transport, &mut NoRenewer, &car).await;
        polled.unwrap();
    };
    persist(account("me", es6.clone()));
    poll(1_790_000_000, 80).await;

    // NIO lists it for the family now, and not for me any more.
    persist(account("me", json!([])));
    persist(account("family", es6));
    poll(1_790_000_600, 70).await;

    let store = nio_store::Store::open_data_dir(&root.join("data/data")).unwrap();
    let samples = |profile: &str| -> i64 {
        let sql = "SELECT COUNT(*) FROM positions WHERE profile = ?1 AND vehicle_id = 'es6'";
        let rows = store
            .connection()
            .query_row(sql, [profile], |row| row.get(0));
        rows.unwrap()
    };
    assert_eq!((samples("me"), samples("family")), (2, 0));
    let profiles = root.join("data/profiles");
    assert!(profiles.join("me/es6/vehicle.json").exists());
    assert!(!profiles.join("family/es6/vehicle.json").exists());
    let core = state.core.lock().unwrap();
    let shown = core
        .session
        .public_state(Some(&nio_auth::vehicle_key("me", "es6")));
    let reading = &shown["session"]["verification"]["reading"];
    assert_eq!(reading["soc"], 70.0, "{shown}");
    drop(core);
    std::fs::remove_dir_all(root).unwrap();
}
