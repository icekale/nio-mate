use nio_store::Store;
use serde_json::json;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const HOUR: i64 = 3_600_000;

fn store(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nio-states-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    (Store::open_file(&dir.join("nio-mate.db")).unwrap(), dir)
}

fn record(store: &Store, ts: i64, state: f64, lat: f64, soc: f64, mileage: f64) {
    let position = json!({
        "profile": "p", "vehicleId": "v", "ts": ts, "lat": lat, "lng": 121.5, "soc": soc,
        "mileage": mileage, "vehicleState": state,
        "chargeState": if state == 3.0 { 1.0 } else { 0.0 },
    });
    store
        .record_vehicle_log(&serde_json::from_value(position).unwrap())
        .unwrap();
}

#[test]
fn a_stay_shows_its_battery_loss_and_guard_mode_until_the_car_sets_off() {
    let (store, dir) = store("loss");
    record(&store, NOON, 2.0, 31.0, 80.0, 100.0);
    record(&store, NOON + HOUR, 2.0, 31.0, 79.5, 100.0);
    for (at, mode) in [(NOON, 0), (NOON + HOUR, 2)] {
        store
            .record_sample_details("p", "v", at, &json!({ "defender": mode }))
            .unwrap();
    }
    record(&store, NOON + 10 * HOUR, 1.0, 31.0, 78.0, 100.0);
    record(&store, NOON + 11 * HOUR, 2.0, 31.4, 70.0, 140.0);
    // Turned up 30 km further without a driving sample.
    record(&store, NOON + 20 * HOUR, 2.0, 31.4, 60.0, 170.0);
    let states = store.vehicle_state_details("p", "v").unwrap();
    let stays: Vec<_> = states
        .iter()
        .filter(|detail| detail.state.state == "parked")
        .map(|stay| (stay.start_soc, stay.end_soc, stay.moved, stay.guarded))
        .collect();
    assert_eq!(
        stays,
        [
            (Some(80.0), Some(78.0), false, Some(true)),
            (Some(70.0), Some(60.0), true, None),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}
