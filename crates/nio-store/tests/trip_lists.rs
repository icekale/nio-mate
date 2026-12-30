use nio_store::trip_energy::ListedTrip;
use nio_store::Store;
use serde_json::json;

const MINUTE: i64 = 60_000;
/// 2026-03-10 08:00 in Shanghai.
const MORNING: i64 = 1_773_100_800_000;

#[test]
fn a_month_is_listed_again_soon_after_a_drive_until_nio_has_the_trip() {
    let dir = std::env::temp_dir().join(format!("nio-lists-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let list = |trips: &[(i64, i64)], at: i64| {
        let trips: Vec<_> = trips
            .iter()
            .map(|(start_at, end_at)| ListedTrip {
                id: start_at.to_string(),
                start_at: *start_at,
                end_at: *end_at,
                distance_km: 9.0,
            })
            .collect();
        let saved = store.save_trip_list("p", "v", "2026-03", &trips, at);
        saved.unwrap();
    };
    let due = |at: i64| {
        let months = store.unlisted_trip_months("p", "v", at).unwrap();
        months.iter().filter(|month| *month == "2026-03").count()
    };
    let (start, end) = (MORNING + 10 * MINUTE, MORNING + 30 * MINUTE);
    list(&[], MORNING);
    for (minute, state) in [(0, 2), (10, 1), (20, 1), (30, 2), (31, 2)] {
        let position = serde_json::from_value(json!({
            "profile": "p", "vehicleId": "v", "ts": MORNING + minute * MINUTE, "lat": 31.0 + minute as f64 / 200.0,
            "lng": 121.5, "soc": 80, "mileage": 1000 + minute, "vehicleState": state, "chargeState": 0,
        }));
        store.record_vehicle_log(&position.unwrap()).unwrap();
    }
    assert_eq!(due(end + 14 * MINUTE), 0);
    assert_eq!(
        due(end + 16 * MINUTE),
        1,
        "once, a quarter of an hour later"
    );
    list(&[], end + 16 * MINUTE);
    assert_eq!((due(end + 16 * MINUTE), due(end + 59 * MINUTE)), (0, 0));
    assert_eq!(due(end + 61 * MINUTE), 1, "and once more after an hour");
    list(&[], end + 61 * MINUTE);
    assert_eq!(due(end + 300 * MINUTE), 0);
    // As soon as the trip is there, nothing is asked for before the usual six hours.
    list(&[(start, end)], end + 5 * MINUTE);
    assert_eq!((due(end + 90 * MINUTE), due(end + 366 * MINUTE)), (0, 1));
    std::fs::remove_dir_all(dir).unwrap();
}
