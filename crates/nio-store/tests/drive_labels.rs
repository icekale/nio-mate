use nio_store::drive_labels::DriveRule;
use nio_store::place_names::PlaceName;
use nio_store::trip_energy::ListedTrip;
use nio_store::trip_routes::TripRoute;
use nio_store::Store;
use serde_json::json;

const HOME: f64 = 31.2;
const OFFICE: f64 = 31.4;

#[test]
fn rules_label_drives_between_places_and_never_override_a_manual_choice() {
    let dir = std::env::temp_dir().join(format!("nio-labels-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Home -> office -> home -> elsewhere. The first driving sample is already kilometres away.
    let samples = [
        (0, 2.0, HOME),
        (5, 1.0, 31.25),
        (20, 1.0, 31.39),
        (21, 2.0, OFFICE),
        (500, 1.0, 31.35),
        (520, 1.0, 31.21),
        (521, 2.0, HOME),
        (600, 1.0, 31.1),
        (610, 1.0, 31.0),
        (611, 2.0, 30.9),
    ];
    for (minute, state, lat) in samples {
        let at = serde_json::from_value(json!({
            "profile": "p", "vehicleId": "v", "ts": minute * 60_000 + 1, "lat": lat, "lng": 121.5,
            "vehicleState": state,
        }));
        store.record_vehicle_log(&at.unwrap()).unwrap();
    }
    for (id, name, lat) in [("home", "Home", HOME), ("office", "Office", OFFICE)] {
        let input = json!({"name": name, "lat": lat, "lng": 121.5, "radiusM": 200});
        let input = serde_json::from_value(input).unwrap();
        store.create_geofence("p", "v", &input, id, 1).unwrap();
    }
    let rule = |from: Option<&str>, to: Option<&str>, both_ways, category: &str| DriveRule {
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        both_ways,
        category: category.into(),
    };
    let rules = vec![
        rule(Some("home"), Some("office"), true, " Work "),
        rule(Some("home"), None, false, "Errand"),
    ];
    store.save_drive_rules("p", "v", rules, 1).unwrap();
    let labels = || {
        let mut drives = store.labelled_drives("p", "v", 10).unwrap();
        drives.reverse();
        drives
            .into_iter()
            .map(|d| (d.start_place, d.end_place, d.category, d.category_source))
            .collect::<Vec<_>>()
    };
    let text = |value: &str| Some(value.to_string());
    let (home, office) = (text("Home"), text("Office"));
    assert_eq!(
        labels(),
        [
            (home.clone(), office.clone(), text("Work"), Some("rule")),
            (office, home.clone(), text("Work"), Some("rule")),
            (home, None, text("Errand"), Some("rule")),
        ]
    );

    let id = store.list_drives("p", "v", None).unwrap()[2].id.clone();
    let save = |vehicle: &str, category| {
        store.save_drive_label("p", vehicle, &id, category, Some("dentist"), 2)
    };
    assert!(save("v", Some("Personal")).unwrap());
    store
        .save_drive_rules("p", "v", vec![rule(None, None, false, "All")], 3)
        .unwrap();
    assert_eq!(
        (labels()[0].2.clone(), labels()[0].3),
        (text("Personal"), Some("manual"))
    );
    assert_eq!(labels()[1].2, text("All"));
    // Labels survive the rebuild that every new sample triggers, and can be handed back.
    let at = json!({"profile": "p", "vehicleId": "v", "ts": 700 * 60_000, "lat": 30.9, "lng": 121.5, "vehicleState": 2});
    store
        .record_vehicle_log(&serde_json::from_value(at).unwrap())
        .unwrap();
    assert_eq!(labels()[0].2, text("Personal"));
    assert!(save("v", None).unwrap());
    assert_eq!(labels()[0].2, text("All"));
    assert!(!save("other", Some("x")).unwrap());

    // Several at once: notes stay, and a drive that is gone does not stop the others.
    let mut ids: Vec<String> = store.list_drives("p", "v", None).unwrap()[1..]
        .iter()
        .map(|drive| drive.id.clone())
        .collect();
    ids.push("gone".to_string());
    let set = |vehicle: &str, category| {
        store
            .save_drive_categories("p", vehicle, &ids, category, 5)
            .unwrap()
    };
    assert_eq!(set("v", Some(" Trip ")), 2);
    assert_eq!(set("other", Some("x")), 0);
    let drives = store.labelled_drives("p", "v", 10).unwrap();
    assert_eq!(drives[0].category, text("All"));
    assert_eq!(drives[2].category, text("Trip"));
    assert_eq!(drives[2].note, text("dentist"));
    assert_eq!(set("v", None), 2);
    assert_eq!(labels()[0].2, text("All"));
    let empty = vec![rule(None, None, false, " ")];
    assert!(store.save_drive_rules("p", "v", empty, 4).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recorded_drive_ends_where_nio_says_it_did() {
    let dir = std::env::temp_dir().join(format!("nio-named-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let minute = |minute: i64| minute * 60_000 + 1;
    let samples = [
        (0, 2.0, HOME, 100.0),
        (5, 1.0, 31.25, 105.0),
        (20, 1.0, 31.39, 121.0),
        (21, 2.0, OFFICE, 122.0),
    ];
    for (at, state, lat, mileage) in samples {
        let sample = serde_json::from_value(json!({
            "profile": "p", "vehicleId": "v", "ts": minute(at), "lat": lat, "lng": 121.5,
            "mileage": mileage, "vehicleState": state,
        }));
        store.record_vehicle_log(&sample.unwrap()).unwrap();
    }
    let place = PlaceName {
        lat: OFFICE,
        lng: 121.5,
        name: "Some road".into(),
    };
    store.save_place_name("p", "v", place, 1).unwrap();
    let ends = || {
        let drive = store.labelled_drives("p", "v", 10).unwrap().remove(0);
        (drive.start_address, drive.end_address)
    };
    let text = |value: &str| Some(value.to_string());
    assert_eq!(ends(), (None, text("Some road")));

    let trip = ListedTrip {
        id: "t".into(),
        start_at: minute(1),
        end_at: minute(20),
        distance_km: 22.0,
    };
    store
        .save_trip_list("p", "v", "1970-01", &[trip], 1)
        .unwrap();
    let way = [(minute(1), HOME, 121.5), (minute(20), OFFICE, 121.5)];
    let route = TripRoute::new(&way, text("Home tower"), text("Office tower"));
    store
        .save_trip_route("p", "v", "t", route.as_ref())
        .unwrap();
    assert_eq!(ends(), (text("Home tower"), text("Office tower")));
    std::fs::remove_dir_all(dir).unwrap();
}
