use nio_store::Store;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const MINUTE: i64 = 60_000;

#[test]
fn a_day_is_not_judged_by_its_many_driving_samples() {
    let dir = std::env::temp_dir().join(format!("nio-temperature-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let record = |minute: i64, outside: Option<f64>, inside: Option<f64>| {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": NOON + minute * MINUTE,
            "outsideTemp": outside, "insideTemp": inside, "soc": outside.map(|value| 80.0 - value),
        });
        store
            .record_vehicle_log(&serde_json::from_value(position).unwrap())
            .unwrap();
    };
    record(-9 * 1440, Some(-3.0), None);
    // An hour at 0 °C, then a minute each at 10 °C.
    record(0, Some(0.0), Some(5.0));
    for minute in 60..70 {
        record(minute, Some(10.0), Some(20.0));
    }
    let history = store
        .temperature_history("p", "v", NOON + 70 * MINUTE)
        .unwrap();
    assert_eq!(history.samples.len(), 11, "the last seven days only");
    let days: Vec<_> = history.days.iter().map(|day| day.day.as_str()).collect();
    assert_eq!(days, ["2026-02-20", "2026-03-01"]);
    assert_eq!(history.recorded_since.as_deref(), Some("2026-02-20"));
    assert_eq!(history.days[0].inside, None);
    let outside = history.days[1].outside.as_ref().unwrap();
    assert_eq!((outside.low, outside.high, outside.mean), (0.0, 10.0, 1.4));
    let soc = history.days[1].soc.as_ref().unwrap();
    assert_eq!((soc.low, soc.high, soc.mean), (70.0, 80.0, 78.6));
    std::fs::remove_dir_all(dir).unwrap();
}
