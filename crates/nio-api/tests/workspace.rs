use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_core::{VehicleLogPosition, DEFAULT_USABLE_KWH};
use nio_store::Store;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const PROFILE: &str = "c6c289e49e9c05b214586038";
const VEHICLE: &str = "vehicle-1";
const KEY: &str = "55a9ba452fda01959a6639e7";

fn temp_root() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nio-api-ws-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(dir.join("web")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("web/index.html"), "ok").unwrap();
    dir
}

fn account() -> nio_auth::SavedAccount {
    let vectors: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/session/vectors.json"),
        )
        .unwrap(),
    )
    .unwrap();
    serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap()
}

fn pos(ts: i64, lat: f64, lng: f64, soc: f64, mileage: f64, state: f64) -> VehicleLogPosition {
    VehicleLogPosition {
        profile: Some(PROFILE.into()),
        vehicle_id: VEHICLE.into(),
        ts,
        lat: Some(lat),
        lng: Some(lng),
        soc: Some(soc),
        range_km: Some(300.0),
        actual_range_km: None,
        mileage: Some(mileage),
        vehicle_state: Some(state),
        charge_state: Some(0.0),
        charging_power_w: None,
        inside_temp: None,
        outside_temp: None,
        software_version: None,
    }
}

fn app_with_store() -> (axum::Router, std::path::PathBuf) {
    let root = temp_root();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let _ = DEFAULT_USABLE_KWH;
    // One drive window.
    store
        .record_vehicle_log(&pos(1_700_000_000_000, 31.2, 121.4, 80.0, 1000.0, 1.0))
        .unwrap();
    store
        .record_vehicle_log(&pos(1_700_000_060_000, 31.21, 121.41, 79.0, 1002.0, 1.0))
        .unwrap();
    store
        .record_vehicle_log(&pos(1_700_000_600_000, 31.21, 121.41, 79.0, 1002.0, 0.0))
        .unwrap();
    let state = build_state(
        SessionCore::memory(Some(account())),
        "",
        Arc::new(StoreWorkspace::new(store, PROFILE, VEHICLE)),
        root.join("web"),
        root.join("data"),
    );
    (router(state), root)
}

fn req(method: &str, uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:17861")
        .header("x-vehicle", KEY)
        .header("origin", "http://127.0.0.1:17861")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn json_of(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn store_workspace_serves_core_routes() {
    let (app, root) = app_with_store();

    let res = app
        .clone()
        .oneshot(req("GET", "/api/drives", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_of(res).await;
    assert_eq!(body["ok"], true);
    let drive_id = body["drives"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(body["drives"].as_array().unwrap().len(), 1);

    let res = app
        .clone()
        .oneshot(req("GET", &format!("/api/drives/{drive_id}"), ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let detail = json_of(res).await;
    assert_eq!(detail["drive"]["id"], drive_id);
    assert!(detail["positions"].as_array().unwrap().len() >= 2);

    // Several drives at once. Leaving out the category must not clear it.
    let label = |body: String| app.clone().oneshot(req("PUT", "/api/drives/labels", &body));
    let res = label(format!(r#"{{"ids":["{drive_id}"],"category":"Work"}}"#));
    assert_eq!(json_of(res.await.unwrap()).await["saved"], 1);
    let res = label(format!(r#"{{"ids":["{drive_id}"]}}"#)).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = app.clone().oneshot(req("GET", "/api/drives", "")).await;
    assert_eq!(json_of(res.unwrap()).await["drives"][0]["category"], "Work");

    let res = app
        .clone()
        .oneshot(req("GET", "/api/vehicle-states", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(json_of(res).await["states"].is_array());

    let res = app
        .clone()
        .oneshot(req("GET", "/api/analytics", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_of(res).await["summary"]["profile"], PROFILE);

    let res = app
        .clone()
        .oneshot(req("GET", "/api/energy-summary", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_of(res).await["ok"], true);

    let res = app
        .clone()
        .oneshot(req("GET", "/api/energy-summary?kind=bad", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .clone()
        .oneshot(req("GET", "/api/energy-sessions?limit=abc", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .clone()
        .oneshot(req(
            "PUT",
            "/api/car-settings",
            r#"{"usableKwh":75.5,"lfpBattery":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_of(res).await;
    assert_eq!(body["settings"]["usableKwh"], 75.5);
    assert_eq!(body["settings"]["lfpBattery"], true);
    let res = app
        .clone()
        .oneshot(req("GET", "/api/car-settings", ""))
        .await
        .unwrap();
    assert_eq!(json_of(res).await["settings"]["usableKwh"], 75.5);

    let res = app
        .clone()
        .oneshot(req(
            "PUT",
            "/api/global-settings",
            r#"{"unitOfLength":"mi","themeMode":"dark"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_of(res).await;
    assert_eq!(body["settings"]["unitOfLength"], "mi");
    assert_eq!(body["settings"]["themeMode"], "dark");

    let res = app
        .clone()
        .oneshot(req(
            "POST",
            "/api/geofences",
            r#"{"name":"Home","lat":31.2,"lng":121.4,"radiusM":100,"costPerKwh":0.5}"#,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = json_of(res).await;
    assert_eq!(created["geofence"]["name"], "Home");
    let res = app
        .clone()
        .oneshot(req("GET", "/api/geofences", ""))
        .await
        .unwrap();
    assert_eq!(json_of(res).await["geofences"].as_array().unwrap().len(), 1);

    let res = app
        .clone()
        .oneshot(req("POST", "/api/geofences", r#"{"name":"bad"}"#))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .clone()
        .oneshot(req("GET", "/api/unknown", ""))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn editing_or_deleting_a_geofence_reprices_the_sessions_inside_it() {
    let root = temp_root();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    store
        .connection()
        .execute(
            "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, lat, lng,
                energy_kwh, created_at, updated_at)
             VALUES ('c1', 'p', 'v', 'charge', 'positions', 1, 31.2, 121.5, 10, 0, 0)",
            [],
        )
        .unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name": "Home", "lat": 31.2, "lng": 121.5, "radiusM": 100, "costPerKwh": 0.5, "notes": "a"
    }))
    .unwrap();
    store.create_geofence("p", "v", &input, "g1", 1).unwrap();
    let cost = || {
        store
            .get_energy_session("p", "v", "c1")
            .unwrap()
            .unwrap()
            .session
            .cost
    };
    assert_eq!(cost(), Some(5.0));

    let patch = |value: Value| value.as_object().unwrap().clone();
    let raised = patch(serde_json::json!({"costPerKwh": 0.8, "notes": null}));
    let fence = store
        .update_geofence("p", "v", "g1", &raised, 2)
        .unwrap()
        .unwrap();
    assert_eq!((fence.name.as_str(), fence.notes), ("Home", None));
    assert_eq!(cost(), Some(8.0));
    // The session started at 1970-01-01 08:00 in Shanghai, inside the cheaper period.
    let tariffs = patch(serde_json::json!({"tariffs": [
        {"costPerKwh": 0.9, "periods": [{"days": "all", "start": "07:00", "end": "09:00", "costPerKwh": 0.3}]},
        {"from": "2026-01-01", "costPerKwh": 5, "periods": []}
    ]}));
    store
        .update_geofence("p", "v", "g1", &tariffs, 2)
        .unwrap()
        .unwrap();
    assert_eq!(cost(), Some(3.0));
    assert_eq!(store.list_geofences("p", "v").unwrap()[0].tariffs.len(), 2);
    let cleared = patch(serde_json::json!({"tariffs": []}));
    store.update_geofence("p", "v", "g1", &cleared, 2).unwrap();
    assert_eq!(cost(), Some(8.0));
    let invalid = patch(serde_json::json!({"radiusM": -1}));
    assert!(store.update_geofence("p", "v", "g1", &invalid, 3).is_err());
    // Another car cannot touch it.
    assert!(store
        .update_geofence("p", "other", "g1", &raised, 3)
        .unwrap()
        .is_none());
    assert!(!store.delete_geofence("p", "other", "g1", 3).unwrap());

    assert!(store.delete_geofence("p", "v", "g1", 4).unwrap());
    assert_eq!(cost(), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn statistics_and_swap_costs_can_cover_every_car_of_the_account() {
    let root = temp_root();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    for (id, vehicle) in [("1", "a"), ("2", "a"), ("3", "sold")] {
        store
            .connection()
            .execute(
                "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, cost,
                    created_at, updated_at) VALUES (?1, 'p', ?2, 'swap', 'swap_order', 1, 80, 0, 0)",
                [id, vehicle],
            )
            .unwrap();
    }
    let car = |id: &str, name: &str| nio_auth::NioCar {
        id: id.into(),
        name: name.into(),
        model: None,
        image: None,
    };
    let handler = StoreWorkspace::new(store, "p", "a");
    let ask = |path: &str, limited: bool| {
        let answer = handler.serve(WorkspaceRequest {
            method: "GET".into(),
            path: path.into(),
            query: "vehicles=all".into(),
            headers: vec![],
            body: vec![],
            scope: Some(WorkspaceScope {
                profile: "p".into(),
                vehicle_id: Some("a".into()),
                cars: vec![car("new", "ET5"), car("a", "ES6")],
                limited,
                ..Default::default()
            }),
        });
        async move { serde_json::from_slice::<Value>(&answer.await.body).unwrap() }
    };
    let body = ask("/api/statistics", false).await;
    let vehicles: Vec<_> = body["vehicles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let swaps = v["statistics"]["months"][0]["swapCount"].as_i64();
            (v["name"].as_str(), v["selected"] == true, swaps)
        })
        .collect();
    assert_eq!(
        vehicles,
        [
            (Some("ET5"), false, None),
            (Some("ES6"), true, Some(2)),
            (None, false, Some(1)),
        ]
    );
    let swap = serde_json::json!({"cost": 80.0, "saved": null, "benefit": false});
    let entry = |name: Option<&str>, selected: bool, count: usize| {
        let swaps = vec![swap.clone(); count];
        serde_json::json!({"name": name, "model": null, "selected": selected, "swaps": swaps})
    };
    let mut cars = vec![
        entry(Some("ET5"), false, 0),
        entry(Some("ES6"), true, 2),
        entry(None, false, 1),
    ];
    // Not in the account, so the pages can say so and leave it out.
    cars[2]["listed"] = false.into();
    cars[2]["key"] = nio_auth::vehicle_key("p", "sold").into();
    cars[2]["leftOut"] = false.into();
    let costs = ask("/api/swap-archive", false).await;
    assert_eq!(costs["vehicles"], Value::from(cars.clone()));
    // A visitor only sees the cars that were shared.
    cars.pop();
    let costs = ask("/api/swap-archive", true).await;
    assert_eq!(costs["vehicles"], Value::from(cars));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_battery_page_knows_a_swap_that_was_only_just_ordered() {
    let root = temp_root();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let swap = serde_json::json!({
        "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "a", "priceCash": "90",
        "createTime": 1_772_337_600, "orderStatus": "100", "orderStatusName": "已完成",
        "resourceAddress": "城北体育中心",
    });
    store.record_orders_to_db("p", &[swap], 1).unwrap();
    let response = StoreWorkspace::new(store, "p", "a")
        .serve(WorkspaceRequest {
            method: "GET".into(),
            path: "/api/battery".into(),
            query: String::new(),
            headers: vec![],
            body: vec![],
            scope: None,
        })
        .await;
    let body: Value = serde_json::from_slice(&response.body).unwrap();
    assert!(body["battery"]["swappedAt"].is_i64(), "{body}");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_swap_covered_by_a_benefit_shows_its_full_price_but_is_not_counted_as_spent() {
    let root = temp_root();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let swap = |number: &str, price: &str| {
        serde_json::json!({
            "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "a",
            "priceCash": price, "createTime": 1_772_337_600, "orderStatus": "100",
            "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
        })
    };
    let orders = [swap("1", "127.89"), swap("2", "90"), swap("3", "80")];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    for (number, paid, by, benefit) in [
        ("1", 0.0, "终身免费换电权益", true),
        ("2", 50.0, "加电补贴", false),
    ] {
        let payment = nio_store::swap_payments::SwapPayment {
            paid,
            covered_by: Some(by.into()),
            benefit,
        };
        store.save_payment("p", number, Some(payment), 1).unwrap();
    }
    let handler = StoreWorkspace::new(store, "p", "a");
    let ask = |path: &str| {
        let answer = handler.serve(WorkspaceRequest {
            method: "GET".into(),
            path: path.into(),
            query: String::new(),
            headers: vec![],
            body: vec![],
            scope: None,
        });
        async move { serde_json::from_slice::<Value>(&answer.await.body).unwrap() }
    };
    let list = ask("/api/energy-sessions").await;
    let sessions = list["sessions"].as_array().unwrap();
    let seen: Vec<_> = sessions
        .iter()
        .map(|s| (&s["cost"], &s["discount"]))
        .collect();
    let covered = |price: f64, by: &str, benefit: bool| serde_json::json!({"price": price, "coveredBy": by, "benefit": benefit});
    let (free, partly) = (
        covered(127.89, "终身免费换电权益", true),
        covered(90.0, "加电补贴", false),
    );
    let paid = [0.0, 50.0, 80.0].map(Value::from);
    assert_eq!(
        seen,
        [
            (&paid[0], &free),
            (&paid[1], &partly),
            (&paid[2], &Value::Null)
        ]
    );
    let one = ask("/api/energy-sessions/swap:p:a:1").await;
    assert_eq!(one["session"]["discount"], free);
    let summary = ask("/api/energy-summary").await;
    assert_eq!(summary["summary"]["swapCost"], 130.0);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn energy_uses_the_archived_swap_reading_and_counts_free_swaps_in_the_average() {
    use nio_store::swap_readings::{Charge, SwapReading};

    let (app, root) = app_with_store();
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    let at = 1_780_000_000_000_i64;
    // Both samples of the free swap were taken while waiting in line.
    store
        .connection()
        .execute(
            "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                start_soc, end_soc, energy_kwh, cost, order_no, created_at, updated_at) VALUES
             ('free', ?1, ?2, 'swap', 'swap_order', ?3, 95, 95, NULL, 0, '1', 0, 0),
             ('unknown', ?1, ?2, 'swap', 'swap_order', ?3 - 86400000, NULL, NULL, NULL, 80, '2', 0, 0),
             ('charge', ?1, ?2, 'charge', 'positions', ?3 - 172800000, 30, 55, 25, 20, NULL, 0, 0)",
            (PROFILE, VEHICLE, at),
        )
        .unwrap();
    // The larger battery holds more energy at a lower percentage.
    let reading = SwapReading {
        before: Charge {
            soc: 96.0,
            kwh: 72.0,
        },
        after: Charge {
            soc: 87.0,
            kwh: 87.0,
        },
        odometer_km: 5000.0,
        arrival: Default::default(),
    };
    store
        .save_swap_reading(PROFILE, VEHICLE, at, Some(reading), at)
        .unwrap();
    drop(store);

    let ask = |method, path, body| {
        let response = app.clone().oneshot(req(method, path, body));
        async move { json_of(response.await.unwrap()).await }
    };
    let list = ask("GET", "/api/energy-sessions", "").await;
    let one = ask("GET", "/api/energy-sessions/free", "").await;
    let summary = ask("GET", "/api/energy-summary", "").await;
    let total = &summary["summary"];
    assert_eq!(total["monthly"][0]["swapEnergyKwh"], 15.0);
    assert_eq!(total["energyKwh"], 40.0);
    assert_eq!(total["cost"], 100.0);
    // Only the free swap and the charge have both figures: (0 + 20) / (15 + 25).
    assert_eq!(total["avgCostPerKwh"], 0.5);
    let swaps = ask("GET", "/api/energy-summary?kind=swap", "").await;
    assert_eq!(swaps["summary"]["avgCostPerKwh"], 0.0);

    let edit = ask("PUT", "/api/energy-sessions/free/cost", r#"{"cost":10}"#).await;
    assert_eq!(edit["session"]["cost"], 10.0);
    let edited = ask("GET", "/api/energy-summary", "").await;
    assert_eq!(edited["summary"]["avgCostPerKwh"], 0.75);
    for swap in [&list["sessions"][0], &one["session"], &edit["session"]] {
        assert_eq!(swap["source"], "swap_order");
        assert_eq!(swap["energySource"], "trips");
        assert_eq!(swap["startSoc"], 96.0);
        assert_eq!(swap["endSoc"], 87.0);
        assert_eq!(swap["energyKwh"], 15.0);
    }

    // The order arrives later, with a different gain. The other swap has no trips at all.
    let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
    store
        .save_swap_detail(PROFILE, "1", None, Some(18.0), at)
        .unwrap();
    store
        .save_swap_detail(PROFILE, "2", None, Some(62.0), at)
        .unwrap();
    drop(store);
    let list = ask("GET", "/api/energy-sessions?kind=swap", "").await;
    let one = ask("GET", "/api/energy-sessions/free", "").await;
    assert_eq!(one["session"]["cost"], 10.0);
    let edit = ask("PUT", "/api/energy-sessions/free/cost", r#"{"cost":0}"#).await;
    let archive = ask("GET", "/api/swap-archive", "").await;
    let swaps = &archive["archive"]["swaps"];
    for swap in [&list["sessions"][0], &one["session"], &edit["session"]] {
        assert_eq!(swap["energySource"], "order");
        assert_eq!(swap["energyKwh"], 18.0);
        assert_eq!(swap["startSoc"], 96.0);
        assert_eq!(swap["endSoc"], 87.0);
    }
    assert_eq!(swaps[1]["reading"], serde_json::json!(reading));
    assert_eq!(swaps[1]["energyKwh"], 18.0);
    assert_eq!(swaps[1]["energySource"], "order");
    assert!(swaps[0]["reading"].is_null());
    for swap in [&swaps[0], &list["sessions"][1]] {
        assert_eq!(swap["energyKwh"], 62.0);
        assert_eq!(swap["energySource"], "order");
    }
    let summary = ask("GET", "/api/energy-summary?kind=swap", "").await;
    let total = &summary["summary"];
    assert_eq!(total["monthly"][0]["swapEnergyKwh"], 80.0);
    assert_eq!(total["energyKwh"], 80.0);
    assert_eq!(total["avgCostPerKwh"], 1.0);
    std::fs::remove_dir_all(root).unwrap();
}
