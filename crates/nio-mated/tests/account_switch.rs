//! The daemon often starts before anyone signs in. Requests must follow the signed-in
//! account and selected car, not whatever was active at startup.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_mated::DaemonConfig;
use serde_json::{json, Value};
use tower::ServiceExt;

const T0: i64 = 1_700_000_000_000;

fn account(vehicle: &str) -> nio_auth::SavedAccount {
    let vectors: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join("session")
                .join("vectors.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut account: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    account.login.vehicle_id = Some(vehicle.to_string());
    account
}

#[tokio::test]
async fn requests_follow_the_signed_in_account_and_selected_car_without_a_restart() {
    let root = std::env::temp_dir().join(format!("nio-switch-{}", nio_auth::random_uuid()));
    for dir in ["data", "keys", "web"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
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
    let state = nio_mated::build_daemon_state(&config).unwrap();
    let app = nio_api::router(state.clone());

    // Car v1 has recorded data; car v2 has none.
    let profile = account("v1").login.profile;
    let db = root.join("data").join("data");
    let store = nio_store::Store::open_data_dir(&db).unwrap();
    for minute in [0, 30] {
        let ts = T0 + minute * 60_000;
        let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
            "vehicle_id": "v1",
            "soc_status": {"soc": 80, "remaining_range": 400, "sample_time": ts},
            "exterior_status": {"mileage": 1000, "vehicle_state": 0},
            "position_status": {"latitude": 31.2, "longitude": 121.5}
        }}});
        nio_mated::persist::persist_vehicle(
            &store,
            &root.join("scratch"),
            &profile,
            "v1",
            &payload,
            "status",
            ts,
        )
        .unwrap();
    }

    let get = |path: &'static str, vehicle: &'static str| {
        let (app, state, profile) = (app.clone(), state.clone(), profile.clone());
        async move {
            let signed_in = Some(account(vehicle));
            state
                .core
                .lock()
                .unwrap()
                .session
                .persist(signed_in)
                .unwrap();
            let request = Request::builder()
                .uri(path)
                .header("host", "localhost:17861")
                .header("x-vehicle", nio_auth::vehicle_key(&profile, vehicle))
                .body(Body::empty())
                .unwrap();
            let res = app.oneshot(request).await.unwrap();
            assert_eq!(res.status(), 200, "{path}");
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };

    let states = get("/api/vehicle-states", "v1").await;
    assert!(
        !states["states"].as_array().unwrap().is_empty(),
        "v1's data"
    );
    let states = get("/api/vehicle-states", "v2").await;
    assert_eq!(states["states"], json!([]), "v2 must not show v1's data");

    // Settings are saved where the pollers read them.
    let shown = get("/api/config", "v1").await;
    let expected = root
        .join("data")
        .join("profiles")
        .join(&profile)
        .join("config.env");
    assert_eq!(shown["path"], json!(expected.to_string_lossy()));

    // A paused car is marked in the list the pages show.
    std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::fs::write(&expected, "NIO_PAUSED_CARS=v2\n").unwrap();
    {
        let mut two = account("v1");
        let cars = json!([{"id": "v1", "name": "A"}, {"id": "v2", "name": "B"}]);
        two.login.cars = serde_json::from_value(cars).unwrap();
        state
            .core
            .lock()
            .unwrap()
            .session
            .persist(Some(two))
            .unwrap();
    }
    let request = Request::builder()
        .uri("/api/session")
        .header("host", "localhost:17861");
    let res = app.oneshot(request.body(Body::empty()).unwrap()).await;
    let bytes = res.unwrap().into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let paused = |i: usize| body["session"]["vehicles"][i]["paused"].clone();
    assert_eq!((paused(0), paused(1)), (Value::Null, json!(true)));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_login_saved_without_car_pictures_reads_the_vehicle_list_at_startup() {
    let root = std::env::temp_dir().join(format!("nio-pictures-{}", nio_auth::random_uuid()));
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
    let next_check = |image: Option<&str>| {
        for dir in [&config.data_dir, &config.keys_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut saved = account("v1");
        saved.next_at = T0;
        saved.login.cars = vec![nio_auth::NioCar {
            id: "v1".into(),
            name: "ES9".into(),
            model: None,
            image: image.map(str::to_string),
        }];
        let store = nio_auth::DockerAccountStore::open(
            config.data_dir.join("session.enc"),
            config.keys_dir.join("session.key"),
        );
        store.unwrap().write(Some(&saved)).unwrap();
        let state = nio_mated::build_daemon_state(&config).unwrap();
        let core = state.core.lock().unwrap();
        core.session.account().unwrap().next_at
    };
    assert_eq!(next_check(None), 0);
    assert_eq!(next_check(Some("https://cdn-app.nio.com/a.png")), T0);
    std::fs::remove_dir_all(root).unwrap();
}
