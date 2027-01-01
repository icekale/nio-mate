use nio_store::reconcile::{Pair, Why};
use nio_store::swap_readings::{Charge, DayUse, MonthCounts};
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::Store;
use serde_json::json;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// 2026-03-01 00:00 in Shanghai.
const MARCH: i64 = 1_772_294_400_000;
const APRIL: i64 = MARCH + 31 * DAY;
const MAY: i64 = APRIL + 30 * DAY;

struct Fixture {
    store: Store,
    dir: std::path::PathBuf,
    odometer: std::cell::Cell<f64>,
    listed: std::cell::RefCell<Vec<ListedTrip>>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nio-reconcile-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
        store.save_imported("p", "v", 1).unwrap();
        Self {
            store,
            dir,
            odometer: 1000.0.into(),
            listed: Default::default(),
        }
    }

    /// One more trip of 30 km in an hour for each `(start, from %, to %)`, with a battery of 100 kWh.
    fn trips(&self, month: &str, trips: &[(i64, f64, f64)]) {
        let id = |at: i64| at.to_string();
        let mut listed = self.listed.borrow_mut();
        listed.extend(trips.iter().map(|(at, ..)| ListedTrip {
            id: id(*at),
            start_at: *at,
            end_at: at + HOUR,
            distance_km: 30.0,
        }));
        let from = if month == "2026-03" { MARCH } else { APRIL };
        let listed = listed.iter().filter(|trip| trip.start_at >= from);
        let listed: Vec<_> = listed.cloned().collect();
        let saved = self.store.save_trip_list("p", "v", month, &listed, 1);
        saved.unwrap();
        for (at, from, to) in trips {
            let charge = |soc: f64| Some(Charge { soc, kwh: soc });
            let reading = TripReading {
                kwh: from - to,
                start: charge(*from),
                end: charge(*to),
                odometer: Some(self.odometer.get()),
                ..Default::default()
            };
            self.odometer.set(self.odometer.get() + 30.0);
            let read = Some(&reading);
            let saved = self.store.save_trip_reading("p", "v", &id(*at), read, 1);
            saved.unwrap();
        }
    }

    fn report(&self, month: &str, km: f64, swaps: i64, charges: i64, charge_kwh: f64) {
        let days = [(format!("{month}-02"), DayUse { km, kwh: 20.0 })].into();
        let counted = MonthCounts {
            swaps: Some(swaps),
            charges: Some(charges),
            charge_kwh: Some(charge_kwh),
        };
        let saved = self
            .store
            .save_month_use("p", "v", month, days, counted, MAY);
        saved.unwrap();
    }

    fn order(&self, number: &str, at: i64, price: &str) {
        let order = json!({
            "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "v",
            "priceCash": price, "createTime": at / 1000, "orderStatus": "100",
            "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
        });
        self.store.record_orders_to_db("p", &[order], 1).unwrap();
    }

    /// What differs in each month, oldest first.
    fn found(&self) -> Vec<(String, &'static str, Vec<Why>)> {
        let stats = self.store.vehicle_statistics("p", "v", MAY + DAY).unwrap();
        let checks = stats.checks.into_iter();
        let found = checks.flat_map(|check| {
            let month = check.month;
            let differences = check.differences.into_iter();
            differences.map(move |found| (month.clone(), found.of, found.why))
        });
        found.collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_month_is_compared_once_it_is_over_and_known_here() {
    let f = Fixture::new("known");
    // Only the distance of each day is left of February, and it comes from the report itself.
    f.report("2026-02", 500.0, 0, 2, 80.0);
    f.trips(
        "2026-03",
        &[
            (MARCH + 9 * HOUR, 90.0, 80.0),
            (MARCH + 30 * HOUR, 79.0, 70.0),
        ],
    );
    f.report("2026-03", 61.0, 0, 0, 0.0);
    let checks = || {
        let stats = f.store.vehicle_statistics("p", "v", MAY + DAY).unwrap();
        stats.checks
    };
    let [february, march] = &checks()[..] else {
        panic!("{:?}", checks());
    };
    assert_eq!((february.km, february.charge), (None, None));
    assert_eq!((february.charges, february.charged), (Some(2), Some(80.0)));
    let pair = |here, nio| Some(Pair { here, nio });
    assert_eq!((march.km, march.swaps), (pair(60.0, 61.0), pair(0.0, 0.0)));
    assert_eq!((march.charge, march.charged), (pair(0.0, 0.0), None));
    assert_eq!(f.found(), []);
    // In the same month nothing is final, and there is no number for a month without a report.
    let stats = f.store.vehicle_statistics("p", "v", MARCH + 3 * DAY);
    assert_eq!(stats.unwrap().checks.len(), 1);

    // As read by an earlier version, which kept only the days: it is asked for again, once.
    let unread = || f.store.unread_months("p", "v", MAY + 2 * DAY).unwrap();
    assert!(!unread().contains(&"2026-03".to_string()));
    let saved = f.store.read_document("p", "v", "swap_readings").unwrap();
    let mut saved = saved.unwrap();
    saved["months"]["2026-03"]
        .as_object_mut()
        .unwrap()
        .remove("counted");
    f.store
        .write_document("p", "v", "swap_readings", Some(&saved), 1)
        .unwrap();
    assert!(unread().contains(&"2026-03".to_string()));
    assert_eq!(checks()[1].swaps, None);
}

#[test]
fn nothing_is_compared_while_the_first_import_runs() {
    let f = Fixture::new("import");
    f.trips("2026-03", &[(MARCH + 9 * HOUR, 90.0, 80.0)]);
    f.report("2026-03", 900.0, 3, 9, 300.0);
    assert!(!f.found().is_empty());
    let none = None::<&serde_json::Value>;
    f.store
        .write_document("p", "v", "trip_months", none, 1)
        .unwrap();
    assert_eq!(f.found(), []);
}

#[test]
fn a_trip_or_swap_that_is_missing_here_is_named() {
    let f = Fixture::new("missing");
    let swapped = MARCH + 10 * HOUR;
    f.trips(
        "2026-03",
        &[
            (MARCH + 9 * HOUR, 90.0, 40.0),
            // Three minutes later it is full again: a swap that somebody else ordered.
            (swapped + 3 * MINUTE, 92.0, 80.0),
        ],
    );
    // 45 km without a trip, some time before the next one.
    f.odometer.set(f.odometer.get() + 45.0);
    let (left, back) = (swapped + HOUR + 3 * MINUTE, MARCH + 50 * HOUR);
    f.trips("2026-03", &[(back, 60.0, 50.0)]);
    f.report("2026-03", 135.0, 1, 0, 0.0);
    let gap = Why::Gap {
        from: left,
        to: back,
        km: 45.0,
    };
    let swap = Why::Unordered {
        at: swapped,
        kwh: 52.0,
    };
    let month = || "2026-03".to_string();
    assert_eq!(
        f.found(),
        [(month(), "km", vec![gap]), (month(), "swaps", vec![swap])]
    );
}

#[test]
fn a_charge_over_the_end_of_the_month_is_no_mistake() {
    let f = Fixture::new("across");
    f.trips(
        "2026-03",
        &[
            (MARCH + 9 * HOUR, 90.0, 60.0),
            (APRIL - 3 * HOUR, 58.0, 30.0),
        ],
    );
    // From 30 to 80 % in the night to April.
    f.trips("2026-04", &[(APRIL + 8 * HOUR, 80.0, 60.0)]);
    f.report("2026-03", 60.0, 0, 0, 0.0);
    f.report("2026-04", 30.0, 0, 1, 51.0);
    let across = |month: &str| (month.to_string(), "charge", vec![Why::Across]);
    assert_eq!(f.found(), [across("2026-03"), across("2026-04")]);
}

#[test]
fn a_charge_that_nio_left_out_or_that_took_days_is_told_apart() {
    let f = Fixture::new("charge");
    // Charged twice, by 50 and 40 kWh.
    let march = [
        (MARCH + 9 * HOUR, 90.0, 40.0),
        (MARCH + 20 * HOUR, 90.0, 50.0),
        (MARCH + 40 * HOUR, 90.0, 80.0),
    ];
    f.trips("2026-03", &march);
    f.report("2026-03", 90.0, 0, 1, 50.0);
    // Stood for four days at home, plugged in for the last night.
    let april = [
        (APRIL + 9 * HOUR, 78.0, 50.0),
        (APRIL + 106 * HOUR, 90.0, 80.0),
    ];
    f.trips("2026-04", &april);
    f.report("2026-04", 60.0, 0, 1, 52.0);
    let uncounted = Why::Uncounted { here: 2, nio: 1 };
    assert_eq!(
        f.found(),
        [
            ("2026-03".to_string(), "charge", vec![uncounted]),
            (
                "2026-04".to_string(),
                "charge",
                vec![Why::Parked { days: 4 }]
            ),
        ]
    );
}

#[test]
fn every_paid_order_is_in_the_costs() {
    let f = Fixture::new("orders");
    let check = || {
        let stats = f.store.vehicle_statistics("p", "v", MAY + DAY).unwrap();
        stats.order_check
    };
    assert_eq!(check(), None);
    f.order("1", MARCH + 9 * HOUR, "90");
    f.order("2", MARCH + 50 * HOUR, "80");
    f.store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    let id = "swap:p:v:2";
    let saved = f
        .store
        .override_energy_cost("p", "v", id, Some(60.0), None, 2);
    assert!(saved.unwrap().is_some());
    // Arrived since, and not booked yet.
    f.order("3", MARCH + 80 * HOUR, "70");
    let check = check().unwrap();
    assert_eq!((check.orders, check.paid), (3, 170.0));
    assert_eq!(check.missing, [MARCH + 80 * HOUR]);
    assert_eq!((check.changed, check.changed_by), (1, -20.0));
    // NIO has not said what was paid for any of them.
    assert_eq!(check.unsettled, 3);
}

#[test]
fn the_rest_of_the_day_of_the_first_trip_counts_too() {
    let f = Fixture::new("first-day");
    f.trips("2026-03", &[(MARCH + 20 * HOUR, 90.0, 80.0)]);
    let days = [("2026-03-01", 78.0), ("2026-02-28", 12.0)];
    for (day, km) in days {
        let used = [(day.to_string(), DayUse { km, kwh: 9.0 })].into();
        let none = MonthCounts::default();
        let saved = f.store.save_month_use("p", "v", &day[..7], used, none, MAY);
        saved.unwrap();
    }
    let stats = f.store.vehicle_statistics("p", "v", MAY + DAY).unwrap();
    let rows = stats.months.iter().map(|row| {
        let unlisted = row.drive_unlisted_km;
        (row.drive_count, row.drive_distance_km, unlisted)
    });
    let rows: Vec<_> = rows.collect();
    assert_eq!(rows, [(0, 12.0, 12.0), (1, 78.0, 48.0)]);
    assert_eq!(stats.days.last().unwrap().drive_distance_km, 78.0);
}
