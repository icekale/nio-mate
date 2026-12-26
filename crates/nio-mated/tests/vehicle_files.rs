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
