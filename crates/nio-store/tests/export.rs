use nio_store::assisted_driving::{AssistedDriving, AssistedUse};
use nio_store::battery_rent::{RentBill, RentBills};
use nio_store::export::{Cell, Period, Remark, Summed, Table, CAMPING, DAYS, FIXED, MONTHS, STAYS};
use nio_store::fuel_prices::{petrol_car, ProvincePrice};
use nio_store::swap_readings::{Charge, DayUse, MonthCounts};
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::Store;

/// 2026-03-02 08:00 in Shanghai.
const AT: i64 = 1_772_409_600_000;
const DAY: i64 = 86_400_000;

fn column(table: &Table, name: &str) -> Vec<Cell> {
    let index = table
        .kind
        .columns
        .iter()
        .position(|(column, _)| *column == name);
    let index = index.unwrap_or_else(|| panic!("{name}"));
    table.rows.iter().map(|row| row[index].clone()).collect()
}

fn car(id: &str) -> Summed<'_> {
    Summed {
        profile: "p",
        vehicle: id,
        name: id,
        model: Some("ES9"),
        until: None,
        counted: true,
    }
}

#[test]
fn what_is_not_known_is_empty_and_not_0() {
    let dir = std::env::temp_dir().join(format!("nio-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let session = |id: &str, kind: &str, at: i64, kwh: Option<f64>, cost: Option<f64>| {
        let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
            energy_kwh, cost, created_at, updated_at) VALUES (?1, 'p', 'v', ?2, 'positions', ?3, ?4, ?5, 0, 0)";
        store
            .connection()
            .execute(sql, (id, kind, at, kwh, cost))
            .unwrap();
    };
    session("no price", "charge", AT, Some(20.0), None);
    session("free", "swap", AT + DAY, None, Some(0.0));
    session("half", "charge", AT + 2 * DAY, Some(20.0), Some(9.0));
    session("known", "charge", AT + 2 * DAY + 1, None, None);
    // Watched from the day before.
    let sql = "INSERT INTO positions (profile, vehicle_id, sampled_at, lat, lng)
        VALUES ('p', 'v', ?1, 31.0, 121.5)";
    store.connection().execute(sql, [AT - DAY]).unwrap();
    // Of the oldest months NIO only has the distance of each day.
    let used = DayUse { km: 50.0, kwh: 0.0 };
    let days = [("2026-02-10".to_string(), used)].into();
    let saved = store.save_month_use("p", "v", "2026-02", days, MonthCounts::default(), 1);
    saved.unwrap();

    let table = |name| {
        store
            .export_table("p", "v", name, AT + 9 * DAY, None)
            .unwrap()
            .unwrap()
    };
    let (days, months) = (table(DAYS), table(MONTHS));
    let (empty, number) = (Cell::Empty, Cell::Number);
    assert_eq!(column(&days, "日期").len(), 4);
    let of_days = |name| column(&days, name);
    // The first day is from before the car was watched: nobody knows whether it was charged then.
    let (none, some) = (|| number(0.0), |value| number(value));
    let first = |rest: [Cell; 3]| [vec![empty.clone()], rest.to_vec()].concat();
    let paid = [empty.clone(), none(), some(9.0)];
    assert_eq!(of_days("补能花费（元）"), first(paid));
    let charged = [some(20.0), none(), some(20.0)];
    assert_eq!(of_days("充电度数（kWh）"), first(charged));
    assert_eq!(of_days("充电次数"), first([1.0, 0.0, 2.0].map(number)));
    assert_eq!(of_days("换电次数"), [0.0, 0.0, 1.0, 0.0].map(number));
    assert_eq!(of_days("里程（km）"), [50.0, 0.0, 0.0, 0.0].map(number));
    for name in ["行程次数", "行驶时长（分钟）", "行驶耗电（kWh）"] {
        assert_eq!(of_days(name), first([none(), none(), none()]), "{name}");
    }
    assert_eq!(of_days("全部耗电（kWh）"), vec![empty.clone(); 4]);
    let of_months = |name| column(&months, name);
    assert_eq!(of_months("行程次数"), [empty.clone(), number(0.0)]);
    assert_eq!(of_months("充电花费（元）"), [empty.clone(), some(9.0)]);
    assert_eq!(of_months("换电花费（元）"), [0.0, 0.0].map(number));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_guessed_rent_is_told_from_a_bill_and_a_sold_car_costs_nothing_more() {
    let dir = std::env::temp_dir().join(format!("nio-export-rent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let order = serde_json::json!({"orderType": "nsom_so_maintenance", "orderNo": "1", "vehicleId": "v",
        "vinCode": "VIN", "createTime": 1_760_000_000});
    store.record_orders_to_db("p", &[order], 1).unwrap();
    let bill = RentBill {
        vin: "VIN".into(),
        from: "2026-01-02".into(),
        to: "2026-02-01".into(),
        amount: 728.0,
        wallet: false,
    };
    let bills = RentBills {
        checked_at: AT - 3 * DAY,
        bills: [("1".into(), Some(bill))].into(),
        ..Default::default()
    };
    store.save_rent_bills("p", "nio", &bills, AT).unwrap();
    let entered = serde_json::json!({"costs": [
        {"kind": "insurance", "amount": 6000, "per": "year", "from": "2025-06-01"},
        {"kind": "other", "name": "贴膜", "amount": 3000, "per": "once", "from": "2025-07-01"},
    ]});
    let entered = serde_json::from_value(entered).unwrap();
    store.save_fixed_costs("p", "v", entered, 1).unwrap();
    let table = |until| {
        let table = store.export_table("p", "v", FIXED, AT + 9 * DAY, until);
        table.unwrap().unwrap()
    };
    let text = |text: &str| Cell::Text(text.into());
    let now = table(None);
    assert_eq!(
        column(&now, "到哪天"),
        [
            Cell::Empty,
            text("2025-07-01"),
            text("2026-02-01"),
            text("2026-03-01")
        ]
    );
    assert_eq!(
        column(&now, "来源"),
        ["手动填写", "手动填写", "账单", "还没有账单"].map(Cell::Word)
    );
    // Its last record is from before the period without a bill.
    let sold = table(Some(AT - 40 * DAY));
    let last = [text("2026-01-21"), text("2025-07-01"), text("2026-02-01")];
    assert_eq!(column(&sold, "到哪天"), last);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_night_of_camping_has_its_own_row() {
    let dir = std::env::temp_dir().join(format!("nio-export-camp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // From 8 in the morning until the next one, with a kettle of 2 kW at the beginning.
    for hour in 0..=24 {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": AT + hour * DAY / 24, "lat": 30.5, "lng": 119.5,
            "soc": 80 - hour, "mileage": 1000.0, "vehicleState": 2.0, "outsideTemp": hour,
        });
        let position: nio_core::VehicleLogPosition = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
        let power = if hour == 0 { 2000.0 } else { 0.0 };
        let details =
            serde_json::json!({"camping": 1, "v2l": i32::from(hour == 0), "v2lPower": power});
        let saved = store.record_sample_details("p", "v", position.ts, &details);
        saved.unwrap();
    }
    let table = store.export_table("p", "v", CAMPING, AT + 2 * DAY, None);
    let table = table.unwrap().unwrap();
    for (name, value) in [
        ("结束时间", Cell::Empty),
        ("过夜（晚）", Cell::Number(1.0)),
        ("露营模式（分钟）", Cell::Number(1440.0)),
        ("起始电量（%）", Cell::Number(80.0)),
        ("结束电量（%）", Cell::Number(56.0)),
        ("最大放电功率（kW）", Cell::Number(2.0)),
        ("车外最低温度（°C）", Cell::Number(0.0)),
        ("车外最高温度（°C）", Cell::Number(24.0)),
    ] {
        assert_eq!(column(&table, name), [value], "{name}");
    }
}

#[test]
fn sums_share_out_what_is_paid_by_the_month_and_year() {
    let dir = std::env::temp_dir().join(format!("nio-sums-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Parked at home from 2 March on, the whole month.
    let at = |day: i64, state: f64| {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": AT + day * DAY, "lat": 31.2, "lng": 121.5,
            "soc": 80.0, "mileage": 1000.0, "vehicleState": state,
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    };
    (0..28).for_each(|day| at(day, 2.0));
    let fence = serde_json::json!({"name": "家", "lat": 31.2, "lng": 121.5, "radiusM": 100.0,
        "parking": {"monthlyFee": 300}});
    let fence = serde_json::from_value(fence).unwrap();
    store.create_geofence("p", "v", &fence, "g", 1).unwrap();
    let costs = serde_json::json!({"costs": [
        {"kind": "insurance", "amount": 3650, "per": "year", "from": "2026-01-01"},
        {"kind": "battery", "amount": 620, "per": "month", "from": "2026-03-01"},
        {"kind": "other", "name": "贴膜", "amount": 1000, "per": "once", "from": "2026-02-03"},
    ]});
    let costs = serde_json::from_value(costs).unwrap();
    store.save_fixed_costs("p", "v", costs, 1).unwrap();
    let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
        cost, created_at, updated_at) VALUES ('s', 'p', 'v', 'swap', 'swap_order', ?1, 80, 0, 0)";
    store.connection().execute(sql, [AT + DAY]).unwrap();

    let sums = |from, to, digits| {
        let period = Period {
            from,
            to,
            digits,
            now: AT + 60 * DAY,
        };
        store.sums(&[car("v")], &period).unwrap().0
    };
    let number = |numbers: &[f64]| {
        numbers
            .iter()
            .copied()
            .map(Cell::Number)
            .collect::<Vec<_>>()
    };
    // January has nothing but the insurance, and May has just begun.
    let months = sums(None, Some("2026-03-31"), 7);
    let keys = ["2026-01", "2026-02", "2026-03"].map(|key| Cell::Text(key.into()));
    assert_eq!(column(&months, "时间段"), keys);
    let fixed = number(&[310.0, 1280.0, 930.0]);
    assert_eq!(column(&months, "固定支出（元）"), fixed);
    assert_eq!(column(&months, "停车费（元）"), number(&[0.0, 0.0, 300.0]));
    let all = column(&months, "花费合计（元）");
    assert_eq!(all, number(&[310.0, 1280.0, 1310.0]));
    let whole = sums(None, Some("2026-03-31"), 0);
    assert_eq!(column(&whole, "花费合计（元）"), number(&[2900.0]));
    // Ten days: the rent of the parking place belongs to none of them.
    let days = sums(Some("2026-03-01"), Some("2026-03-10"), 0);
    assert_eq!(column(&days, "固定支出（元）"), number(&[300.0]));
    assert_eq!(column(&days, "停车费（元）"), number(&[0.0]));
    assert_eq!(column(&days, "花费合计（元）"), number(&[380.0]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_car_that_is_gone_has_left_its_last_place() {
    let dir = std::env::temp_dir().join(format!("nio-export-stay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Parked, driven for an hour, and parked again.
    for (hour, state) in [(0, 2), (5, 2), (6, 1), (7, 2), (12, 2)] {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": AT + hour * DAY / 24, "lat": 31.2, "lng": 121.5,
            "soc": 80, "mileage": 1000 + hour, "vehicleState": state,
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    }
    let ends = |until| {
        let table = store.export_table("p", "v", STAYS, AT + DAY, until);
        column(&table.unwrap().unwrap(), "结束时间")
    };
    let set_off = Cell::Time(AT + 6 * DAY / 24);
    assert_eq!(ends(None), [set_off.clone(), Cell::Empty]);
    let last = AT + 12 * DAY / 24;
    assert_eq!(ends(Some(last)), [set_off, Cell::Time(last)]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_model_is_found_in_what_a_car_is_called() {
    let found = |model, name| petrol_car(model, name).map(|car| (car.model, car.liters));
    assert_eq!(found(Some("ET5T"), "小白"), Some(("ET5T", 9.0)));
    assert_eq!(found(Some("ET5 Touring"), ""), Some(("ET5T", 9.0)));
    assert_eq!(found(None, "我的 es 8"), Some(("ES8", 10.2)));
    // An ONVO has nothing to be compared with unless its owner says so.
    assert_eq!(found(Some("L60"), "我的 ES6"), None);
    assert_eq!(found(None, "小白"), None);
}

#[test]
fn sums_have_what_the_page_shows_and_all_cars_together() {
    let dir = std::env::temp_dir().join(format!("nio-sums-all-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // Two trips of 100 km with 10 kWh each, charged in between without being seen.
    let trips = [(AT, 80.0), (AT + DAY, 90.0)];
    let listed = trips.map(|(at, _)| ListedTrip {
        id: at.to_string(),
        start_at: at,
        end_at: at + DAY / 24,
        distance_km: 100.0,
    });
    let saved = store.save_trip_list("p", "v", "2026-03", &listed, 1);
    saved.unwrap();
    for (at, from) in trips {
        let charge = |soc: f64| Some(Charge { soc, kwh: soc });
        let reading = TripReading {
            kwh: 10.0,
            start: charge(from),
            end: charge(from - 10.0),
            accelerations: Some(3),
            brakings: Some(1),
            turns: Some(0),
            ..Default::default()
        };
        let saved = store.save_trip_reading("p", "v", &at.to_string(), Some(&reading), 1);
        saved.unwrap();
    }
    let price = |from: &str, price| ProvincePrice {
        province: "浙江".into(),
        from: from.into(),
        price,
    };
    let prices = [price("2026-01-01", 8.0), price("2026-03-03", 9.0)];
    store.save_fuel_prices(&prices, 1).unwrap();
    let fuel = serde_json::json!({"costs": [], "fuel": {"province": "浙江"}});
    let fuel = serde_json::from_value(fuel).unwrap();
    store.save_fixed_costs("p", "v", fuel, 1).unwrap();
    let used = |km, highway_km| AssistedUse {
        km,
        highway_km,
        ..Default::default()
    };
    let assisted = AssistedDriving {
        checked_at: 1,
        total: used(120.0, 70.0),
        days: [
            ("2026-03-02".into(), (60.0, 1)),
            ("2026-03-03".into(), (40.0, 1)),
        ]
        .into(),
        months: [("2026-03".into(), used(100.0, 50.0))].into(),
        ..Default::default()
    };
    let saved = store.save_assisted_driving("p", "v", &assisted, 1);
    saved.unwrap();
    // A car that was sold before this app was there: nobody knows how far it went.
    for (id, at, cost, kwh) in [("a", AT, 30.0, Some(50.0)), ("b", AT + DAY, 0.0, None)] {
        let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
            cost, order_no, created_at, updated_at)
            VALUES (?1, 'p', 'sold', 'swap', 'swap_order', ?2, ?3, ?1, 0, 0)";
        store.connection().execute(sql, (id, at, cost)).unwrap();
        store.save_swap_detail("p", id, None, kwh, 1).unwrap();
    }

    let sold = |counted| Summed {
        until: Some(AT + 2 * DAY),
        counted,
        ..car("sold")
    };
    let sums = |cars: &[Summed], from, to| -> (Table, Vec<Remark>) {
        let period = Period {
            from,
            to,
            digits: 0,
            now: AT + 5 * DAY,
        };
        store.sums(cars, &period).unwrap()
    };
    let (all, remarks) = sums(&[car("v"), sold(true)], None, None);
    let (none, some) = (|| Cell::Empty, Cell::Number);
    let names = [Cell::Text("v".into()), Cell::Text("sold".into())];
    let every = [names.to_vec(), vec![Cell::Word("所有车")]].concat();
    assert_eq!(column(&all, "车"), every);
    for (name, values) in [
        ("行程次数", [some(2.0), none(), some(2.0)]),
        ("里程（km）", [some(200.0), none(), some(200.0)]),
        ("行驶时长（分钟）", [some(120.0), none(), some(120.0)]),
        ("换电次数", [0.0, 2.0, 2.0].map(some)),
        ("换电度数（kWh）", [0.0, 50.0, 50.0].map(some)),
        ("充电次数", [some(0.0), none(), none()]),
        ("推算的充电次数", [some(1.0), none(), some(1.0)]),
        ("充电度数（kWh）", [some(20.0), none(), some(20.0)]),
        ("换电花费（元）", [0.0, 30.0, 30.0].map(some)),
        // 10.2 litres each time, at 8 and at 9 yuan. The price of the charge is not known.
        ("同样里程的油费（元）", [some(173.4), none(), some(173.4)]),
        ("省下的油费（元）", [some(173.4), none(), some(173.4)]),
        ("每百公里急加速（次）", [some(3.0), none(), some(3.0)]),
        ("每百公里急减速（次）", [some(1.0), none(), some(1.0)]),
        ("辅助驾驶里程（km）", [some(120.0), none(), some(120.0)]),
        ("NOP+ 里程（km）", [some(70.0), none(), some(70.0)]),
    ] {
        assert_eq!(column(&all, name), values, "{name}");
    }
    assert_eq!(remarks[0].petrol, Some((Some("宝马 X7 xDrive40i"), 10.2)));
    assert_eq!(remarks[1].petrol, None);
    let (all, _) = sums(&[car("v"), sold(false)], None, None);
    assert_eq!(column(&all, "换电次数"), [0.0, 2.0, 0.0].map(some));

    // NIO tells NOP+ apart only for whole months, and the running one is whole until today.
    let assisted = |from, to| {
        let (sums, _) = sums(&[car("v")], Some(from), to);
        let of = |name| column(&sums, name).remove(0);
        [of("辅助驾驶里程（km）"), of("NOP+ 里程（km）")]
    };
    assert_eq!(assisted("2026-03-01", None), [some(100.0), some(50.0)]);
    let day = assisted("2026-03-03", Some("2026-03-03"));
    assert_eq!(day, [some(40.0), none()]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_car_that_charges_has_not_left() {
    let dir = std::env::temp_dir().join(format!("nio-export-plug-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let hour = |hour: i64| AT + hour * DAY / 24;
    let seen = |at: i64, state: i32, soc: i32, lat: f64| {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": hour(at), "lat": lat, "lng": 121.5, "soc": soc,
            "mileage": 1000 + at, "vehicleState": state.min(2), "chargeState": i32::from(state == 3),
        });
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
    };
    let stays = || {
        let table = store.export_table("p", "v", STAYS, hour(40), None);
        let table = table.unwrap().unwrap();
        let of = |name| column(&table, name);
        let (from, to) = (of("开始时间"), of("结束时间"));
        let (low, high) = (of("起始电量（%）"), of("结束电量（%）"));
        let rows = from.into_iter().zip(to).zip(low.into_iter().zip(high));
        rows.map(|((from, to), (low, high))| [from, to, low, high])
            .collect::<Vec<_>>()
    };
    let (at, soc) = (|at| Cell::Time(hour(at)), |soc: f64| Cell::Number(soc));
    // Parked, then plugged in: it still stands there.
    seen(0, 2, 40, 31.2);
    seen(2, 2, 39, 31.2);
    seen(3, 3, 41, 31.2);
    assert_eq!(stays(), [[at(0), Cell::Empty, soc(40.0), soc(41.0)]]);
    // Charged and still there, then off. At the next place it is plugged in at once.
    seen(5, 2, 80, 31.2);
    seen(8, 1, 79, 31.2);
    seen(9, 3, 70, 31.4);
    let first = [at(0), at(8), soc(40.0), soc(80.0)];
    assert_eq!(
        stays(),
        [first.clone(), [at(9), Cell::Empty, soc(70.0), soc(70.0)]]
    );
    // Seen somewhere else without the drive: another stay.
    seen(20, 2, 50, 31.6);
    let second = [at(9), at(20), soc(70.0), soc(70.0)];
    let third = [at(20), Cell::Empty, soc(50.0), soc(50.0)];
    assert_eq!(stays(), [first, second, third]);
    std::fs::remove_dir_all(dir).unwrap();
}
