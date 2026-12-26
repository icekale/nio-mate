use nio_store::Store;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const HOUR: i64 = 3_600_000;

#[test]
fn battery_history_scales_the_range_and_skips_silent_periods() {
    let dir = std::env::temp_dir().join(format!("nio-battery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    for (hour, soc, range, mileage) in [
        (0, 80.0, 400.0, 1000.0),
        (1, 60.0, 306.0, 0.0),
        (2, 20.0, 50.0, 1100.0), // too empty to scale up
        (30, 100.0, 500.0, 1200.0),
        (31, 95.0, 475.0, 1201.0),
    ] {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": NOON + hour * HOUR, "lat": 31.0, "lng": 121.5,
            "soc": soc, "rangeKm": range, "mileage": mileage, "vehicleState": 2.0,
        });
        store
            .record_vehicle_log(&serde_json::from_value(position).unwrap())
            .unwrap();
    }
    let history = store.battery_history("p", "v").unwrap();
    let days: Vec<_> = history
        .days
        .iter()
        .map(|day| (day.day.as_str(), day.full_range_km, day.mileage))
        .collect();
    assert_eq!(
        days,
        [
            ("2026-03-01", Some(505.0), Some(1100.0)),
            ("2026-03-02", Some(500.0), Some(1201.0)),
        ]
    );
    // One hour each at 80 %, 60 % and 100 %; the 28 silent hours at 20 % do not count.
    assert_eq!(history.dwell_minutes, [0, 0, 0, 0, 0, 0, 60, 0, 60, 60]);
    std::fs::remove_dir_all(dir).unwrap();
}
