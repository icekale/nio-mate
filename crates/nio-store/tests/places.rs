use nio_store::Store;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const MINUTE: i64 = 60_000;

fn store(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nio-places-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    (Store::open_file(&dir.join("nio-mate.db")).unwrap(), dir)
}

fn record(store: &Store, minute: i64, lat: f64, state: f64, soc: f64, mileage: f64) {
    let position = serde_json::json!({
        "profile": "p", "vehicleId": "v", "ts": NOON + minute * MINUTE, "lat": lat, "lng": 121.5,
        "soc": soc, "mileage": mileage, "vehicleState": state,
    });
    store
        .record_vehicle_log(&serde_json::from_value(position).unwrap())
        .unwrap();
}

#[test]
fn stays_are_grouped_into_places_with_the_routes_between_them() {
    let (store, dir) = store("history");
    let fence = serde_json::json!({"name": "Office", "lat": 31.1, "lng": 121.5, "radiusM": 300});
    let fence = serde_json::from_value(fence).unwrap();
    store.create_geofence("p", "v", &fence, "g", 1).unwrap();
    // Home, office, home again a few metres further, twice.
    for round in 0..2 {
        let at = round * 600;
        record(&store, at, 31.0, 2.0, 80.0, 100.0);
        record(&store, at + 60, 31.0, 2.0, 79.0, 100.0);
        record(&store, at + 61, 31.0, 1.0, 79.0, 100.0);
        record(&store, at + 80, 31.1, 1.0, 75.0, 111.0);
        record(&store, at + 81, 31.101, 2.0, 75.0, 111.0);
        record(&store, at + 300, 31.101, 2.0, 73.0, 111.0);
        record(&store, at + 301, 31.1, 1.0, 73.0, 111.0);
        record(&store, at + 320, 31.001, 1.0, 69.0, 122.0);
        record(&store, at + 321, 31.001, 2.0, 69.0, 122.0);
    }
    let history = store.place_history("p", "v", NOON + 1000 * MINUTE).unwrap();
    let places: Vec<_> = history
        .places
        .iter()
        .map(|place| (place.name.as_deref(), place.visits, place.idle_soc))
        .collect();
    // The jump back to 80 % between the rounds is charging, not a loss.
    assert_eq!(places, [(None, 3, 2.0), (Some("Office"), 2, 4.0)]);
    assert_eq!(history.places[1].minutes, 2 * 220);
    assert_eq!(history.places[1].arrivals[13], 1);
    let routes: Vec<_> = history
        .routes
        .iter()
        .map(|route| (route.from, route.to, route.count, route.average_minutes))
        .collect();
    assert_eq!(routes, [(0, 1, 2, 20), (1, 0, 2, 20)]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_map_holds_every_drive_and_says_which_swaps_have_no_position() {
    let (store, dir) = store("tracks");
    record(&store, 0, 31.0, 2.0, 80.0, 100.0);
    record(&store, 5, 31.0, 1.0, 80.0, 100.0);
    record(&store, 6, 31.02, 1.0, 79.0, 102.0);
    record(&store, 7, 31.04, 2.0, 78.0, 104.0);
    record(&store, 400, 31.5, 2.0, 78.0, 104.0);
    for (id, lat) in [("a", Some(31.04)), ("b", None)] {
        store
            .connection()
            .execute(
                "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                    station_name, lat, lng, created_at, updated_at)
                 VALUES (?1, 'p', 'v', 'swap', 'swap_order', 1, 'North', ?2, ?3, 0, 0)",
                (id, lat, lat.map(|_| 121.5)),
            )
            .unwrap();
    }
    let map = store.track_map("p", "v").unwrap();
    assert_eq!(map.tracks.len(), 1);
    // The position long after the drive is not part of it.
    assert_eq!(
        map.tracks[0].points,
        [(31.0, 121.5), (31.02, 121.5), (31.04, 121.5)]
    );
    let located: Vec<_> = map.stops.iter().map(|stop| stop.lat.is_some()).collect();
    assert_eq!(located.iter().filter(|found| **found).count(), 1);
    assert_eq!(map.stops.len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_parking_spot_is_outdated_once_the_car_moves() {
    let (store, dir) = store("spot");
    record(&store, 0, 31.0, 2.0, 80.0, 100.0);
    assert_eq!(store.parking_spot("p", "v").unwrap(), None);
    assert!(store.save_parking_spot("p", "v", " ", None, NOON).is_err());
    let script = Some("data:text/html;base64,AAAA");
    assert!(store
        .save_parking_spot("p", "v", "B2", script, NOON)
        .is_err());
    store
        .save_parking_spot("p", "v", " B2-118 ", None, NOON + MINUTE)
        .unwrap();
    record(&store, 5, 31.0, 2.0, 80.0, 100.0);
    let spot = store.parking_spot("p", "v").unwrap().unwrap();
    assert_eq!(
        (spot["spot"].as_str(), spot["moved"].as_bool()),
        (Some("B2-118"), Some(false))
    );
    record(&store, 9, 31.1, 2.0, 78.0, 111.0);
    assert_eq!(
        store.parking_spot("p", "v").unwrap().unwrap()["moved"],
        true
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn journeys_need_a_name_and_real_days() {
    let (store, dir) = store("journeys");
    let journey = |name: &str, from: &str, to: &str| nio_store::documents::Journey {
        id: "j1".into(),
        name: name.into(),
        from: from.into(),
        to: to.into(),
        note: String::new(),
    };
    let save = |entry| store.save_journeys("p", "v", vec![entry], 1);
    assert!(save(journey(" ", "2026-10-01", "2026-10-03")).is_err());
    assert!(save(journey("Trip", "2026-10-03", "2026-10-01")).is_err());
    assert!(save(journey("Trip", "2026-10-1", "2026-10-03")).is_err());
    save(journey("Trip", "2026-10-01", "2026-10-03")).unwrap();
    assert_eq!(store.journeys("p", "v").unwrap()[0].name, "Trip");
    assert!(store.journeys("p", "other").unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
