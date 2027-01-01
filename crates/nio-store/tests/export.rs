use nio_store::battery_rent::{RentBill, RentBills};
use nio_store::export::{Cell, Table, DAYS, FIXED, MONTHS};
use nio_store::swap_readings::{DayUse, MonthCounts};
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
