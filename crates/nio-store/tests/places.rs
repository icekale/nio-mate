use nio_store::swap_readings::Charge;
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::trip_routes::TripRoute;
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

#[test]
fn trips_from_before_the_app_show_where_they_went() {
    let (store, dir) = store("earlier");
    let fence = serde_json::json!({"name": "Office", "lat": 31.1, "lng": 121.5, "radiusM": 300});
    let fence = serde_json::from_value(fence).unwrap();
    store.create_geofence("p", "v", &fence, "g", 1).unwrap();
    let rule = serde_json::json!([{"from": null, "to": "g", "category": "Work"}]);
    let rules = serde_json::from_value(rule).unwrap();
    store.save_drive_rules("p", "v", rules, 1).unwrap();
    // To the office, ten hours there, and home again; the app only saw the car at home afterwards.
    let (out, back) = (NOON - 2000 * MINUTE, NOON - 1380 * MINUTE);
    let trip = |id: &str, at: i64| ListedTrip {
        id: id.into(),
        start_at: at,
        end_at: at + 20 * MINUTE,
        distance_km: 12.0,
    };
    let listed = [
        trip("out", out),
        trip("back", back),
        trip("lost", NOON - 900 * MINUTE),
    ];
    store
        .save_trip_list("p", "v", "2026-02", &listed, 1)
        .unwrap();
    let mut way = vec![
        (out, 31.0, 121.5),
        (out + 60_000, 31.05, 121.500_01),
        (out + 1_200_000, 31.1, 121.5),
    ];
    for (id, soc) in [("out", 80.0), ("back", 74.0)] {
        let charge = |soc: f64| {
            Some(Charge {
                soc,
                kwh: soc * 0.8,
            })
        };
        let reading = TripReading {
            kwh: 3.2,
            start: charge(soc),
            end: charge(soc - 4.0),
            accelerations: Some(1),
            odometer: Some(1000.0),
            ..Default::default()
        };
        store
            .save_trip_reading("p", "v", id, Some(&reading), 1)
            .unwrap();
        let name = |name: &str| Some(name.to_string());
        let route = TripRoute::new(&way, name("Home street"), name("Office street"));
        assert_eq!(route.as_ref().unwrap().points(), way, "nothing is lost");
        store.save_trip_route("p", "v", id, route.as_ref()).unwrap();
        way = way
            .iter()
            .rev()
            .zip([0, 60_000, 1_200_000])
            .map(|((_, lat, lng), later)| (back + later, *lat, *lng))
            .collect();
    }
    assert_eq!(store.place_history("p", "v", NOON).unwrap().unmapped, 1);
    store.save_trip_reading("p", "v", "lost", None, 1).unwrap();
    record(&store, 0, 31.0, 2.0, 70.0, 100.0);

    let history = store.place_history("p", "v", NOON + 60 * MINUTE).unwrap();
    assert_eq!(
        history.unmapped, 0,
        "NIO does not have the last one any more"
    );
    let office = history
        .places
        .iter()
        .find(|place| place.name.is_some())
        .unwrap();
    assert_eq!(
        (office.visits, office.minutes, office.idle_soc),
        (1, 600, 2.0)
    );
    let home = history
        .places
        .iter()
        .find(|place| place.name.is_none())
        .unwrap();
    assert_eq!((home.visits, history.places.len()), (2, 2));
    assert_eq!(history.routes.len(), 2);

    let drives = store.labelled_earlier_drives("p", "v").unwrap();
    let shown: Vec<_> = drives
        .iter()
        .map(|drive| {
            (
                drive.category.as_deref(),
                drive.end_place.as_deref(),
                drive.end_mileage,
            )
        })
        .collect();
    let home = (None, None, Some(1012.0));
    assert_eq!(
        shown,
        [
            (None, None, None),
            home,
            (Some("Work"), Some("Office"), Some(1012.0))
        ]
    );
    let detail = store
        .earlier_positions("p", "v", "nio-out")
        .unwrap()
        .unwrap();
    assert_eq!(
        (detail.len(), detail[1].sampled_at, detail[1].lat),
        (3, out + 60_000, 31.05)
    );
    // On the map of years a metre off the straight line does not matter.
    let map = store.track_map("p", "v").unwrap();
    assert_eq!(map.tracks.len(), 2);
    assert_eq!(map.tracks[0].points, [(31.1, 121.5), (31.0, 121.5)]);
    let stats = store.vehicle_statistics("p", "v", NOON).unwrap();
    let february = &stats.months[0];
    assert_eq!((february.accelerations, february.habit_km), (2, 24.0));
    std::fs::remove_dir_all(dir).unwrap();
}
