use nio_core::VehicleLogPosition;
use nio_store::dispatch::{DispatchSettings, LowVoltage};
use nio_store::Store;
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;
const START: i64 = 1_790_000_000_000;

fn sample(hour: i64, state: f64, soc: f64, km: f64) -> VehicleLogPosition {
    serde_json::from_value(json!({
        "profile": "p", "vehicleId": "a", "ts": START + hour * HOUR, "lat": 31.2, "lng": 121.5,
        "soc": soc, "mileage": km, "vehicleState": state, "chargeState": 0.0,
    }))
    .unwrap()
}

fn open(tag: &str) -> (std::path::PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("nio-dispatch-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    (dir, store)
}

#[test]
fn a_car_shows_how_long_it_stands_and_what_it_lost() {
    let (dir, store) = open("standing");
    let log = |pos| store.record_vehicle_log(&pos).unwrap();
    assert_eq!(store.car_standing("p", "a").unwrap().parked_since, None);
    log(sample(0, 2.0, 80.0, 1000.0));
    log(sample(30, 2.0, 78.5, 1000.0));
    let first = store.car_standing("p", "a").unwrap();
    assert_eq!((first.parked_since, first.idle_soc), (Some(START), 1.5));
    assert!(first.at_least, "nobody saw it arrive");

    log(sample(31, 1.0, 78.0, 1010.0));
    assert_eq!(store.car_standing("p", "a").unwrap().parked_since, None);
    log(sample(32, 2.0, 70.0, 1030.0));
    log(sample(90, 2.0, 69.0, 1030.0));
    let later = store.car_standing("p", "a").unwrap();
    assert_eq!(later.parked_since, Some(START + 32 * HOUR));
    assert_eq!((later.at_least, later.idle_soc), (false, 1.0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn low_voltage_readings_move_from_the_snapshots_to_the_samples() {
    let (dir, store) = open("voltage");
    let snapshot = |hour: i64, battery: Value| {
        let raw = json!({"data": {"status": {"lv_batt_status": battery}}});
        store
            .record_vehicle_log(&sample(hour, 2.0, 80.0, 1000.0))
            .unwrap();
        let at = START + hour * HOUR;
        store
            .record_vehicle_snapshot(Some("p"), Some("a"), at, None, None, None, Some(&raw))
            .unwrap();
    };
    snapshot(0, json!({"lv_batt_soc_fr": 90.0, "lv_batt_soc_re": 100.0}));
    snapshot(1, json!({}));
    store
        .record_sample_details("p", "a", START, &json!({"defender": 2}))
        .unwrap();
    assert_eq!(store.car_standing("p", "a").unwrap().low_voltage, None);
    assert_eq!(store.keep_low_voltage_readings().unwrap(), 1);
    assert_eq!(store.keep_low_voltage_readings().unwrap(), 0, "only once");
    let expected = LowVoltage {
        front: Some(90.0),
        rear: Some(100.0),
        at: START,
    };
    let standing = store.car_standing("p", "a").unwrap();
    assert_eq!(standing.low_voltage, Some(expected));
    let kept: String = store
        .connection()
        .query_row(
            "SELECT details FROM positions ORDER BY sampled_at LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(kept.contains("\"defender\":2"), "{kept}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_conditions_at_home_are_kept_beside_the_other_settings() {
    let (dir, store) = open("settings");
    let defaults = store.dispatch_settings().unwrap();
    assert_eq!(
        (defaults.home_chargers, defaults.long_park_days),
        (None, 7.0)
    );
    let mine = DispatchSettings {
        home_chargers: Some(2),
        ..defaults.clone()
    };
    store.save_dispatch_settings(mine.clone(), 1).unwrap();
    let bad = DispatchSettings {
        long_park_days: 0.0,
        ..defaults
    };
    assert!(store.save_dispatch_settings(bad, 2).is_err());
    assert_eq!(store.dispatch_settings().unwrap(), mine);
    assert_eq!(store.read_global_settings().unwrap().language, "zh");
    std::fs::remove_dir_all(dir).unwrap();
}
