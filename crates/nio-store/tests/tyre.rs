use nio_store::Store;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const MINUTE: i64 = 60_000;

fn record(store: &Store, minute: i64, details: serde_json::Value) {
    let ts = NOON + minute * MINUTE;
    let position = serde_json::json!({ "profile": "p", "vehicleId": "v", "ts": ts, "soc": 80 });
    store
        .record_vehicle_log(&serde_json::from_value(position).unwrap())
        .unwrap();
    store.record_sample_details("p", "v", ts, &details).unwrap();
}

#[test]
fn tyre_history_keeps_pressure_and_temperature_per_corner() {
    let dir = std::env::temp_dir().join(format!("nio-tyre-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // A sample from before tyre readings were stored: nothing to show.
    record(&store, -1440, serde_json::json!({"defender": 0}));
    record(
        &store,
        -9 * 1440,
        serde_json::json!({"tyreFl": 2.4, "tyreFr": 2.4, "tyreRl": 2.3, "tyreRr": 2.3, "tyreFlTemp": 10}),
    );
    record(
        &store,
        0,
        serde_json::json!({"tyreFl": 2.3, "tyreFr": 2.4, "tyreRl": 2.4, "tyreRr": 0, "tyreFlTemp": 7}),
    );
    for minute in 60..70 {
        record(
            &store,
            minute,
            serde_json::json!({"tyreFl": 2.5, "tyreFr": 2.4, "tyreRl": 2.4, "tyreRr": 2.4, "tyreFlTemp": 8}),
        );
    }
    let history = store.tyre_history("p", "v", NOON + 70 * MINUTE).unwrap();
    assert_eq!(history.samples.len(), 11, "the last seven days only");
    let last = &history.samples[10];
    assert_eq!(last.press, [Some(2.5), Some(2.4), Some(2.4), Some(2.4)]);
    assert_eq!(last.temp, [Some(8.0), None, None, None]);
    let days: Vec<_> = history.days.iter().map(|day| day.day.as_str()).collect();
    assert_eq!(days, ["2026-02-20", "2026-03-01"]);
    assert_eq!(history.days[0].press[0].as_ref().unwrap().mean, 2.4);
    assert_eq!(history.days[0].press[1].as_ref().unwrap().mean, 2.4);
    assert_eq!(history.days[0].temp[1], None);
    let front_left = history.days[1].press[0].as_ref().unwrap();
    assert_eq!(
        (front_left.low, front_left.high, front_left.mean),
        (2.3, 2.5, 2.33)
    );
    // The sensor that sent 0 had no reading.
    assert_eq!(history.samples[0].press[3], None);
    assert_eq!(history.days[1].press[3].as_ref().unwrap().low, 2.4);
    std::fs::remove_dir_all(dir).unwrap();
}
