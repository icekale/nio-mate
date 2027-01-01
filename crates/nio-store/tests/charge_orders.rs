use nio_core::{CostSource, EnergySessionRecord, EnergySource, SessionSource};
use nio_store::swap_readings::Charge;
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::{EnergyListQuery, GeofenceInput, Store};
use serde_json::json;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// 2026-03-01 08:00 in Shanghai.
const MORNING: i64 = 1_772_323_200_000;

struct Fixture {
    store: Store,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nio-paid-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
        Self { store, dir }
    }

    /// A trip of an hour for each `(start, from %, to %)`, with a battery of 100 kWh.
    fn trips(&self, trips: &[(i64, f64, f64)]) {
        let listed = trips.iter().map(|(at, ..)| ListedTrip {
            id: at.to_string(),
            start_at: *at,
            end_at: at + HOUR,
            distance_km: 30.0,
        });
        let listed: Vec<_> = listed.collect();
        let saved = self.store.save_trip_list("p", "v", "2026-03", &listed, 1);
        saved.unwrap();
        for (at, from, to) in trips {
            let charge = |soc: f64| Some(Charge { soc, kwh: soc });
            let reading = TripReading {
                kwh: from - to,
                start: charge(*from),
                end: charge(*to),
                ..Default::default()
            };
            let (id, read) = (at.to_string(), Some(&reading));
            let saved = self.store.save_trip_reading("p", "v", &id, read, 1);
            saved.unwrap();
        }
    }

    /// Plugged in from `at` for half an hour, as this app sees it every ten minutes.
    fn charge(&self, at: i64) {
        for (minutes, state, soc) in [(0, 3, 50.0), (10, 3, 60.0), (20, 3, 70.0), (30, 2, 80.0)] {
            let position = serde_json::from_value(json!({
                "profile": "p", "vehicleId": "v", "ts": at + minutes * MINUTE, "lat": 31.0,
                "lng": 121.5, "soc": soc, "mileage": 1000, "vehicleState": state,
                "chargeState": state / 3,
            }));
            self.store.record_vehicle_log(&position.unwrap()).unwrap();
        }
        self.sync();
    }

    fn sync(&self) {
        let synced = self.store.sync_energy_from_positions("p", "v", None, 2);
        synced.unwrap();
    }

    fn order(&self, number: &str, at: i64, price: &str, more: serde_json::Value) {
        let mut order = json!({
            "orderType": "pe_shaman", "orderNo": number, "vehicleId": "v", "priceCash": price,
            "createTime": at, "orderStatus": "3", "orderStatusName": "充电已完成，已支付",
            "resourceAddress": "城北体育中心超充站", "isRight": false,
        });
        for (key, value) in more.as_object().into_iter().flatten() {
            order[key] = value.clone();
        }
        self.store.record_orders_to_db("p", &[order], 1).unwrap();
        self.store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    }

    /// Oldest first.
    fn listed(&self) -> Vec<EnergySessionRecord> {
        let all = EnergyListQuery::default();
        let list = self.store.list_energy_history("p", "v", &all, 100, 0);
        let mut rows = list.unwrap().sessions;
        rows.reverse();
        rows
    }

    /// The count, those of them that are only worked out, the cost and the kWh of March.
    fn march(&self) -> (i64, i64, f64, f64) {
        let stats = self.store.vehicle_statistics("p", "v", MORNING + 90 * HOUR);
        let months = stats.unwrap().months;
        let row = months.last().unwrap();
        (
            row.charge_count,
            row.charge_estimated_count,
            row.charge_cost,
            row.charge_energy_kwh,
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_recorded_charge_costs_what_was_paid_for_it() {
    let f = Fixture::new("recorded");
    let fence = GeofenceInput {
        name: Some("城北".to_string()),
        lat: Some(31.0),
        lng: Some(121.5),
        radius_m: Some(200.0),
        cost_per_kwh: Some(1.0),
        ..Default::default()
    };
    f.store.create_geofence("p", "v", &fence, "g", 1).unwrap();
    f.charge(MORNING + 2 * HOUR);
    let charge = || f.listed().pop().unwrap();
    assert_eq!(charge().cost_source, CostSource::Geofence);
    let kwh = charge().energy_kwh;

    // The order list is read later. This app first saw the car charge ten minutes after it began.
    f.order("1", MORNING + 2 * HOUR - 10 * MINUTE, "32.46", json!({}));
    let paid = charge();
    assert_eq!(
        (paid.cost, paid.cost_source),
        (Some(32.46), CostSource::Order)
    );
    assert_eq!(paid.station_name.as_deref(), Some("城北体育中心超充站"));
    assert_eq!(
        (paid.source, paid.energy_kwh),
        (SessionSource::Positions, kwh)
    );
    // Started again after an interruption: both were paid.
    f.order("2", MORNING + 2 * HOUR + 12 * MINUTE, "5.5", json!({}));
    assert_eq!(charge().cost, Some(37.96));
    assert_eq!(charge().order_no.as_deref(), Some("1,2"));
    // The next reading of the car keeps it, and what the owner entered comes first.
    f.sync();
    assert_eq!(f.listed(), [charge()]);
    assert_eq!(charge().cost, Some(37.96));
    assert_eq!(f.march().2, 37.96);
    let (id, cost) = (charge().id, Some(20.0));
    let entered = f.store.override_energy_cost("p", "v", &id, cost, None, 3);
    assert_eq!(entered.unwrap().unwrap().cost, Some(20.0));
    f.sync();
    assert_eq!(charge().cost_source, CostSource::Manual);
}

#[test]
fn an_order_from_before_the_last_drive_is_not_for_the_charge_at_home() {
    let f = Fixture::new("drove");
    // Charged on the way at 9:20 and drove home from 9:40 to 10:00, where it was plugged in.
    f.trips(&[(MORNING, 80.0, 60.0)]);
    let home = [ListedTrip {
        id: "home".to_string(),
        start_at: MORNING + 100 * MINUTE,
        end_at: MORNING + 120 * MINUTE,
        distance_km: 20.0,
    }];
    f.store
        .save_trip_list("p", "v", "2026-04", &home, 1)
        .unwrap();
    f.charge(MORNING + 130 * MINUTE);
    f.order("1", MORNING + 80 * MINUTE, "9.49", json!({}));
    let found = f.listed();
    let found: Vec<_> = found.iter().map(|row| (row.source, row.cost)).collect();
    assert_eq!(
        found,
        [
            (SessionSource::ChargeOrder, Some(9.49)),
            (SessionSource::Positions, None)
        ]
    );
}

#[test]
fn a_charge_between_two_trips_gets_the_time_and_the_cost_of_its_order() {
    let f = Fixture::new("between");
    // From 50 to 90 % between 9:00 and 20:00, and from 60 to 80 % until the next morning.
    f.trips(&[
        (MORNING, 80.0, 50.0),
        (MORNING + 12 * HOUR, 90.0, 60.0),
        (MORNING + 25 * HOUR, 80.0, 70.0),
    ]);
    assert_eq!(f.march(), (2, 2, 0.0, 60.0));
    let paid_at = MORNING + 5 * HOUR;
    f.order("1", paid_at, "52", json!({}));
    let [paid, guessed] = &f.listed()[..] else {
        panic!("{:?}", f.listed());
    };
    assert_eq!(
        (paid.source, paid.start_at),
        (SessionSource::ChargeOrder, paid_at)
    );
    assert_eq!((paid.cost, paid.end_at), (Some(52.0), None));
    assert_eq!(
        (paid.energy_kwh, paid.energy_source),
        (Some(40.0), EnergySource::Trips)
    );
    assert_eq!((guessed.source, guessed.cost), (SessionSource::Trips, None));
    // It certainly happened, so it is no longer only worked out.
    assert_eq!(f.march(), (2, 1, 52.0, 60.0));
    let bills = f.store.vehicle_statistics("p", "v", MORNING + 90 * HOUR);
    let bill = &bills.unwrap().bills[0];
    assert_eq!(bill.place.as_deref(), Some("城北体育中心超充站"));
    assert!(!bill.estimated);
    let detail = f.store.get_energy_session("p", "v", &paid.id).unwrap();
    assert_eq!(&detail.unwrap().session, paid);
}

#[test]
fn an_order_counts_even_when_the_car_shows_no_charge() {
    let f = Fixture::new("unseen");
    f.trips(&[(MORNING, 80.0, 60.0), (MORNING + 30 * HOUR, 60.0, 50.0)]);
    let at = MORNING + 13 * HOUR;
    f.order("7", at, "32.46", json!({}));
    let [row] = &f.listed()[..] else {
        panic!("{:?}", f.listed());
    };
    assert_eq!(
        (row.start_at, row.cost, row.energy_kwh),
        (at, Some(32.46), None)
    );
    assert_eq!(f.march(), (1, 0, 32.46, 0.0));
    let stats = f.store.vehicle_statistics("p", "v", at).unwrap();
    let check = stats.order_check.unwrap();
    assert_eq!(
        (check.orders, check.charges, check.charges_paid),
        (0, 1, 32.46)
    );
    let summary = f.store.summarize_energy("p", "v", None).unwrap();
    assert_eq!(summary.bucket.charge_cost, 32.46);
    assert_eq!(summary.avg_cost_per_kwh, None, "nobody knows how many kWh");
    // The owner can correct it, and take that back.
    let enter = |cost| {
        f.store
            .override_energy_cost("p", "v", &row.id, cost, None, 3)
    };
    assert_eq!(enter(Some(0.0)).unwrap().unwrap().cost, Some(0.0));
    assert_eq!(f.march().2, 0.0);
    assert_eq!(enter(None).unwrap().unwrap().cost, Some(32.46));
}

#[test]
fn only_paid_charges_of_this_car_count() {
    let f = Fixture::new("others");
    f.trips(&[(MORNING, 80.0, 60.0)]);
    let at = MORNING + 5 * HOUR;
    f.order(
        "1",
        at,
        "10",
        json!({"orderStatus": "9", "orderStatusName": "已取消"}),
    );
    f.order(
        "2",
        at,
        "10",
        json!({"orderStatus": "2", "orderStatusName": "待支付"}),
    );
    f.order("3", at, "10", json!({"vehicleId": "other"}));
    f.order("4", at, "10", json!({"vehicleId": null}));
    f.order("5", at, "10", json!({"orderType": "pe_charging_pile"}));
    assert_eq!(f.listed(), []);
    // A benefit of the owner covered it.
    f.order("6", at, "10", json!({"isRight": true}));
    assert_eq!(f.listed()[0].cost, Some(0.0));
}

#[test]
fn an_order_moves_to_the_charge_that_fits_better() {
    let f = Fixture::new("moves");
    let at = MORNING + 2 * HOUR;
    f.charge(at + 90 * MINUTE);
    f.order("1", at + 5 * MINUTE, "12", json!({}));
    let costs = || -> Vec<_> { f.listed().iter().map(|row| row.cost).collect() };
    assert_eq!(costs(), [Some(12.0)]);
    // Found later, in the samples of another device.
    f.charge(at);
    assert_eq!(costs(), [Some(12.0), None]);
}
