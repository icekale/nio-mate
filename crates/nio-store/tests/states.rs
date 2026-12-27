use nio_store::place_names::PlaceName;
use nio_store::{CapacityChange, CarSettingsPatch, Store};
use serde_json::json;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const HOUR: i64 = 3_600_000;

fn store(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nio-states-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    (Store::open_file(&dir.join("nio-mate.db")).unwrap(), dir)
}

fn record(store: &Store, ts: i64, state: f64, lat: f64, soc: f64, mileage: f64) {
    let position = json!({
        "profile": "p", "vehicleId": "v", "ts": ts, "lat": lat, "lng": 121.5, "soc": soc,
        "mileage": mileage, "vehicleState": state,
        "chargeState": if state == 3.0 { 1.0 } else { 0.0 },
    });
    store
        .record_vehicle_log(&serde_json::from_value(position).unwrap())
        .unwrap();
}

#[test]
fn a_stay_shows_its_battery_loss_and_guard_mode_until_the_car_sets_off() {
    let (store, dir) = store("loss");
    record(&store, NOON, 2.0, 31.0, 80.0, 100.0);
    record(&store, NOON + HOUR, 2.0, 31.0, 79.5, 100.0);
    for (at, mode) in [(NOON, 0), (NOON + HOUR, 2)] {
        store
            .record_sample_details("p", "v", at, &json!({ "defender": mode }))
            .unwrap();
    }
    record(&store, NOON + 10 * HOUR, 1.0, 31.0, 78.0, 100.0);
    record(&store, NOON + 11 * HOUR, 2.0, 31.4, 70.0, 140.0);
    // Turned up 30 km further without a driving sample.
    record(&store, NOON + 20 * HOUR, 2.0, 31.4, 60.0, 170.0);
    let states = store.vehicle_state_details("p", "v").unwrap();
    let stays: Vec<_> = states
        .iter()
        .filter(|detail| detail.state.state == "parked")
        .map(|stay| (stay.start_soc, stay.end_soc, stay.moved, stay.guarded))
        .collect();
    assert_eq!(
        stays,
        [
            (Some(80.0), Some(78.0), false, Some(true)),
            (Some(70.0), Some(60.0), true, None),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn parking_spots_are_named_once_and_the_name_reaches_trips_and_stays() {
    let (store, dir) = store("names");
    let fence = json!({"name": "Home", "lat": 31.0, "lng": 121.5, "radiusM": 200});
    let fence = serde_json::from_value(fence).unwrap();
    store.create_geofence("p", "v", &fence, "g", 1).unwrap();
    record(&store, NOON, 2.0, 31.0, 80.0, 100.0);
    record(&store, NOON + HOUR, 1.0, 31.01, 80.0, 100.0);
    record(&store, NOON + HOUR + 60_000, 1.0, 31.2, 75.0, 120.0);
    record(&store, NOON + 2 * HOUR, 2.0, 31.3, 74.0, 130.0);
    let next = |now| store.next_unnamed_place("p", "v", now).unwrap();
    // Neither the geofence nor the points along the way are looked up.
    let (lat, lng) = next(NOON + 3 * HOUR).unwrap();
    assert_eq!((lat, lng), (31.3, 121.5));
    assert_eq!(next(NOON + 30 * 24 * HOUR), None);
    let name = "上海市嘉定区".to_string();
    store
        .save_place_name("p", "v", PlaceName { lat, lng, name }, NOON)
        .unwrap();
    assert_eq!(next(NOON + 3 * HOUR), None);
    let drive = &store.labelled_drives("p", "v", 10).unwrap()[0];
    assert_eq!(drive.start_place.as_deref(), Some("Home"));
    assert_eq!(drive.end_address.as_deref(), Some("上海市嘉定区"));
    let states = store.vehicle_state_details("p", "v").unwrap();
    assert_eq!(states[2].place.as_deref(), Some("上海市嘉定区"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_battery_of_another_size_counts_from_the_day_it_was_fitted() {
    let (store, dir) = store("capacity");
    let day = 24 * HOUR;
    for start in [NOON, NOON + 2 * day] {
        record(&store, start, 1.0, 31.0, 80.0, 100.0);
        record(&store, start + HOUR, 1.0, 31.2, 70.0, 130.0);
        record(&store, start + HOUR + 60_000, 2.0, 31.2, 70.0, 130.0);
        record(&store, start + 2 * HOUR, 3.0, 31.2, 50.0, 130.0);
        record(&store, start + 2 * HOUR + 60_000, 3.0, 31.2, 60.0, 130.0);
        record(&store, start + 3 * HOUR, 2.0, 31.2, 60.0, 130.0);
    }
    store
        .sync_energy_from_positions("p", "v", None, NOON)
        .unwrap();
    let save = |from: &str| {
        let patch = CarSettingsPatch {
            usable_kwh: Some(Some(70.0)),
            capacity_changes: Some(vec![CapacityChange {
                from: from.into(),
                usable_kwh: 100.0,
            }]),
            ..Default::default()
        };
        store.save_car_settings("p", "v", &patch, NOON)
    };
    assert!(save("2026-3-3").is_err());
    save("2026-03-03").unwrap();
    // Newest first: 10 % of 100 kWh, then 10 % of 70 kWh.
    let drives = store.list_drives("p", "v", None).unwrap();
    let used: Vec<_> = drives.iter().map(|drive| drive.energy_kwh).collect();
    assert_eq!(used, [Some(10.0), Some(7.0)]);
    let charges = store.list_energy_sessions("p", "v", None).unwrap().sessions;
    let charged: Vec<_> = charges.iter().map(|charge| charge.energy_kwh).collect();
    assert_eq!(charged, [Some(10.0), Some(7.0)]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_charge_shows_voltage_and_current_where_they_were_recorded() {
    let (store, dir) = store("curves");
    for minute in 0..3 {
        record(
            &store,
            NOON + minute * 300_000,
            3.0,
            31.0,
            50.0 + minute as f64,
            100.0,
        );
    }
    let details = json!({ "voltage": 381.5, "current": 18.5 });
    store
        .record_sample_details("p", "v", NOON + 300_000, &details)
        .unwrap();
    store
        .sync_energy_from_positions("p", "v", None, NOON)
        .unwrap();
    let id = &store.list_energy_sessions("p", "v", None).unwrap().sessions[0].id;
    let charge = store.get_energy_session("p", "v", id).unwrap().unwrap();
    let read: Vec<_> = charge
        .samples
        .iter()
        .map(|s| (s.voltage, s.current))
        .collect();
    assert_eq!(
        read,
        [(None, None), (Some(381.5), Some(18.5)), (None, None)]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn joined_drives_stay_joined_as_new_samples_arrive_and_can_be_taken_apart() {
    let (store, dir) = store("joins");
    let minute = |at: i64| NOON + at * 60_000;
    // Two drives around a stop, then a charge and a third drive.
    record(&store, minute(0), 1.0, 31.0, 80.0, 100.0);
    record(&store, minute(20), 1.0, 31.1, 76.0, 112.0);
    record(&store, minute(25), 2.0, 31.1, 76.0, 112.0);
    record(&store, minute(40), 1.0, 31.1, 75.0, 112.0);
    record(&store, minute(60), 1.0, 31.2, 71.0, 124.0);
    record(&store, minute(70), 3.0, 31.2, 71.0, 124.0);
    record(&store, minute(80), 3.0, 31.2, 73.0, 124.0);
    record(&store, minute(90), 1.0, 31.2, 73.0, 124.0);
    record(&store, minute(99), 1.0, 31.3, 70.0, 135.0);
    store
        .sync_energy_from_positions("p", "v", None, NOON)
        .unwrap();
    let drives = || store.labelled_drives("p", "v", 10).unwrap();
    let ids: Vec<_> = drives().into_iter().map(|d| d.drive.id).collect();
    let join = |id: &str| store.join_drive("p", "v", id, NOON);
    assert!(join(&ids[0]).is_err(), "charged in between");
    assert!(join(&ids[2]).is_err(), "nothing before the first");
    assert_eq!(join("other").unwrap(), None);
    assert_eq!(join(&ids[1]).unwrap().as_ref(), Some(&ids[2]));

    record(&store, minute(120), 2.0, 31.3, 70.0, 135.0);
    let joined = &drives()[1];
    let drive = &joined.drive;
    assert!(joined.joined && drives().len() == 2);
    assert_eq!((drive.start_soc, drive.end_soc), (Some(80.0), Some(71.0)));
    assert_eq!((drive.duration_min, drive.end_mileage), (70, Some(124.0)));
    // 4 % and 4 % of 75 kWh; what was lost during the stop is not driving.
    assert_eq!(drive.energy_kwh, Some(6.0));
    assert!(drive.distance_km > 22.0);

    assert!(store.split_drive("p", "v", &ids[2], NOON).unwrap());
    let apart: Vec<_> = drives().into_iter().map(|d| d.drive.id).collect();
    assert_eq!(apart, ids);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_car_that_only_parks_is_not_recorded_as_charging() {
    let (store, dir) = store("parks");
    let row = |minute: i64, state: f64, charge: f64| {
        let position = json!({
            "profile": "p", "vehicleId": "v", "ts": NOON + minute * 60_000, "soc": 93.5,
            "mileage": 100.0, "vehicleState": state, "chargeState": charge, "chargingPowerW": 0.0,
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    };
    row(0, 3.0, 0.0);
    row(5, 3.0, 0.0);
    row(60, 2.0, 1.0);
    // What an earlier version made of the first samples, once left alone and once with a note.
    let id = |minute: i64| format!("charge:p:v:{}", NOON + minute * 60_000);
    for (minute, note) in [(0, None), (5, Some("note"))] {
        let insert = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
            end_at, notes, created_at, updated_at) VALUES (?1, 'p', 'v', 'charge', 'positions', ?2, ?2, ?3, 0, 0)";
        let at = NOON + minute * 60_000;
        store
            .connection()
            .execute(insert, (id(minute), at, note))
            .unwrap();
    }
    store
        .sync_energy_from_positions("p", "v", None, NOON)
        .unwrap();
    let sessions = store.list_energy_sessions("p", "v", None).unwrap().sessions;
    let ids: Vec<_> = sessions.iter().map(|charge| charge.id.clone()).collect();
    assert_eq!(ids, [id(60), id(5)]);
    let states = store.list_vehicle_states("p", "v", None).unwrap();
    let states: Vec<_> = states.iter().map(|state| state.state.as_str()).collect();
    assert_eq!(states, ["parked", "charging"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pieces_of_one_charge_are_joined_and_keep_what_was_entered_by_hand() {
    let (store, dir) = store("pieces");
    let row = |minute: i64, state: f64, soc: f64, km: f64| {
        let position = json!({
            "profile": "p", "vehicleId": "v", "ts": NOON + minute * 60_000, "soc": soc,
            "mileage": km, "vehicleState": 2.0, "chargeState": state, "chargingPowerW": 7000.0 * state,
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    };
    let charge = |minute: i64| format!("charge:p:v:{}", NOON + minute * 60_000);
    row(0, 1.0, 40.0, 100.0);
    row(300, 1.0, 80.0, 100.0);
    row(305, 0.0, 80.5, 100.0);
    // The next charge begins right where this one ended.
    row(310, 1.0, 81.0, 100.0);
    // An earlier version cut the first charge in two; costs were entered for all three.
    for (minute, cost, note) in [
        (0, 5.0, Some("a")),
        (300, 20.0, Some("b")),
        (310, 3.0, None),
    ] {
        let insert = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
            end_at, manual_cost, notes, created_at, updated_at)
            VALUES (?1, 'p', 'v', 'charge', 'positions', ?2, ?2, ?3, ?4, 0, 0)";
        let at = NOON + minute * 60_000;
        let values = (charge(minute), at, cost, note);
        store.connection().execute(insert, values).unwrap();
    }
    for from in [Some(NOON + 300 * 60_000), None] {
        store
            .sync_energy_from_positions("p", "v", from, NOON)
            .unwrap();
        let sessions = store.list_energy_sessions("p", "v", None).unwrap().sessions;
        let seen: Vec<_> = sessions
            .iter()
            .map(|s| (s.id.clone(), s.end_soc, s.cost, s.notes.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (charge(310), Some(81.0), Some(3.0), None),
                (charge(0), Some(80.5), Some(25.0), Some("a\nb")),
            ]
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
