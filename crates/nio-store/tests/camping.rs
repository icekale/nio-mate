use nio_store::camping::CampingRecord;
use nio_store::Store;
use serde_json::{json, Value};

const MIN: i64 = 60_000;
/// 2026-10-01 18:00 in China.
const EVENING: i64 = 1_790_848_800_000;

struct Car {
    dir: std::path::PathBuf,
    store: Store,
}

impl Car {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nio-camping-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
        Self { dir, store }
    }

    /// `state` is 1 for driving, 2 for standing and 3 for charging.
    fn at(&self, minute: i64, state: f64, soc: f64, details: Value) {
        let charging = if state == 3.0 { 1.0 } else { 0.0 };
        let pos = serde_json::from_value(json!({
            "profile": "p", "vehicleId": "a", "ts": EVENING + minute * MIN, "lat": 30.5, "lng": 119.5,
            "soc": soc, "mileage": 1000.0, "vehicleState": state, "chargeState": charging,
            "outsideTemp": 10.0 - minute as f64 / 100.0,
        }))
        .unwrap();
        self.store.record_vehicle_log(&pos).unwrap();
        self.store
            .record_sample_details("p", "a", pos.ts, &details)
            .unwrap();
    }

    fn records(&self) -> Vec<CampingRecord> {
        self.store.camping_records("p", "a").unwrap()
    }
}

impl Drop for Car {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn off() -> Value {
    json!({"camping": 0})
}
fn camping() -> Value {
    json!({"camping": 1.0})
}

#[test]
fn a_night_out_counts_only_the_time_it_was_on() {
    let car = Car::new("night");
    car.at(-60, 1.0, 82.0, off());
    car.at(-10, 2.0, 80.0, off());
    assert!(car.records().is_empty());
    for step in 0..=12 {
        car.at(step * 60, 2.0, 80.0 - step as f64, camping());
    }
    car.at(780, 2.0, 67.5, off());
    // Breakfast: nothing on for two hours, which is no new record.
    car.at(900, 2.0, 67.0, camping());
    car.at(960, 1.0, 66.0, off());
    car.at(1000, 2.0, 60.0, off());

    let records = car.records();
    assert_eq!(records.len(), 1);
    let night = &records[0];
    let minute = |ts: i64| (ts - EVENING) / MIN;
    assert_eq!(minute(night.start_at), 0);
    assert_eq!(night.end_at.map(minute), Some(960));
    assert_eq!((night.minutes, night.camping_minutes), (840, 840));
    assert_eq!((night.nights, night.discharge_minutes), (1, 0));
    assert_eq!((night.start_soc, night.end_soc), (Some(80.0), Some(67.0)));
    // The last hour ends with the car on the road, which says nothing about standing.
    assert_eq!((night.used_soc, night.used_minutes), (12.5, 780));
    assert_eq!(night.used_kwh, 9.38, "of 75 kWh");
    assert!(!night.charged);
    assert_eq!(night.discharge_kwh, None, "no power was reported");
    assert_eq!(night.outside, Some((1.0, 10.0)));
}

#[test]
fn it_goes_on_until_a_sample_says_otherwise() {
    let car = Car::new("on");
    car.at(0, 2.0, 80.0, camping());
    assert_eq!(car.records()[0].end_at, None, "only just turned on");
    // The widget does not say anything about the modes.
    car.at(5, 2.0, 80.0, json!({"climate": true}));
    car.at(10, 2.0, 79.5, camping());
    let records = car.records();
    assert_eq!((records[0].minutes, records[0].end_at), (10, None));
    car.at(15, 2.0, 79.5, off());
    assert_eq!(car.records()[0].end_at, Some(EVENING + 15 * MIN));
}

#[test]
fn power_for_others_is_added_up_and_charging_hides_what_was_used() {
    let car = Car::new("power");
    car.at(
        0,
        2.0,
        80.0,
        json!({"camping": 0, "v2l": 1, "v2lPower": 2000.0}),
    );
    car.at(
        30,
        2.0,
        78.5,
        json!({"camping": 0, "v2l": 1, "v2lPower": 1000.0}),
    );
    car.at(
        60,
        3.0,
        78.0,
        json!({"camping": 1, "v2l": 1, "v2lPower": 0}),
    );
    car.at(90, 3.0, 85.0, camping());
    car.at(120, 2.0, 92.0, camping());
    car.at(150, 2.0, 91.0, off());
    let record = &car.records()[0];
    assert_eq!((record.discharge_minutes, record.camping_minutes), (90, 90));
    assert_eq!(record.discharge_kwh, Some(1.0), "750 and 250 Wh");
    assert_eq!(record.max_discharge_w, Some(2000.0));
    assert_eq!((record.used_soc, record.used_minutes), (2.5, 60));
    assert!(record.charged);
    assert_eq!(record.nights, 0);
}

#[test]
fn volts_and_amperes_decide_when_both_are_there() {
    let car = Car::new("volts");
    let feeding = json!({"camping": 0, "v2lPower": 2.2, "v2lVoltage": 220.0, "v2lCurrent": 10.0});
    car.at(0, 2.0, 80.0, feeding.clone());
    car.at(60, 2.0, 77.0, feeding);
    car.at(61, 2.0, 77.0, off());
    assert_eq!(car.records()[0].max_discharge_w, Some(2200.0));
    assert_eq!(car.records()[0].discharge_kwh, Some(2.24));
}

#[test]
fn the_same_spot_days_later_is_another_record() {
    let car = Car::new("again");
    for day in [0, 3] {
        let from = day * 1440;
        car.at(from, 2.0, 80.0 - day as f64, camping());
        car.at(from + 60, 2.0, 79.0 - day as f64, off());
    }
    let records = car.records();
    assert_eq!(records.len(), 2);
    assert!(records[0].start_at > records[1].start_at, "newest first");
    // A long silence is not counted, whatever it was like before and after.
    car.at(5 * 1440, 2.0, 70.0, camping());
    car.at(5 * 1440 + 420, 2.0, 60.0, camping());
    assert_eq!(car.records()[0].minutes, 0);
}

#[test]
fn power_in_old_snapshots_moves_to_the_samples() {
    let car = Car::new("snapshots");
    let snapshot = |minute: i64, soc: Value| {
        let raw = json!({"data": {"status": {"soc_status": soc}}});
        let at = EVENING + minute * MIN;
        car.store
            .record_vehicle_snapshot(Some("p"), Some("a"), at, None, None, None, Some(&raw))
            .unwrap();
    };
    for minute in [0, 30, 60] {
        car.at(minute, 2.0, 80.0, off());
    }
    snapshot(0, json!({"v2l_status": 1, "v2l_dischrg_pwr": 1500.0}));
    snapshot(30, json!({"v2l_status": 1}));
    snapshot(60, json!({"v2l_status": 0, "v2l_dischrg_pwr": 0.0}));
    assert!(car.records().is_empty());
    assert_eq!(car.store.keep_discharge_readings().unwrap(), 2);
    assert_eq!(car.store.keep_discharge_readings().unwrap(), 0, "only once");
    let record = &car.records()[0];
    assert_eq!((record.discharge_minutes, record.camping_minutes), (60, 0));
    assert_eq!(
        record.discharge_kwh,
        Some(0.75),
        "the second one had no power"
    );
}
