use nio_core::VehicleLogPosition;
use nio_store::Store;

// 2026-02-28 23:30 in Shanghai; one hour later it is March there but still February in UTC.
const FEB_NIGHT: i64 = 1_772_292_600_000;
const HOUR: i64 = 3_600_000;

fn position(vehicle: &str, ts: i64, lat: f64, mileage: f64, state: f64) -> VehicleLogPosition {
    serde_json::from_value(serde_json::json!({
        "profile": "p1", "vehicleId": vehicle, "ts": ts, "lat": lat, "lng": 121.5,
        "soc": 80.0 - lat, "mileage": mileage, "vehicleState": state,
    }))
    .unwrap()
}

#[test]
fn statistics_group_one_vehicle_by_shanghai_month() {
    let dir = std::env::temp_dir().join(format!("nio-stats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let session = |id: &str, vehicle: &str, kind: &str, at: i64, station: &str, cost: f64| {
        store
            .connection()
            .execute(
                "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                    station_name, cost, energy_kwh, created_at, updated_at)
                 VALUES (?1, 'p1', ?2, ?3, 'swap_order', ?4, ?5, ?6,
                    CASE ?3 WHEN 'charge' THEN 20.5 END, 0, 0)",
                (id, vehicle, kind, at, station, cost),
            )
            .unwrap();
    };
    session("a", "v1", "swap", FEB_NIGHT, "North", 90.0);
    session("b", "v1", "swap", FEB_NIGHT + HOUR, "South", 80.0);
    session("c", "v1", "swap", FEB_NIGHT + 2 * HOUR, "South", 0.0);
    session("d", "v1", "charge", FEB_NIGHT + 3 * HOUR, "", 12.5);
    session("e", "v2", "swap", FEB_NIGHT, "Other car", 99.0);
    for (minute, state) in [(0, 2.0), (1, 1.0), (11, 1.0), (12, 2.0)] {
        let ts = FEB_NIGHT + HOUR + minute * 60_000;
        let at = position(
            "v1",
            ts,
            31.0 + minute as f64 * 0.01,
            1000.0 + minute as f64,
            state,
        );
        store.record_vehicle_log(&at).unwrap();
    }

    let stats = store.vehicle_statistics("p1", "v1").unwrap();
    let months: Vec<_> = stats.months.iter().map(|m| m.month.as_str()).collect();
    assert_eq!(months, ["2026-02", "2026-03"]);
    let march = &stats.months[1];
    assert_eq!((march.swap_count, march.swap_cost), (2, 80.0));
    assert_eq!((march.charge_count, march.charge_cost), (1, 12.5));
    assert_eq!(march.charge_energy_kwh, 20.5);
    assert_eq!((march.drive_count, march.drive_minutes), (1, 10));
    assert!((11.0..11.3).contains(&march.drive_distance_km));
    assert_eq!(
        (march.odometer_start_km, march.odometer_end_km),
        (Some(1000.0), Some(1012.0))
    );
    let stations: Vec<_> = stats
        .stations
        .iter()
        .map(|s| (s.name.as_str(), s.count))
        .collect();
    assert_eq!(stations, [("South", 2), ("North", 1)]);
    std::fs::remove_dir_all(dir).unwrap();
}
