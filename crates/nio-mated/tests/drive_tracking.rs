use nio_mated::persist::persist_vehicle;
use nio_store::Store;
use serde_json::{json, Value};

#[test]
fn a_drive_sampled_every_minute_is_recorded_without_flooding_history() {
    let dir = std::env::temp_dir().join(format!("nio-drive-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_data_dir(&dir).unwrap();
    let start = 1_700_000_000_000_i64;
    // Parked at minute 0, driving from minute 1 to 12, parked again at minute 13.
    for minute in 0..=13_i64 {
        let ts = start + minute * 60_000;
        let state = if (1..=12).contains(&minute) { 1 } else { 2 };
        let payload = json!({"result_code": "success", "data": {"vehicle_id": "v1", "status": {
            "vehicle_id": "v1",
            "soc_status": {"soc": 80.0 - minute as f64 * 0.5, "remaining_range": 400,
                "remaining_actual_range": 350, "sample_time": ts},
            "exterior_status": {"mileage": 1000 + minute, "vehicle_state": state},
            "position_status": {"latitude": 31.2 + minute as f64 * 0.01, "longitude": 121.5}
        }}});
        persist_vehicle(&store, &dir, "p1", "v1", &payload, "status", ts).unwrap();
    }

    let drives = store.list_drives("p1", "v1", None).unwrap();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].duration_min, 11);
    assert!((12.0..12.5).contains(&drives[0].distance_km));
    let detail = store
        .get_drive_detail("p1", "v1", &drives[0].id)
        .unwrap()
        .unwrap();
    assert_eq!(detail.positions.len(), 12);

    let history: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("history.json")).unwrap()).unwrap();
    let minutes: Vec<i64> = history
        .iter()
        .map(|p| (p["ts"].as_i64().unwrap() - start) / 60_000)
        .collect();
    assert_eq!(minutes, [0, 1, 6, 11, 13]);
    std::fs::remove_dir_all(dir).unwrap();
}
