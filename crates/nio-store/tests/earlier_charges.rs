use nio_store::swap_readings::{Charge, DayUse};
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::trip_routes::TripRoute;
use nio_store::{EnergyListQuery, EnergySummaryBucket, GlobalSettingsPatch, Store};
use serde_json::json;

const HOUR: i64 = 3_600_000;
/// 2026-03-01 08:00 in Shanghai.
const MORNING: i64 = 1_772_323_200_000;

struct Fixture {
    store: Store,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nio-charges-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
        Self { store, dir }
    }

    /// A trip of an hour for each `(start, from %, to %)`, with a battery of `full` kWh.
    fn trips(&self, trips: &[(i64, f64, f64)], full: f64) {
        let id = |at: i64| format!("t{}", (at - MORNING) / HOUR);
        let listed: Vec<_> = trips
            .iter()
            .map(|(at, ..)| ListedTrip {
                id: id(*at),
                start_at: *at,
                end_at: at + HOUR,
                distance_km: 30.0,
            })
            .collect();
        let saved = self.store.save_trip_list("p", "v", "2026-03", &listed, 1);
        saved.unwrap();
        for (at, from, to) in trips {
            let charge = |soc: f64| {
                let kwh = soc / 100.0 * full;
                Some(Charge { soc, kwh })
            };
            let reading = TripReading {
                kwh: 5.0,
                start: charge(*from),
                end: charge(*to),
                ..Default::default()
            };
            let read = Some(&reading);
            let saved = self.store.save_trip_reading("p", "v", &id(*at), read, 1);
            saved.unwrap();
        }
    }

    fn sample(&self, at: i64, state: i64, soc: f64) {
        let position = serde_json::from_value(json!({
            "profile": "p", "vehicleId": "v", "ts": at, "lat": 31.0, "lng": 121.5,
            "soc": soc, "mileage": 1000, "vehicleState": state, "chargeState": state / 3,
        }));
        self.store.record_vehicle_log(&position.unwrap()).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_gain_between_two_trips_is_a_charge_unless_a_swap_or_a_record_explains_it() {
    let f = Fixture::new("gain");
    let at = |hours: i64| MORNING + hours * HOUR;
    let swap = json!({
        "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "v", "priceCash": "90",
        // Made while driving in, two minutes before the trip ended.
        "createTime": (at(21) - 120_000) / 1000, "orderStatus": "100",
        "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
    });
    f.store.record_orders_to_db("p", &[swap], 1).unwrap();
    f.store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    // Recorded by this app.
    for (minutes, state, soc) in [(10, 3, 60.0), (20, 3, 70.0), (30, 2, 70.0)] {
        f.sample(at(31) + minutes * 60_000, state, soc);
    }
    f.store
        .sync_energy_from_positions("p", "v", None, 1)
        .unwrap();
    f.trips(
        &[
            (at(0), 90.0, 60.0),
            // Up by a percent while it stood: only the car's estimate.
            (at(5), 61.0, 50.0),
            // Charged from 50 to 80 %.
            (at(12), 80.0, 40.0),
            // The swap.
            (at(20), 40.0, 10.0),
            (at(22), 92.0, 70.0),
            // The recorded charge.
            (at(30), 70.0, 60.0),
            (at(33), 70.0, 55.0),
        ],
        80.0,
    );

    let charges = f.store.earlier_charges("p", "v").unwrap();
    let found: Vec<_> = charges
        .iter()
        .map(|row| (row.start_at, row.start_soc, row.end_soc, row.energy_kwh))
        .collect();
    assert_eq!(found, [(at(6), Some(50.0), Some(80.0), Some(24.0))]);
    assert_eq!((charges[0].cost, charges[0].lat), (None, None));

    let stats = f.store.vehicle_statistics("p", "v", at(40)).unwrap();
    let march = stats.months.last().unwrap();
    assert_eq!((march.charge_count, march.charge_estimated_count), (2, 1));
    assert_eq!(stats.bills.len(), 3);
    assert_eq!(stats.charges_since.as_deref(), Some("2026-03-01"));
    // NIO forgets a trip: what it said before still counts.
    f.store.save_trip_reading("p", "v", "t5", None, 2).unwrap();
    assert_eq!(f.store.earlier_charges("p", "v").unwrap(), charges);
    let all = EnergyListQuery::default();
    let list = f.store.list_energy_history("p", "v", &all, 2, 1).unwrap();
    assert_eq!(list.total, 3);
    let kinds: Vec<_> = list
        .sessions
        .iter()
        .map(|row| row.source.as_str())
        .collect();
    assert_eq!(
        kinds,
        ["swap_order", "trips"],
        "newest first, after the first"
    );

    // The owner wants only recorded charges in the statistics. The list still has all of them.
    let summary = || f.store.summarize_energy("p", "v", None).unwrap().bucket;
    let counts = |row: &EnergySummaryBucket| (row.charge_count, row.charge_left_out_count);
    assert_eq!(counts(&summary()), (2, 0));
    let choose = |value: &str| {
        let patch = GlobalSettingsPatch {
            estimated_charges: Some(value.to_string()),
            ..Default::default()
        };
        f.store.save_global_settings(&patch, 3).unwrap();
    };
    choose("left_out");
    assert_eq!(counts(&summary()), (1, 1));
    let without = f.store.vehicle_statistics("p", "v", at(40)).unwrap();
    let march = without.months.last().unwrap();
    assert_eq!((march.charge_count, march.charge_estimated_count), (1, 0));
    assert_eq!(without.bills.len(), 2);
    assert_eq!(without.charges_since, without.recorded_since);
    let left_out = without.left_out.unwrap();
    assert_eq!(left_out.since, stats.charges_since);
    assert_eq!(left_out.days, ["2026-03-01"]);
    let list = f.store.list_energy_history("p", "v", &all, 9, 0).unwrap();
    assert_eq!(list.total, 3);
    choose("counted");
    assert_eq!(f.store.vehicle_statistics("p", "v", at(40)).unwrap(), stats);
}

/// Next to the station the order is not made on the way: at home before setting off, or the car
/// moves up in a queue.
#[test]
fn a_swap_is_where_the_battery_got_fuller_not_where_it_was_ordered() {
    const MINUTE: i64 = 60_000;
    let charge = |soc| Charge { soc, kwh: soc };
    let swapped = |name: &str, ordered: i64, trips: &[(i64, i64, f64, f64)]| {
        let f = Fixture::new(name);
        let listed = trips.iter().map(|(start, end, ..)| ListedTrip {
            id: start.to_string(),
            start_at: MORNING + start * MINUTE,
            end_at: MORNING + end * MINUTE,
            distance_km: 3.0,
        });
        let listed: Vec<_> = listed.collect();
        let saved = f.store.save_trip_list("p", "v", "2026-03", &listed, 1);
        saved.unwrap();
        for (index, (start, _, from, to)) in trips.iter().enumerate() {
            let reading = TripReading {
                start: Some(charge(*from)),
                end: Some(charge(*to)),
                kwh: from - to,
                odometer: Some(1000.0 + index as f64 * 3.0),
                ..Default::default()
            };
            let id = start.to_string();
            let saved = f.store.save_trip_reading("p", "v", &id, Some(&reading), 1);
            saved.unwrap();
        }
        let order = json!({
            "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "v", "priceCash": "90",
            "createTime": (MORNING + ordered * MINUTE) / 1000, "orderStatus": "100",
            "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
        });
        f.store.record_orders_to_db("p", &[order], 1).unwrap();
        f.store.sync_swap_orders_from_db("p", "v", 1).unwrap();
        f
    };
    let shown = |f: &Fixture| {
        let charges = f.store.earlier_charges("p", "v").unwrap().into_iter();
        let shown = charges.map(|charge| (charge.start_soc, charge.end_soc));
        shown.collect::<Vec<_>>()
    };
    let at_home = [
        (0, 60, 40.0, 21.0),
        (75, 78, 21.0, 20.0),
        (90, 93, 90.0, 89.0),
    ];
    assert_eq!(shown(&swapped("home", 65, &at_home)), []);
    let queue = [
        (0, 60, 40.0, 20.0),
        (85, 87, 20.1, 19.1),
        (100, 105, 90.1, 89.0),
    ];
    let ordered = 58;
    let f = swapped("queue", ordered, &queue);
    // The old archive stopped at the first stay, where the car gained just 0.1 kWh.
    let at = MORNING + ordered * MINUTE;
    let old = json!({"swaps": {(at.to_string()): {"at": 1, "reading": {
        "before": charge(20.0), "after": charge(20.1), "odometerKm": 1003.0,
    }}}});
    f.store
        .write_document("p", "v", "swap_readings", Some(&old), 1)
        .unwrap();
    let archive = f.store.swap_archive("p", "v").unwrap();
    let reading = archive.swaps[0].reading.unwrap();
    assert_eq!(
        (reading.before, reading.after),
        (charge(19.1), charge(90.1))
    );
    assert_eq!((reading.arrival.km, reading.arrival.kwh), (3.0, 1.0));
    assert_eq!(reading.odometer_km, 1006.0);
    let all = EnergyListQuery::default();
    let history = f.store.list_energy_history("p", "v", &all, 10, 0).unwrap();
    assert_eq!(history.total, 1, "the swap is counted only once");
    let swap = &history.sessions[0];
    assert_eq!((swap.start_soc, swap.end_soc), (Some(19.1), Some(90.1)));
    assert_eq!(swap.energy_kwh, Some(71.0));
    assert_eq!(swap.energy_source, nio_core::EnergySource::Trips);
    assert_eq!(shown(&f), []);
    // Charged at home during the night, then swapped before a long drive.
    let both = [
        (0, 60, 40.0, 20.0),
        (540, 545, 60.0, 59.0),
        (555, 600, 90.0, 70.0),
    ];
    assert_eq!(
        shown(&swapped("both", 537, &both)),
        [(Some(20.0), Some(60.0))]
    );
}

#[test]
fn the_battery_level_before_the_first_sample_comes_from_the_trips() {
    let f = Fixture::new("level");
    let at = |hours: i64| MORNING + hours * HOUR;
    f.sample(at(100), 0, 40.0);
    // Two days at 60 %, then charged to 90 % at some time during the next.
    let trips = [
        (at(0), 80.0, 60.0),
        (at(49), 58.0, 50.0),
        (at(73), 90.0, 70.0),
    ];
    f.trips(&trips, 80.0);
    let history = f.store.temperature_history("p", "v", at(100)).unwrap();
    let days = history.days.iter().map(|day| {
        let soc = day.soc.as_ref().unwrap();
        (&day.day[8..], soc.high, soc.low)
    });
    let days: Vec<_> = days.collect();
    assert_eq!(
        days,
        [
            ("01", 80.0, 59.4),
            ("02", 59.4, 58.4),
            ("03", 58.4, 50.0),
            ("04", 90.0, 70.0),
            ("05", 40.0, 40.0),
        ]
    );
    assert_eq!(history.recorded_since.as_deref(), Some("2026-03-05"));
    let dwell = f.store.battery_history("p", "v").unwrap().dwell_minutes;
    assert_eq!((dwell[5], dwell[8]), (49 * 60, 60));
    let stays = f.store.earlier_parked("p", "v", at(100)).unwrap();
    assert!(
        stays.is_empty(),
        "nobody knows where it stood without routes"
    );
}

#[test]
fn an_earlier_charge_costs_what_the_geofence_says_until_the_owner_enters_it() {
    let f = Fixture::new("cost");
    let at = |hours: i64| MORNING + hours * HOUR;
    // Charged at home, elsewhere, and once more at home after a drive that NIO does not have.
    let trips = [
        (at(0), 90.0, 50.0),
        (at(12), 80.0, 40.0),
        (at(24), 90.0, 30.0),
        (at(36), 80.0, 70.0),
    ];
    f.trips(&trips, 80.0);
    let (home, away, far) = ((31.0, 121.0), (31.0, 121.2), (31.0, 122.0));
    let ends = [(away, home), (home, away), (away, home), (far, home)];
    for ((at, ..), (from, to)) in trips.iter().zip(ends) {
        let points = [(*at, from.0, from.1), (at + HOUR, to.0, to.1)];
        let route = TripRoute::new(&points, None, Some(format!("Road {}", at / HOUR % 7)));
        let id = format!("t{}", (at - MORNING) / HOUR);
        let saved = f.store.save_trip_route("p", "v", &id, route.as_ref());
        saved.unwrap();
    }
    let fence =
        json!({"name": "Home", "lat": 31.0, "lng": 121.0, "radiusM": 150, "costPerKwh": 0.5});
    let fence = serde_json::from_value(fence).unwrap();
    f.store
        .create_geofence("p", "v", &fence, "home", 1)
        .unwrap();

    let shown = || {
        let charges = f.store.earlier_charges("p", "v").unwrap().into_iter();
        let shown = charges.map(|row| (row.geofence_name, row.address.is_some(), row.cost));
        shown.collect::<Vec<_>>()
    };
    let home = |cost: f64| (Some("Home".to_string()), true, Some(cost));
    assert_eq!(
        shown(),
        [home(12.0), (None, true, None), (None, false, None)]
    );

    let id = f.store.earlier_charges("p", "v").unwrap()[1].id.clone();
    let enter = |cost| {
        let saved = f.store.override_energy_cost("p", "v", &id, cost, None, 2);
        saved.unwrap().unwrap().cost
    };
    assert_eq!(enter(Some(33.0)), Some(33.0));
    let stats = f.store.vehicle_statistics("p", "v", at(40)).unwrap();
    let march = stats.months.last().unwrap();
    assert_eq!((march.charge_estimated_count, march.charge_cost), (3, 45.0));
    assert_eq!(enter(None), None);
}

#[test]
fn charges_are_worked_out_with_the_battery_that_nio_measured() {
    let f = Fixture::new("battery");
    let at = |hours: i64| MORNING + hours * HOUR;
    for (hours, state, soc) in [(1, 3, 50.0), (2, 3, 60.0), (3, 2, 60.0)] {
        f.sample(at(hours), state, soc);
    }
    f.store
        .sync_energy_from_positions("p", "v", None, 1)
        .unwrap();
    let charged = || {
        let list = f.store.list_energy_sessions("p", "v", None).unwrap();
        list.sessions[0].energy_kwh
    };
    assert_eq!(charged(), Some(7.5), "75 kWh until something is known");
    f.trips(&[(at(-5), 70.0, 60.0), (at(5), 60.0, 55.0)], 82.0);
    f.store.refresh_measured_capacity("p", "v", 2).unwrap();
    assert_eq!(charged(), Some(8.2));
}

#[test]
fn what_a_month_took_comes_from_the_battery_not_from_nios_report() {
    let f = Fixture::new("used");
    let at = |hours: i64| MORNING + hours * HOUR;
    // The report counts the charge as if the car had used it.
    let report = DayUse {
        km: 90.0,
        kwh: 100.0,
    };
    let days = [("2026-03-01".to_string(), report)].into();
    let saved = f.store.save_month_use("p", "v", "2026-03", days, 1);
    saved.unwrap();
    let used = || {
        let stats = f.store.vehicle_statistics("p", "v", at(40)).unwrap();
        let march = stats.months.last().unwrap();
        (march.used_km, march.used_kwh)
    };
    // 20, 10 and 10 % on the way, 2 % while parked, and a charge.
    let trips = [
        (at(0), 90.0, 70.0),
        (at(9), 68.0, 58.0),
        (at(20), 90.0, 80.0),
    ];
    f.trips(&trips, 80.0);
    assert_eq!(used(), (90.0, 33.6));
    let archive = f.store.swap_archive("p", "v").unwrap();
    let day = archive.days["2026-03-01"];
    assert_eq!(
        (day.km, day.kwh.round()),
        (60.0, 26.0),
        "of each battery too"
    );

    // A trip that has not been read yet would be missing.
    let unread = ListedTrip {
        id: "unread".into(),
        start_at: at(30),
        end_at: at(31),
        distance_km: 30.0,
    };
    let saved = f.store.save_trip_list("p", "v", "2026-03", &[unread], 2);
    saved.unwrap();
    assert_eq!(used(), (90.0, 100.0));
}
