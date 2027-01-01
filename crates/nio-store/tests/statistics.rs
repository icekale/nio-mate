use nio_core::VehicleLogPosition;
use nio_store::swap_readings::{DayUse, MonthCounts};
use nio_store::trip_energy::{ListedTrip, TripReading};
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
    let session =
        |id: &str, vehicle: &str, kind: &str, at: i64, station: &str, cost: Option<f64>| {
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
    session("a", "v1", "swap", FEB_NIGHT, "North", Some(90.0));
    session("b", "v1", "swap", FEB_NIGHT + HOUR, "South", Some(80.0));
    session("c", "v1", "swap", FEB_NIGHT + 2 * HOUR, "South", Some(0.0));
    session("d", "v1", "charge", FEB_NIGHT + 3 * HOUR, "", Some(12.5));
    session("f", "v1", "charge", FEB_NIGHT + 4 * HOUR, "", None);
    session("e", "v2", "swap", FEB_NIGHT, "Other car", Some(99.0));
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

    let stats = store
        .vehicle_statistics("p1", "v1", FEB_NIGHT + 5 * HOUR)
        .unwrap();
    let months: Vec<_> = stats.months.iter().map(|m| m.month.as_str()).collect();
    assert_eq!(months, ["2026-02", "2026-03"]);
    let march = &stats.months[1];
    assert_eq!((march.swap_count, march.swap_cost), (2, 80.0));
    assert_eq!((march.charge_count, march.charge_cost), (2, 12.5));
    assert_eq!(march.charge_energy_kwh, 41.0);
    assert_eq!((march.drive_count, march.drive_minutes), (1, 11));
    assert!((13.3..13.4).contains(&march.drive_distance_km));
    assert_eq!(
        (march.odometer_start_km, march.odometer_end_km),
        (Some(1000.0), Some(1012.0))
    );
    assert!((13.3..13.4).contains(&march.longest_drive_km));
    let days: Vec<_> = stats
        .days
        .iter()
        .map(|d| (d.day.as_str(), d.swap_count, d.energy_cost, d.drive_count))
        .collect();
    assert_eq!(
        days,
        [("2026-02-28", 1, 90.0, 0), ("2026-03-01", 2, 92.5, 1)]
    );
    // All of March so far fell on one day, so both levels must agree.
    let first = &stats.days[1];
    assert_eq!(
        (first.charge_energy_kwh, first.drive_minutes),
        (march.charge_energy_kwh, march.drive_minutes)
    );
    assert_eq!(
        (first.drive_energy_kwh, first.longest_drive_km),
        (march.drive_energy_kwh, march.longest_drive_km)
    );
    let bills: Vec<_> = stats
        .bills
        .iter()
        .map(|bill| (bill.day.as_str(), bill.place.as_deref(), bill.cost))
        .collect();
    // A swap for ¥0 and a charge without a known price stay distinguishable.
    assert_eq!(
        bills,
        [
            ("2026-02-28", Some("North"), Some(90.0)),
            ("2026-03-01", Some("South"), Some(80.0)),
            ("2026-03-01", Some("South"), Some(0.0)),
            ("2026-03-01", None, Some(12.5)),
            ("2026-03-01", None, None),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn parking_is_charged_per_stay_or_as_monthly_rent() {
    let dir = std::env::temp_dir().join(format!("nio-parking-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Parked from 23:30 on 28 February until driving off two hours later, in March.
    for (minute, state) in [(0, 2.0), (60, 2.0), (120, 1.0)] {
        let at = position("v1", FEB_NIGHT + minute * 60_000, 31.2, 1000.0, state);
        store.record_vehicle_log(&at).unwrap();
    }
    let rule = |parking: serde_json::Value| serde_json::json!({ "parking": parking });
    let mut fence = rule(serde_json::json!({"freeMinutes": 30, "stepMinutes": 60, "stepPrice": 5}));
    for (key, value) in [("lat", 31.2), ("lng", 121.5), ("radiusM", 100.0)] {
        fence[key] = value.into();
    }
    fence["name"] = "Mall".into();
    let input = serde_json::from_value(fence).unwrap();
    store.create_geofence("p1", "v1", &input, "g1", 1).unwrap();
    let now = FEB_NIGHT + 24 * HOUR;

    let summary = store.parking_summary("p1", "v1", now).unwrap();
    assert_eq!(summary.records.len(), 1);
    assert_eq!(
        (summary.records[0].minutes, summary.records[0].cost),
        (120, 10.0)
    );
    let months = |entries: &[(&str, f64)]| {
        entries
            .iter()
            .map(|(month, cost)| (month.to_string(), *cost))
            .collect()
    };
    assert_eq!(summary.months, months(&[("2026-02", 10.0)]));
    let stats = store.vehicle_statistics("p1", "v1", now).unwrap();
    assert_eq!(stats.months[0].parking_cost, 10.0);
    let fees: Vec<_> = stats.days.iter().map(|day| day.parking_cost).collect();
    assert_eq!(
        (stats.days[0].day.as_str(), fees),
        ("2026-02-28", vec![10.0])
    );

    let rent = rule(serde_json::json!({"monthlyFee": 300}));
    store
        .update_geofence("p1", "v1", "g1", rent.as_object().unwrap(), 2)
        .unwrap();
    let summary = store.parking_summary("p1", "v1", now).unwrap();
    assert!(summary.records[0].rented);
    assert_eq!(
        summary.months,
        months(&[("2026-02", 300.0), ("2026-03", 300.0)])
    );

    let none = rule(serde_json::Value::Null);
    store
        .update_geofence("p1", "v1", "g1", none.as_object().unwrap(), 3)
        .unwrap();
    assert!(store
        .parking_summary("p1", "v1", now)
        .unwrap()
        .records
        .is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn trips_from_before_the_app_was_installed_count_once() {
    let dir = std::env::temp_dir().join(format!("nio-earlier-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Recorded here: a drive of 11 km, and one of 5 km the next day.
    for (minute, km, state) in [
        (0, 1000.0, 2.0),
        (1, 1001.0, 1.0),
        (11, 1011.0, 1.0),
        (12, 1011.0, 2.0),
        (1440, 1011.0, 2.0),
        (1441, 1012.0, 1.0),
        (1446, 1016.0, 1.0),
        (1447, 1016.0, 2.0),
    ] {
        let at = position("v1", FEB_NIGHT + minute * 60_000, 31.0, km, state);
        store.record_vehicle_log(&at).unwrap();
    }
    let trip = |id: &str, from: i64, minutes: i64, distance_km: f64| ListedTrip {
        id: id.into(),
        start_at: from,
        end_at: from + minutes * 60_000,
        distance_km,
    };
    let february = [
        trip("earlier", FEB_NIGHT - 10 * HOUR, 30, 20.0),
        trip("unopened", FEB_NIGHT - 8 * HOUR, 10, 4.0),
        trip("same", FEB_NIGHT, 12, 11.2),
        // The odometer shows that one of the recorded drives has this distance.
        trip("counted", FEB_NIGHT + 10 * HOUR, 5, 0.8),
    ];
    let save = |month, trips: &[ListedTrip]| {
        let saved = store.save_trip_list("p1", "v1", month, trips, FEB_NIGHT);
        saved.unwrap();
    };
    save("2026-02", &february);
    let reading = TripReading {
        kwh: 3.0,
        ..Default::default()
    };
    let read = store.save_trip_reading("p1", "v1", "earlier", Some(&reading), 1);
    read.unwrap();
    // Older than the trips NIO keeps: only the distance of each day.
    for (month, km) in [("2026-01", 50.0), ("2026-02", 24.0)] {
        let used = DayUse { km, kwh: 10.0 };
        let days = [(format!("{month}-28"), used)].into();
        let saved = store.save_month_use("p1", "v1", month, days, MonthCounts::default(), 1);
        saved.unwrap();
    }

    let stats = || {
        let now = FEB_NIGHT + 48 * HOUR;
        store.vehicle_statistics("p1", "v1", now).unwrap()
    };
    let before = stats();
    assert_eq!(before.recorded_since.as_deref(), Some("2026-02-28"));
    // Petrol prices are needed for those days too.
    let wanted = store.fuel_prices_wanted(FEB_NIGHT).unwrap();
    assert_eq!(wanted.as_deref(), Some("2026-01-28"));
    let months: Vec<_> = before
        .months
        .iter()
        .map(|row| {
            let unlisted = row.drive_unlisted_km;
            (row.drive_count, row.drive_distance_km, unlisted)
        })
        .collect();
    assert_eq!(months, [(0, 50.0, 50.0), (3, 35.0, 0.0), (1, 5.0, 0.0)]);
    let row = &before.months[1];
    assert_eq!((row.drive_energy_kwh, row.drive_measured_km), (3.0, 31.0));
    assert_eq!((row.used_kwh, row.used_km), (10.0, 24.0));
    let ids = |store: &Store| -> Vec<_> {
        let drives = store.earlier_drives("p1", "v1").unwrap();
        drives.into_iter().map(|drive| drive.id).collect()
    };
    assert_eq!(ids(&store), ["nio-unopened", "nio-earlier"]);

    // Joined in NIO's app: the parts are gone from the list.
    save(
        "2026-02",
        &[trip("joined", FEB_NIGHT - 10 * HOUR, 130, 24.0)],
    );
    assert_eq!(ids(&store), ["nio-joined"]);
    assert_eq!(stats().months[1].drive_distance_km, 35.0);
    std::fs::remove_dir_all(dir).unwrap();
}
