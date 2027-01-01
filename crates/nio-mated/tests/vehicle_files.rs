use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::persist::{persist_vehicle, split_shared_vehicle_files};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const T0: i64 = 1_700_000_000_000;

fn temp_db() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nio-files-{}", nio_auth::random_uuid()));
    let db = root.join("data");
    std::fs::create_dir_all(&db).unwrap();
    (root, db)
}

fn poll(store: &Store, dir: &Path, vehicle: &str, soc: i64, minute: i64) {
    let ts = T0 + minute * 60_000;
    let payload = json!({"result_code": "success", "data": {"vehicle_id": vehicle, "status": {
        "vehicle_id": vehicle,
        "soc_status": {"soc": soc, "remaining_range": 400, "remaining_actual_range": 350, "sample_time": ts},
        "exterior_status": {"mileage": 1000 + minute, "vehicle_state": 0},
        "position_status": {"latitude": 31.2, "longitude": 121.5}
    }}});
    persist_vehicle(store, dir, "p1", vehicle, &payload, "status", ts).unwrap();
}

async fn get(ws: &DaemonWorkspace, path: &str, vehicle: &str) -> (u16, Value) {
    let scope = WorkspaceScope {
        profile: "p1".into(),
        vehicle_id: Some(vehicle.into()),
        cars: vec![],
        login: None,
        ..Default::default()
    };
    let res = ws
        .serve(WorkspaceRequest {
            method: "GET".into(),
            path: path.into(),
            query: String::new(),
            headers: vec![],
            body: vec![],
            scope: Some(scope),
        })
        .await;
    (res.status, serde_json::from_slice(&res.body).unwrap())
}

fn soc(vehicle_json: &Value) -> &Value {
    &vehicle_json["data"]["status"]["soc_status"]["soc"]
}

#[tokio::test]
async fn shared_files_are_split_so_each_vehicle_sees_only_its_own_data() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let v1_dir = nio_mated::vehicle_extra::resolve_extra_data_dir(&db, "p1", Some("v1"));
    std::fs::create_dir_all(&v1_dir).unwrap();
    // v1 already has an older history of its own; later polls of both cars went to the root.
    poll(&store, &v1_dir, "v1", 90, 0);
    poll(&store, &db, "v1", 80, 10);
    poll(&store, &db, "v2", 55, 20);
    poll(&store, &db, "v1", 70, 30);

    split_shared_vehicle_files(&store, &db).unwrap();
    split_shared_vehicle_files(&store, &db).unwrap();

    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p1", "v1")),
        root.join("config.env"),
        root.join("card-layout.json"),
        db.clone(),
    );
    let socs = |history: &Value| -> Vec<i64> {
        let points = history.as_array().unwrap().iter();
        points.map(|p| p["soc"].as_f64().unwrap() as i64).collect()
    };
    let (_, history) = get(&ws, "/data/history.json", "v1").await;
    assert_eq!(socs(&history), [90, 80, 70]);
    let (_, history) = get(&ws, "/data/history.json", "v2").await;
    assert_eq!(socs(&history), [55]);

    let (_, vehicle) = get(&ws, "/data/vehicle.json", "v1").await;
    assert_eq!(soc(&vehicle), 70);
    let (_, tray) = get(&ws, "/api/tray", "v1").await;
    assert_eq!(tray["vehicle"]["soc"], 70);
    // v2 has no current snapshot yet: report that instead of showing v1's.
    assert_eq!(get(&ws, "/data/vehicle.json", "v2").await.0, 404);

    let (_, backup) = get(&ws, "/api/backup", "v1").await;
    assert_eq!(soc(&backup["files"]["vehicle.json"]), 70);

    let kept = db.join("shared-vehicle-backup");
    for name in ["vehicle.json", "history.json", "last-fetch.json"] {
        assert!(!db.join(name).exists());
        assert!(kept.join(name).exists(), "{name} must be kept");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shared_files_that_cannot_be_attributed_stay_where_they_are() {
    let (root, db) = temp_db();
    let other = Store::open_file(&root.join("other.db")).unwrap();
    poll(&other, &db, "v1", 80, 10);
    let before = std::fs::read(db.join("history.json")).unwrap();

    let store = Store::open_data_dir(&db).unwrap();
    split_shared_vehicle_files(&store, &db).unwrap();

    assert_eq!(std::fs::read(db.join("history.json")).unwrap(), before);
    assert!(!db.join("shared-vehicle-backup").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_backup_brings_trips_charges_and_places_to_a_new_installation() {
    let open = || {
        let (root, db) = temp_db();
        let store = Arc::new(StoreWorkspace::new(
            Store::open_data_dir(&db).unwrap(),
            "p1",
            "v1",
        ));
        let ws = DaemonWorkspace::new(
            store,
            root.join("p/p/p/config.env"),
            root.join("layout.json"),
        );
        (root, Store::open_data_dir(&db).unwrap(), ws)
    };
    let (old_root, old, old_ws) = open();
    // Half an hour of driving, then an hour of charging.
    for minute in (0..=90).step_by(5) {
        let driving = minute <= 30;
        let km = minute.min(30) as f64;
        old.record_vehicle_log(&nio_core::VehicleLogPosition {
            profile: Some("p1".into()),
            vehicle_id: "v1".into(),
            ts: T0 + minute * 60_000,
            lat: Some(31.0 + km / 100.0),
            lng: Some(121.5),
            soc: Some(if driving {
                60.0 - km / 3.0
            } else {
                20.0 + minute as f64 / 2.0
            }),
            range_km: Some(300.0),
            actual_range_km: Some(280.0),
            mileage: Some(1000.0 + km),
            vehicle_state: Some(if driving { 1.0 } else { 3.0 }),
            charge_state: Some(if driving { 0.0 } else { 1.0 }),
            charging_power_w: Some(if driving { 0.0 } else { 7000.0 }),
            inside_temp: None,
            outside_temp: None,
            software_version: Some("1.0".into()),
        })
        .unwrap();
    }
    let later = T0 + 120 * 60_000;
    let fence = serde_json::from_value(json!({
        "name": "家", "lat": 31.3, "lng": 121.5, "radiusM": 200, "costPerKwh": 0.5, "notify": true,
    }))
    .unwrap();
    old.create_geofence("p1", "v1", &fence, "home", later)
        .unwrap();
    old.sync_energy_from_positions("p1", "v1", None, later)
        .unwrap();
    let charge = old.list_energy_sessions("p1", "v1", None).unwrap().sessions[0]
        .id
        .clone();
    old.override_energy_cost("p1", "v1", &charge, Some(12.5), None, later)
        .unwrap();
    let journey = json!([{"id": "j", "name": "周末", "from": "2023-11-14", "to": "2023-11-15"}]);
    let journeys = serde_json::from_value(journey).unwrap();
    old.save_journeys("p1", "v1", journeys, later).unwrap();
    old.save_parking_spot("p1", "v1", "B2-101", None, later)
        .unwrap();

    let send = |ws: &DaemonWorkspace, vehicle: &str, body: &Value| {
        ws.serve(WorkspaceRequest {
            method: "POST".into(),
            path: "/api/backup".into(),
            query: String::new(),
            headers: vec![],
            body: body.to_string().into_bytes(),
            scope: Some(WorkspaceScope {
                profile: "p1".into(),
                vehicle_id: Some(vehicle.into()),
                // Both are in the account, so neither is taken for a car that was sold.
                cars: serde_json::from_value(json!([
                    {"id": "v1", "name": "A"}, {"id": "v2", "name": "B"}
                ]))
                .unwrap(),
                login: None,
                ..Default::default()
            }),
        })
    };
    let (status, backup) = get(&old_ws, "/api/backup", "v1").await;
    assert_eq!(status, 200);
    let (new_root, new, new_ws) = open();
    let refused = send(&new_ws, "v2", &backup).await;
    assert_eq!(refused.status, 400, "a backup of another car");
    assert!(new.list_drives("p1", "v2", None).unwrap().is_empty());

    assert_eq!(send(&new_ws, "v1", &backup).await.status, 200);
    for path in [
        "/api/drives",
        "/api/geofences",
        "/api/journeys",
        "/api/parking-spot",
        "/api/battery",
    ] {
        let before = get(&old_ws, path, "v1").await.1;
        assert_eq!(get(&new_ws, path, "v1").await.1, before, "{path}");
    }
    assert_eq!(new.list_drives("p1", "v1", None).unwrap().len(), 1);
    let charges = |store: &Store| {
        store
            .list_energy_sessions("p1", "v1", None)
            .unwrap()
            .sessions
    };
    assert_eq!(charges(&new).len(), 1);
    assert_eq!(charges(&new)[0].cost, Some(12.5));
    assert_eq!(charges(&new), charges(&old));
    for root in [old_root, new_root] {
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn charging_details_outlive_the_raw_snapshots() {
    let (root, db) = temp_db();
    {
        // A database from before the column existed.
        let old = Store::open_data_dir(&db).unwrap();
        let drop = "ALTER TABLE positions DROP COLUMN details";
        old.connection().execute_batch(drop).unwrap();
    }
    let store = Store::open_data_dir(&db).unwrap();
    let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
        "soc_status": {"soc": 60, "remaining_range": 300, "charge_state": 1, "charging_power": 7000,
            "charging_voltage": 381.5, "charging_current": 18.5, "sample_time": T0},
        "exterior_status": {"mileage": 1000, "vehicle_state": 2},
        "position_status": {"latitude": 31.2, "longitude": 121.5},
        "offcar_mode_status": {"defender_mode": 2},
        "lv_batt_status": {"lv_batt_soc_fr": 88}
    }}});
    persist_vehicle(&store, &root.join("v1"), "p1", "v1", &payload, "status", T0).unwrap();
    store
        .prune_vehicle_snapshots(T0 + 100 * 86_400_000)
        .unwrap();
    let count = |sql: &str| -> i64 {
        let db = store.connection();
        db.query_row(sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!(count("SELECT COUNT(*) FROM vehicle_snapshots"), 0);
    let kept = "SELECT COUNT(*) FROM positions WHERE json_extract(details, '$.voltage') = 381.5
        AND json_extract(details, '$.current') = 18.5 AND json_extract(details, '$.defender') = 2
        AND json_extract(details, '$.lvFront') = 88";
    assert_eq!(count(kept), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn power_given_to_devices_is_kept_only_while_there_is_some() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let read = |minute: i64, camping: i64, soc: Value| {
        let ts = T0 + minute * 60_000;
        let mut status =
            json!({"soc": 60, "remaining_range": 300, "charge_state": 0, "sample_time": ts});
        let fields = soc.as_object().unwrap().clone();
        status.as_object_mut().unwrap().extend(fields);
        let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
            "soc_status": status,
            "exterior_status": {"mileage": 1000, "vehicle_state": 2},
            "position_status": {"latitude": 31.2, "longitude": 121.5, "sample_time": ts},
            "offcar_mode_status": {"camping_mode": camping},
        }}});
        persist_vehicle(&store, &root.join("v1"), "p1", "v1", &payload, "status", ts).unwrap();
    };
    read(0, 0, json!({"v2l_status": 1.0, "v2l_dischrg_pwr": 1200.0}));
    // Firefly reports no status, but what it counted itself.
    read(
        30,
        1,
        json!({"v2l_dischrg_pwr": 1200.0, "v2l_dischrg_voltage": 220.0, "v2l_dischrg_current": 5.0, "v2l_dischrg_cns": 0.6}),
    );
    read(60, 1, json!({"v2l_status": 0, "v2l_dischrg_pwr": 0.0}));
    read(90, 0, json!({}));
    let kept = |column: &str| -> i64 {
        let sql =
            format!("SELECT COUNT(*) FROM positions WHERE details ->> '$.{column}' IS NOT NULL");
        let db = store.connection();
        db.query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!((kept("v2l"), kept("v2lPower")), (1, 2));
    assert_eq!((kept("v2lVoltage"), kept("v2lKwh")), (1, 1));
    let records = store.camping_records("p1", "v1").unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        (records[0].discharge_minutes, records[0].camping_minutes),
        (60, 60)
    );
    assert_eq!(records[0].end_at, Some(T0 + 90 * 60_000));
    std::fs::remove_dir_all(root).unwrap();
}

/// NIO sends flags as 1.0; the web home page showed doors and windows as unknown.
#[test]
fn doors_reported_as_decimals_reach_the_home_page() {
    let payload = json!({"data": {"status": {
        "door_status": {"vehicle_lock_status": 1.0, "tailgate_ajar_status": 1.0,
            "engine_hood_ajar_status": 0.0, "door_ajar_front_left_status": 1.0,
            "door_ajar_front_right_status": 1, "door_ajar_rear_left_status": 0.0},
    }}});
    let reading = nio_mated::persist::reading_from_payload(&payload);
    assert_eq!(reading["locked"], true);
    assert_eq!(reading["trunkClosed"], true);
    assert_eq!(reading["hoodClosed"], false);
    assert_eq!(reading["doorsClosed"], json!([true, true, false, null]));
    assert_eq!(reading["warnings"], json!([]));

    let mut warned = payload.clone();
    warned["data"]["alarm"] = json!([
        {"wti_info": {"app_display": "左前轮胎压力低"}},
        {"wti_info": {"app_display": null, "description": "制动液不足"}},
        {"wti_info": null},
    ]);
    let reading = nio_mated::persist::reading_from_payload(&warned);
    assert_eq!(reading["warnings"], json!(["左前轮胎压力低", "制动液不足"]));
}

#[test]
fn installing_software_is_not_a_swap_and_the_ones_recorded_as_one_go() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let dir = root.join("car");
    let read = |minute: i64, state: f64, fota: f64, soc: f64| {
        let ts = T0 + minute * 60_000;
        let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
            "vehicle_id": "v1",
            "soc_status": {"soc": soc, "remaining_range": 400, "sample_time": ts, "charge_state": 0.0},
            "exterior_status": {"mileage": 1000, "vehicle_state": state},
            "position_status": {"latitude": 31.2, "longitude": 121.5},
            "fota_status": {"fota_status": fota}
        }}});
        persist_vehicle(&store, &dir, "p1", "v1", &payload, "status", ts).unwrap();
    };
    let swaps = || -> Vec<i64> {
        let sessions = store.list_energy_sessions("p1", "v1", None).unwrap();
        sessions
            .sessions
            .iter()
            .map(|s| (s.start_at - T0) / 60_000)
            .collect()
    };
    let states = || -> Vec<String> {
        let states = store.list_vehicle_states("p1", "v1", None).unwrap();
        states.into_iter().map(|state| state.state).collect()
    };
    read(0, 2.0, 3.0, 60.0);
    read(80, 4.0, 3.0, 60.0);
    read(82, 4.0, 4.0, 60.0);
    // It is in: there is nothing left to install, but the car still says "swap".
    read(84, 4.0, 0.0, 60.0);
    read(86, 4.0, 0.0, 59.5);
    read(110, 2.0, 0.0, 60.0);
    assert_eq!((swaps(), states()), (vec![], vec!["parked".to_string()]));

    // What an earlier version left behind, and a swap seen by the car's own state.
    let conn = store.connection();
    let sql = "UPDATE positions SET vehicle_state = 4 WHERE sampled_at BETWEEN ?1 AND ?2";
    conn.execute(sql, [T0 + 80 * 60_000, T0 + 86 * 60_000])
        .unwrap();
    read(600, 4.0, 0.0, 60.0);
    read(605, 2.0, 0.0, 92.0);
    assert_eq!(swaps().len(), 2);
    assert_eq!(store.separate_upgrades_from_swaps().unwrap(), 4);
    store.rebuild_all_derived().unwrap();
    assert_eq!(swaps(), [600]);
    let mut left = states();
    left.sort();
    assert_eq!(left, ["parked", "parked", "swap"]);
    assert_eq!(store.separate_upgrades_from_swaps().unwrap(), 0);

    // After a week the raw readings are thinned out. What the battery held still tells them apart.
    conn.execute(sql, [T0 + 80 * 60_000, T0 + 86 * 60_000])
        .unwrap();
    conn.execute("DELETE FROM vehicle_snapshots", []).unwrap();
    assert_eq!(store.separate_upgrades_from_swaps().unwrap(), 4);
    assert_eq!(swaps(), [600]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_new_version_counts_from_its_installation_also_in_older_records() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let dir = root.join("car");
    let minute = |minute: i64| T0 + minute * 60_000;
    let read = |at: i64, step: i64, current: &str, last: &str| {
        let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
            "vehicle_id": "v1",
            "soc_status": {"soc": 60, "remaining_range": 400, "sample_time": minute(at)},
            "exterior_status": {"mileage": 1000 + at, "vehicle_state": 2},
            "fota_status": {
                "fota_status": step, "current_version": current, "last_version": last,
                "download_percent": 42, "flash_progress": 570,
            }
        }}});
        persist_vehicle(&store, &dir, "p1", "v1", &payload, "status", minute(at)).unwrap();
    };
    let history = || store.software_history("p1", "v1").unwrap();
    let versions = || -> Vec<(String, i64)> {
        let updates = history().updates.into_iter();
        updates
            .map(|entry| (entry.update.version, (entry.update.start_at - T0) / 60_000))
            .collect()
    };
    let coming = || {
        history()
            .coming
            .map(|next| (next.version, next.step, next.percent))
    };
    let installed = [("x*4.0.0".to_string(), 220), ("x*3.5.5".to_string(), 0)];
    let new = |step, percent| Some(("x*4.0.0".to_string(), Some(step), percent));

    read(0, 0, "x*3.5.5", "x*3.5.0");
    assert_eq!(coming(), None);
    read(10, 6, "x*4.0.0", "x*3.5.5");
    assert_eq!(coming(), new(6, None));
    read(20, 7, "x*4.0.0", "x*3.5.5");
    assert_eq!(coming(), new(7, Some(42.0)));
    read(100, 3, "x*4.0.0", "x*3.5.5");
    read(200, 4, "x*4.0.0", "x*3.5.5");
    assert_eq!(coming(), new(4, Some(57.0)));
    assert_eq!(versions(), installed[1..]);
    // The owner can already write down what is new.
    let note = nio_store::releases::ReleaseNote {
        text: "新功能".into(),
        link: String::new(),
    };
    store
        .save_release_note("p1", "v1", "x*4.0.0", note, 1)
        .unwrap();
    read(220, 0, "x*4.0.0", "x*3.5.5");
    assert_eq!((versions(), coming()), (installed.to_vec(), None));

    // What an earlier version of the app left behind. One of the snapshots was thinned out since.
    let conn = store.connection();
    let sql = "UPDATE positions SET software_version = 'x*4.0.0' WHERE sampled_at >= ?1";
    conn.execute(sql, [minute(10)]).unwrap();
    let sql = "DELETE FROM vehicle_snapshots WHERE sampled_at = ?1";
    conn.execute(sql, [minute(20)]).unwrap();
    store.rebuild_all_derived().unwrap();
    assert_eq!(versions()[0], ("x*4.0.0".to_string(), 10));
    assert_eq!(store.correct_install_times().unwrap(), 4);
    store.rebuild_all_derived().unwrap();
    assert_eq!(versions(), installed);
    assert_eq!(store.correct_install_times().unwrap(), 0);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_car_that_left_before_the_app_was_there_still_has_its_orders() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let order =
        |number: &str, car: &str| json!({"orderNo": number, "vehicleId": car, "createTime": T0});
    let orders = [order("1", "sold"), order("2", "v1")];
    store.record_orders_to_db("p1", &orders, T0).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p1", "v1")),
        root.join("config.env"),
        root.join("card-layout.json"),
        db.clone(),
    );
    for (car, until, found) in [
        ("sold", Some(T0), Some(json!([orders[0]]))),
        // Nothing was read yet for a car that is still there.
        ("v1", None, None),
        ("other", Some(T0), None),
    ] {
        let response = ws
            .serve(WorkspaceRequest {
                method: "GET".into(),
                path: "/data/change.json".into(),
                query: String::new(),
                headers: vec![],
                body: vec![],
                scope: Some(WorkspaceScope {
                    profile: "p1".into(),
                    vehicle_id: Some(car.into()),
                    until,
                    ..Default::default()
                }),
            })
            .await;
        let status = if found.is_some() { 200 } else { 404 };
        assert_eq!(response.status, status, "{car}");
        let body: Value = serde_json::from_slice(&response.body).unwrap();
        let data = body.pointer("/resultData/data").cloned();
        assert_eq!(data, found, "{car}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn the_order_page_shows_what_a_benefit_covered() {
    let (root, db) = temp_db();
    let store = Store::open_data_dir(&db).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(
            Store::open_data_dir(&db).unwrap(),
            "p1",
            "v1",
        )),
        root.join("config.env"),
        root.join("card-layout.json"),
        db.clone(),
    );
    let dir = nio_mated::vehicle_extra::resolve_extra_data_dir(&db, "p1", Some("v1"));
    std::fs::create_dir_all(&dir).unwrap();
    let order = |number: &str| json!({"orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "v1", "priceCash": "127.89"});
    let change = json!({"resultData": {"total": 2, "data": [order("1"), order("2")]}});
    std::fs::write(dir.join("change.json"), change.to_string()).unwrap();
    assert_eq!(get(&ws, "/data/change.json", "v1").await.1, change);
    let payment = nio_store::swap_payments::SwapPayment {
        paid: 0.0,
        covered_by: Some("终身免费换电权益".into()),
        benefit: true,
    };
    store.save_payment("p1", "1", Some(payment), T0).unwrap();
    let mut shown = change;
    shown["resultData"]["data"][0]["payment"] =
        json!({"paid": 0.0, "coveredBy": "终身免费换电权益"});
    assert_eq!(get(&ws, "/data/change.json", "v1").await, (200, shown));
    std::fs::remove_dir_all(&root).unwrap();
}
