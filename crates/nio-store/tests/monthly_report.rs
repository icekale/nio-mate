use nio_store::Store;
use serde_json::json;

const HOUR: i64 = 3_600_000;
/// Midnight in Shanghai on the first of the month.
const JAN: i64 = 1_767_196_800_000;
const FEB: i64 = 1_769_875_200_000;
const MAR: i64 = 1_772_294_400_000;

struct Fixture {
    store: Store,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nio-report-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
        Self { store, dir }
    }

    fn seen(&self, car: &str, at: i64) {
        let position = serde_json::from_value(json!({
            "profile": "p", "vehicleId": car, "ts": at, "lat": 31.0, "lng": 121.5,
            "soc": 80, "mileage": 1000, "vehicleState": 2,
        }));
        self.store.record_vehicle_log(&position.unwrap()).unwrap();
    }

    fn energy(&self, car: &str, kind: &str, at: i64, cost: Option<f64>) {
        let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                station_name, cost, created_at, updated_at)
             VALUES (?1, 'p', ?2, ?3, 'swap_order', ?4, '示例换电站', ?5, 0, 0)";
        let id = format!("{car}-{kind}-{at}");
        let row = (id, car, kind, at, cost);
        self.store.connection().execute(sql, row).unwrap();
    }

    fn drive(&self, car: &str, at: i64, km: f64) {
        let sql = "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km,
                duration_min)
             VALUES (?1, 'p', ?2, ?3, ?3 + 3600000, ?4, 60)";
        let row = (format!("{car}-{at}"), car, at, km);
        self.store.connection().execute(sql, row).unwrap();
    }

    fn report(&self, cars: &[(&str, &str)], month: &str, now: i64) -> Option<(String, String)> {
        self.report_in(false, cars, month, now)
    }

    fn report_in(
        &self,
        english: bool,
        cars: &[(&str, &str)],
        month: &str,
        now: i64,
    ) -> Option<(String, String)> {
        let owned = |(id, name): &(&str, &str)| (id.to_string(), name.to_string());
        let cars: Vec<_> = cars.iter().map(owned).collect();
        let report = self.store.monthly_report("p", &cars, month, now, english);
        let report = report.unwrap();
        report.map(|report| (report.title, report.body))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn two_cars_are_added_up_and_compared_with_the_month_before() {
    let f = Fixture::new("two");
    for (car, january, february) in [("a", 900.0, 1200.0), ("b", 700.0, 660.4)] {
        f.seen(car, JAN + HOUR);
        f.drive(car, JAN + 50 * HOUR, january);
        f.drive(car, FEB + 50 * HOUR, february);
    }
    f.energy("a", "swap", JAN + 9 * HOUR, Some(500.0));
    // The last hour of February belongs to it, the first of March does not.
    f.energy("a", "swap", MAR - HOUR, Some(210.5));
    f.energy("a", "swap", MAR + HOUR, Some(99.0));
    f.energy("a", "charge", FEB + 9 * HOUR, Some(52.0));
    f.energy("b", "charge", FEB + 9 * HOUR, Some(98.0));
    let rent = json!({"costs": [{"kind": "battery", "amount": 728, "per": "month", "from": "2025-12-10"}]});
    let rent = serde_json::from_value(rent).unwrap();
    f.store.save_fixed_costs("p", "a", rent, 1).unwrap();

    let cars = [("a", "ES6"), ("b", "ET5")];
    let (title, body) = f.report(&cars, "2026-02", MAR + 9 * HOUR).unwrap();
    assert_eq!(title, "2 月用车月报");
    assert_eq!(
        body,
        "两辆车共 1,860 km，花费 ¥1,089\n比上月多开 260 km，少花 ¥140\n\
         ES6：1,200 km，换电 1 次 ¥211，充电 1 次 ¥52\nET5：660 km，充电 1 次 ¥98\n固定支出 ¥728"
    );
    assert!(!body.contains("示例换电站"), "no places leave the house");
    let english = f.report_in(true, &cars, "2026-02", MAR + 9 * HOUR);
    let (title, body) = english.unwrap();
    assert_eq!(title, "Driving report for February");
    assert_eq!(
        body,
        "2 cars: 1,860 km, ¥1,089 spent\n260 km more and ¥140 less than the month before\n\
         ES6: 1,200 km, 1 swap ¥211, 1 charge ¥52\nET5: 660 km, 1 charge ¥98\nFixed costs ¥728"
    );
    assert_eq!(f.report(&cars, "2025-10", MAR), None);
}

#[test]
fn one_car_with_a_partial_month_says_since_when_and_is_not_compared() {
    let f = Fixture::new("one");
    f.seen("a", FEB + 25 * 24 * HOUR + HOUR);
    f.drive("a", FEB + 26 * 24 * HOUR, 81.0);
    f.energy("a", "swap", JAN + 9 * HOUR, Some(500.0));
    f.energy("a", "charge", FEB + 26 * 24 * HOUR, None);

    let (title, body) = f
        .report(&[("a", "ES6")], "2026-02", MAR - 12 * HOUR)
        .unwrap();
    assert_eq!(title, "2 月用车月报（至今）");
    assert_eq!(
        body,
        "81 km\n充电 1 次\n里程和充电从 2 月 26 日开始记录\n1 次没有费用记录，未计入花费"
    );
    let english = f.report_in(true, &[("a", "ES6")], "2026-02", MAR - 12 * HOUR);
    let (title, body) = english.unwrap();
    assert_eq!(title, "Driving report for February (so far)");
    assert_eq!(
        body,
        "81 km\n1 charge\ndistance and charging recorded since February 26\n\
         1 without a cost, not included"
    );
}

#[test]
fn fixed_costs_are_spread_like_on_the_page() {
    // The same cases as in src/lib/fixed-costs.test.ts.
    let near = |cost: serde_json::Value, first: &str, last: &str, expected: f64| {
        let cost: nio_store::fixed_costs::FixedCost = serde_json::from_value(cost).unwrap();
        let value = cost.between(first, last);
        assert!((value - expected).abs() < 0.005, "{value} != {expected}");
    };
    let rent = json!({"kind": "battery", "amount": 700, "per": "month", "from": "2024-03-15", "to": "2024-06-10"});
    near(rent.clone(), "2024-04-01", "2024-04-30", 700.0);
    let year = 700.0 * (17.0 / 31.0 + 2.0 + 10.0 / 30.0);
    near(rent, "2024-01-01", "2024-12-31", year);

    let mut insurance =
        json!({"kind": "insurance", "amount": 6000, "per": "year", "from": "2023-08-20"});
    near(insurance.clone(), "2023-08-20", "2024-08-19", 6000.0);
    near(insurance.clone(), "2024-08-20", "2026-08-19", 12_000.0);
    insurance["to"] = json!("2023-08-29");
    near(insurance, "2023-01-01", "2026-12-31", 6000.0 * 10.0 / 366.0);

    let mut upgrade = json!({"kind": "other", "name": "升级", "amount": 900, "per": "once", "from": "2025-09-17", "to": "2025-10-16"});
    near(
        upgrade.clone(),
        "2025-10-01",
        "2025-10-31",
        900.0 * 16.0 / 30.0,
    );
    upgrade["to"] = json!(null);
    near(upgrade.clone(), "2025-09-17", "2025-09-17", 900.0);
    near(upgrade, "2025-09-18", "2025-12-31", 0.0);
}

#[test]
fn a_car_left_out_of_the_totals_is_not_in_the_report() {
    let f = Fixture::new("left-out");
    for car in ["a", "other"] {
        f.energy(car, "swap", FEB + 9 * HOUR, Some(80.0));
    }
    let body = || f.report(&[("a", "ES8")], "2026-02", MAR).unwrap().1;
    assert!(body().contains("老伙伴"), "{}", body());
    let leave_out = |out| {
        let store = &f.store;
        store.save_companion("p", "other", None, None, Some(out), MAR)
    };
    leave_out(true).unwrap();
    assert!(!body().contains("老伙伴"), "{}", body());
    leave_out(false).unwrap();
    assert!(body().contains("老伙伴"), "{}", body());
}
