use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::trip_routes::{Pace, TripRoute};
use nio_store::Store;

const DAY: i64 = 86_400_000;

/// 20 km straight north at 72 km/h, a point every ten seconds.
fn trip(store: &Store, day: i64, lng: f64, nop: bool, power: f64) {
    let points: Vec<_> = (0..=100)
        .map(|i| (day * DAY + i * 10_000, 31.0 + i as f64 * 0.0018, lng))
        .collect();
    let pace = Pace {
        speed: 72.0,
        power,
        assist: Some(if nop { 3 } else { 0 }),
    };
    let route = TripRoute::new(&points, None, None).unwrap();
    let route = route.with_pace(&vec![pace; points.len()]);
    let listed = ListedTrip {
        id: day.to_string(),
        start_at: day * DAY,
        end_at: day * DAY + 1_000_000,
        distance_km: 20.0,
    };
    let kwh = power * 1000.0 / 3600.0;
    let reading = TripReading {
        kwh,
        ..Default::default()
    };
    store
        .save_trip_list("p", "v", "1970-01", &[listed], 1)
        .unwrap();
    store
        .save_trip_reading("p", "v", &day.to_string(), Some(&reading), 1)
        .unwrap();
    store
        .save_trip_route("p", "v", &day.to_string(), Some(&route))
        .unwrap();
}

#[test]
fn nop_is_only_compared_with_driving_by_hand_on_the_same_road() {
    let dir = std::env::temp_dir().join(format!("nio-nop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    for i in 0..12 {
        trip(&store, 100 + i, 121.5, true, 9.0 + (i % 3) as f64 * 0.1);
        // Another road, where every kilometre takes far more.
        trip(&store, 200 + i, 122.5, false, 30.0);
    }
    assert_eq!(store.nop_energy("p", "v").unwrap(), None);

    for i in 0..12 {
        trip(&store, 300 + i, 121.5, false, 10.0 + (i % 3) as f64 * 0.1);
    }
    let found = store.nop_energy("p", "v").unwrap().unwrap();
    assert_eq!(found.trips, 12);
    assert!((found.km - 240.0).abs() < 5.0, "{found:?}");
    assert!((found.change.unwrap() + 9.9).abs() < 0.3, "{found:?}");

    // As much more on some trips as less on others: nothing can be said.
    for i in 0..12 {
        let power = if i % 2 == 0 { 5.0 } else { 14.0 };
        trip(&store, 100 + i, 121.5, true, power);
    }
    let found = store.nop_energy("p", "v").unwrap().unwrap();
    assert_eq!(found.change, None, "{found:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
