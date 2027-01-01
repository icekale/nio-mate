//! Trips the owner joined in NIO's app, see ADR 0045.

use nio_store::place_names::PlaceName;
use nio_store::swap_readings::Charge;
use nio_store::trip_answers::TripAnswers;
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::trip_routes::{Pace, TripRoute};
use nio_store::Store;

/// 2026-09-30 08:00 in Shanghai.
const START: i64 = 1_790_726_400_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// Of a degree of latitude.
const DEGREE_KM: f64 = 111.19;

struct Fixture(Store, std::path::PathBuf);

impl std::ops::Deref for Fixture {
    type Target = Store;
    fn deref(&self) -> &Store {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn fixture(name: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!("nio-joined-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Fixture(Store::open_file(&dir.join("nio-mate.db")).unwrap(), dir)
}

/// A point a minute, straight north: from when, for how many minutes, how fast and with how many kW.
type Drive = (i64, i64, f64, f64);

fn track(drives: &[Drive]) -> (Vec<(i64, f64, f64)>, Vec<Pace>) {
    let (mut points, mut pace, mut lat) = (Vec::new(), Vec::new(), 25.0);
    for &(from, minutes, speed, power) in drives {
        for minute in 0..=minutes {
            let gone = speed / 60.0 * minute as f64 / DEGREE_KM;
            points.push((from + minute * MINUTE, lat + gone, 117.0));
            pace.push(Pace {
                speed,
                power,
                assist: None,
            });
        }
        lat += speed / 60.0 * minutes as f64 / DEGREE_KM;
    }
    (points, pace)
}

/// NIO's trip over all of `drives`.
fn save(store: &Store, id: &str, drives: &[Drive], km: f64, kwh: f64) {
    let (points, pace) = track(drives);
    let trip = ListedTrip {
        id: id.into(),
        start_at: points[0].0 - 20_000,
        end_at: points[points.len() - 1].0 + 20_000,
        distance_km: km,
    };
    let month = nio_core::local_day_key(trip.start_at, nio_core::SHANGHAI_OFFSET_MS);
    let saved = store.save_trip_list("p", "v", &month[..7], &[trip], 1);
    saved.unwrap();
    let charge = |soc: f64| Some(Charge { soc, kwh: soc });
    let reading = TripReading {
        kwh,
        start: charge(90.0),
        end: charge(60.0),
        accelerations: Some(10),
        brakings: Some(0),
        turns: Some(0),
        odometer: Some(9_900.0),
        ..Default::default()
    };
    let saved = store.save_trip_reading("p", "v", id, Some(&reading), 1);
    saved.unwrap();
    let name = |name: &str| Some(name.to_string());
    let route = TripRoute::new(&points, name("Home"), name("Far away"));
    let route = route.unwrap().with_pace(&pace);
    store.save_trip_route("p", "v", id, Some(&route)).unwrap();
    store.split_trip("p", "v", id, None).unwrap();
}

/// 200 km on the last day of September, 100 km with a short stop two days later, and 300 km the day
/// after that.
const HOLIDAY: [Drive; 4] = [
    (START, 120, 100.0, 20.0),
    (START + 2 * DAY, 30, 100.0, 20.0),
    (START + 2 * DAY + 45 * MINUTE, 30, 100.0, 20.0),
    (START + 3 * DAY, 180, 100.0, 40.0),
];

#[test]
fn a_joined_trip_counts_on_the_days_it_was_driven() {
    let store = fixture("days");
    // NIO counts a little more than the track is long.
    save(&store, "holiday", &HOLIDAY, 606.0, 180.0);
    let stats = store.vehicle_statistics("p", "v", START + 9 * DAY).unwrap();
    let days: Vec<_> = stats
        .days
        .iter()
        .map(|day| {
            let habits = (day.accelerations, day.habit_km);
            (
                day.day.as_str(),
                day.drive_distance_km,
                day.drive_minutes,
                habits,
            )
        })
        .collect();
    assert_eq!(
        days,
        [
            ("2026-09-30", 202.0, 120, (3, 202.0)),
            ("2026-10-02", 101.0, 75, (2, 101.0)),
            ("2026-10-03", 303.0, 180, (5, 303.0)),
        ]
    );
    let months: Vec<_> = stats
        .months
        .iter()
        .map(|row| (row.month.as_str(), row.drive_count, row.drive_distance_km))
        .collect();
    assert_eq!(months, [("2026-09", 1, 202.0), ("2026-10", 2, 404.0)]);
    // By the power on the way. The battery only held 30 kWh less at the end: it was charged in
    // between.
    let used: Vec<_> = stats.days.iter().map(|day| day.used_kwh).collect();
    assert_eq!(used, [40.0, 20.0, 120.0]);
    assert_eq!(stats.days.iter().map(|day| day.used_km).sum::<f64>(), 606.0);

    let drives = store.earlier_drives("p", "v").unwrap();
    assert_eq!(drives.len(), 1, "still one trip in the list");
    let drive = &drives[0];
    assert_eq!((drive.distance_km, drive.duration_min), (606.0, 375));
    assert_eq!(drive.energy_kwh, Some(180.0));
    let miles: Vec<_> = drive
        .legs
        .iter()
        .map(|leg| (leg.start_mileage.unwrap(), leg.end_mileage.unwrap()))
        .collect();
    let expected = [(9900.0, 10102.0), (10102.0, 10203.0), (10203.0, 10506.0)];
    assert_eq!(miles, expected);
    let (first, last) = (&drive.legs[0], &drive.legs[2]);
    assert_eq!(
        (first.start_at, last.end_at),
        (drive.start_at, drive.end_at)
    );
    assert!((last.start_lat - 25.0) * DEGREE_KM > 299.0);

    // Each leg is a line of its own, and nobody asks for the weather of a trip that took days.
    let lines = store.track_map("p", "v").unwrap().tracks;
    let lines: Vec<_> = lines.iter().map(|line| line.distance_km).collect();
    assert_eq!(lines, [202.0, 101.0, 303.0]);
    let weather = store.trips_without_weather("p", "v", 1).unwrap();
    assert_eq!(weather, []);
}

#[test]
fn the_stops_of_a_joined_trip_are_places_and_get_the_names_that_were_looked_up() {
    let store = fixture("stops");
    save(&store, "holiday", &HOLIDAY, 606.0, 180.0);
    let now = START + 9 * DAY;
    let places = store.place_history("p", "v", now).unwrap();
    // Two nights after the first leg and one after the second. Where the trip ended is not known to
    // be a stay before the car is driven again.
    let stops: Vec<_> = places
        .places
        .iter()
        .map(|place| {
            let km = ((place.lat - 25.0) * DEGREE_KM).round();
            (km, place.minutes, place.address.clone())
        })
        .collect();
    assert_eq!(stops, [(200.0, 46 * 60, None), (300.0, 22 * 60 + 45, None)]);
    assert_eq!(places.routes.len(), 1, "from the first stop to the second");
    let leg = &store.earlier_drives("p", "v").unwrap()[0].legs[0];
    let (lat, lng) = (leg.end_lat, leg.end_lng);

    // Only for a place the car has been to, and an empty answer does not stand in the way.
    let named = |lat: f64, name: &str| {
        let name = name.to_string();
        let place = PlaceName { lat, lng, name };
        store.save_visited_name("p", "v", place, now).unwrap()
    };
    assert!(!named(lat + 0.1, "江苏省南京市示例区"));
    assert!(named(lat, ""));
    assert!(named(lat, "山东省济南市示例区"));
    assert!(named(lat, "山东省济南市另一区"));
    let places = store.place_history("p", "v", now).unwrap().places;
    let name = Some("山东省济南市示例区");
    assert_eq!(places[0].address.as_deref(), name);
    assert_eq!(places[1].address, None);

    let drive = store.labelled_earlier_drives("p", "v").unwrap().remove(0);
    let ends: Vec<_> = drive
        .legs
        .iter()
        .map(|leg| (leg.start_address.as_deref(), leg.end_address.as_deref()))
        .collect();
    let expected = [(Some("Home"), name), (name, None), (None, Some("Far away"))];
    assert_eq!(ends, expected);
    let stays = store.earlier_parked("p", "v", now).unwrap();
    let stays: Vec<_> = stays
        .iter()
        .map(|stay| (stay.state.id.as_str(), stay.place.as_deref()))
        .collect();
    assert_eq!(stays, [("nio-holiday:0", name), ("nio-holiday:1", None)]);
}

#[test]
fn a_trip_driven_in_one_go_stays_whole() {
    let store = fixture("whole");
    let legs = |id: &str| {
        let drives = store.earlier_drives("p", "v").unwrap();
        let drive = drives.into_iter().find(|drive| drive.id.ends_with(id));
        drive.unwrap().legs.len()
    };
    // A swap in between, and 29 minutes of lunch.
    let stops = [
        (START, 60, 80.0, 15.0),
        (START + 66 * MINUTE, 60, 80.0, 15.0),
        (START + 155 * MINUTE, 60, 80.0, 15.0),
    ];
    save(&store, "stops", &stops, 240.0, 40.0);
    assert_eq!(legs("stops"), 0);
    // 40 minutes without a signal, and 60 km further.
    let (mut points, _) = track(&[(START + DAY, 100, 90.0, 15.0)]);
    points.retain(|point| !(1..40).contains(&((point.0 - START - DAY) / MINUTE - 30)));
    let trip = ListedTrip {
        id: "tunnel".into(),
        start_at: START + DAY,
        end_at: START + DAY + 100 * MINUTE,
        distance_km: 150.0,
    };
    store
        .save_trip_list("p", "v", "2026-10", &[trip], 1)
        .unwrap();
    let reading = TripReading::default();
    store
        .save_trip_reading("p", "v", "tunnel", Some(&reading), 1)
        .unwrap();
    let route = TripRoute::new(&points, None, None);
    store
        .save_trip_route("p", "v", "tunnel", route.as_ref())
        .unwrap();
    assert_eq!(legs("tunnel"), 0);
    // Stood in the garage with the car switched on: the position moved by a few metres.
    let garage = [
        (START + 2 * DAY, 60, 80.0, 15.0),
        (START + 2 * DAY + 3 * HOUR, 5, 0.3, 0.5),
    ];
    save(&store, "garage", &garage, 80.0, 13.0);
    assert_eq!(legs("garage"), 0);
}

#[test]
fn legs_this_app_recorded_itself_do_not_count_twice() {
    let store = fixture("recorded");
    save(&store, "holiday", &HOLIDAY, 606.0, 180.0);
    // Installed in the evening before the last day.
    let begin = START + 2 * DAY + 10 * HOUR;
    let drive = START + 3 * DAY - begin;
    for (at, km, state) in [
        (0, 10_203.0, 2.0),
        (drive, 10_203.0, 2.0),
        (drive + MINUTE, 10_204.0, 1.0),
        (drive + 90 * MINUTE, 10_350.0, 1.0),
        (drive + 180 * MINUTE, 10_506.0, 1.0),
        (drive + 181 * MINUTE, 10_506.0, 2.0),
    ] {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": begin + at, "lat": 27.7 + (km - 10_203.0) / DEGREE_KM,
            "lng": 117.0, "soc": 60.0, "mileage": km, "vehicleState": state,
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    }
    let own: f64 = {
        let drives = store.list_drives("p", "v", None).unwrap();
        drives.iter().map(|drive| drive.distance_km).sum()
    };
    assert!((290.0..310.0).contains(&own), "{own}");
    let stats = store.vehicle_statistics("p", "v", START + 9 * DAY).unwrap();
    let km: f64 = stats.months.iter().map(|row| row.drive_distance_km).sum();
    assert!((km - 303.0 - own).abs() < 0.1, "{km}");

    // The list only has what is missing among the drives of our own.
    let drive = store.earlier_drives("p", "v").unwrap().remove(0);
    assert_eq!((drive.legs.len(), drive.distance_km), (2, 303.0));
    assert_eq!(drive.end_at, drive.legs[1].end_at);
    assert_eq!((drive.end_address, drive.end_soc), (None, None));
    assert_eq!(drive.start_address.as_deref(), Some("Home"));
    assert_eq!(drive.measured, None);
}

#[test]
fn trips_saved_by_an_earlier_version_are_taken_apart_once() {
    let store = fixture("older");
    save(&store, "holiday", &HOLIDAY, 606.0, 180.0);
    let forget = "UPDATE trip_energy SET reading = json_remove(reading, '$.legs', '$.legsFrom')";
    store.connection().execute(forget, []).unwrap();
    let legs = || store.earlier_drives("p", "v").unwrap()[0].legs.len();
    assert_eq!(legs(), 0);
    assert_eq!(store.split_joined_trips().unwrap(), 1);
    assert_eq!(legs(), 3);
    assert_eq!(store.split_joined_trips().unwrap(), 0);
    // Without a track there is nothing to go by.
    let trip = ListedTrip {
        id: "bare".into(),
        start_at: START + 5 * DAY,
        end_at: START + 7 * DAY,
        distance_km: 900.0,
    };
    store
        .save_trip_list("p", "v", "2026-10", &[trip], 1)
        .unwrap();
    store
        .save_trip_reading("p", "v", "bare", Some(&TripReading::default()), 1)
        .unwrap();
    store.save_trip_route("p", "v", "bare", None).unwrap();
    assert_eq!(store.split_joined_trips().unwrap(), 0);
}

#[test]
fn the_trips_nio_names_replace_what_an_earlier_version_made_of_the_stops() {
    let store = fixture("originals");
    save(&store, "holiday", &HOLIDAY, 606.0, 180.0);
    // v2.10.0 to v2.12.2 did not say where the legs come from.
    let forget = || {
        let forget = "UPDATE trip_energy SET reading = json_remove(reading, '$.legsFrom')";
        store.connection().execute(forget, []).unwrap();
    };
    let original = |(from, minutes, _, _): &Drive, km: f64, to: &str| {
        serde_json::json!({
            "start_time": from / 1000, "journey_duration_by_minutes": minutes, "trip_odometer": km,
            "start_location": {"province": "江苏省"},
            "end_location": {"province": "山东省", "city": "济南市", "poi": to},
        })
    };
    let kms = [203.0, 49.0, 52.0, 302.0];
    let trips = HOLIDAY.iter().zip(kms).zip(["甲", "乙", "丙", "丁"]);
    // Newest first here; which way NIO sorts them does not matter.
    let trips: Vec<_> = trips
        .map(|((drive, km), to)| original(drive, km, to))
        .rev()
        .collect();
    let keep = |trips: &[serde_json::Value]| {
        let answer = serde_json::json!({"is_comb": true, "atom_trips": trips, "track": [{}]});
        let kept = TripAnswers::beside(&store).unwrap();
        let saved = kept.save("p", "v", "holiday", 1, Some(&answer), true, 1, 1);
        saved.unwrap();
    };
    let legs = || {
        let drive = store.labelled_earlier_drives("p", "v").unwrap().remove(0);
        let legs = drive.legs.iter();
        legs.map(|leg| (leg.distance_km, leg.end_address.clone()))
            .collect::<Vec<_>>()
    };

    // One of them is missing, so the stops have to do.
    keep(&trips[1..]);
    forget();
    assert_eq!(store.split_joined_trips().unwrap(), 1);
    let by_stops: Vec<_> = legs().into_iter().map(|(km, _)| km).collect();
    assert_eq!(by_stops, [202.0, 101.0, 303.0]);

    // The car may be sold by now: this needs neither its account nor NIO.
    keep(&trips);
    forget();
    assert_eq!(store.split_joined_trips().unwrap(), 1);
    let named = |km: f64, to: &str| (km, Some(format!("山东省济南市{to}")));
    let last = (302.0, Some("Far away".to_string()));
    let expected = [
        named(203.0, "甲"),
        named(49.0, "乙"),
        named(52.0, "丙"),
        last,
    ];
    assert_eq!(legs(), expected);
    assert_eq!(store.split_joined_trips().unwrap(), 0);

    let drive = store.earlier_drives("p", "v").unwrap().remove(0);
    let kwh: Vec<_> = drive
        .legs
        .iter()
        .map(|leg| leg.energy_kwh.unwrap())
        .collect();
    assert_eq!(kwh, [40.0, 10.0, 10.0, 120.0], "by the power on the way");
    assert_eq!(drive.legs[3].end_at, drive.end_at);
    assert!((drive.legs[1].end_lat - drive.legs[0].end_lat) * DEGREE_KM > 49.0);
    // The short stop is one of its own, with the name NIO has for it.
    let stays = store.earlier_parked("p", "v", START + 9 * DAY).unwrap();
    let places: Vec<_> = stays.iter().map(|stay| stay.place.as_deref()).collect();
    let expected = ["山东省济南市甲", "山东省济南市乙", "山东省济南市丙"];
    assert_eq!(places, expected.map(Some));
}

#[test]
fn a_leg_ends_where_the_car_stopped_though_nio_rounds_its_time() {
    let store = fixture("rounded");
    // At 120 km/h to the very end, so a minute is 2 km.
    let drives = [
        (START, 61, 120.0, 20.0),
        (START + 80 * MINUTE, 60, 120.0, 20.0),
    ];
    save(&store, "short-stop", &drives, 242.0, 48.0);
    let trips = [
        (START + 40_000, 60, 122.0),
        (START + 80 * MINUTE, 60, 120.0),
    ];
    let trips = trips.map(|(from, minutes, km)| {
        serde_json::json!({
            "start_time": from / 1000, "journey_duration_by_minutes": minutes, "trip_odometer": km,
        })
    });
    let forget = "UPDATE trip_energy SET reading = json_remove(reading, '$.legsFrom')";
    store.connection().execute(forget, []).unwrap();
    let answer = serde_json::json!({"is_comb": true, "atom_trips": trips});
    store
        .split_trip("p", "v", "short-stop", Some(&answer))
        .unwrap();
    let drive = store.earlier_drives("p", "v").unwrap().remove(0);
    assert_eq!(drive.legs[0].end_at, START + 61 * MINUTE);
    assert_eq!(drive.legs[0].end_lat, drive.legs[1].start_lat);
    let stays = store.earlier_parked("p", "v", START + DAY).unwrap();
    assert_eq!(stays.len(), 1, "the stop of 19 minutes");
}

#[test]
fn a_backup_is_restored_though_the_answers_kept_here_are_damaged() {
    let old = fixture("backup-from");
    save(&old, "holiday", &HOLIDAY, 606.0, 180.0);
    let backup = old.export_vehicle("p", "p", "v").unwrap();
    let new = fixture("backup-to");
    std::fs::write(new.1.join("trip-answers.db"), "not a database at all").unwrap();
    new.import_vehicle("p", "p", "v", &backup, None).unwrap();
    assert_eq!(new.earlier_drives("p", "v").unwrap().len(), 1);
}
