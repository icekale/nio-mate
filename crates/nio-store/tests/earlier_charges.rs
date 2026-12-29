use nio_store::swap_readings::Charge;
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::{EnergyListQuery, Store};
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
    assert_eq!(
        stats.bills.len(),
        2,
        "nothing without a price among the bills"
    );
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
