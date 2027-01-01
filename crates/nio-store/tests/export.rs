use nio_store::export::{Cell, Table, DAYS, MONTHS};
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
    // Of the oldest months NIO only has the distance of each day.
    let used = DayUse { km: 50.0, kwh: 0.0 };
    let days = [("2026-02-10".to_string(), used)].into();
    let saved = store.save_month_use("p", "v", "2026-02", days, MonthCounts::default(), 1);
    saved.unwrap();

    let table = |name| {
        store
            .export_table("p", "v", name, AT + 9 * DAY)
            .unwrap()
            .unwrap()
    };
    let (days, months) = (table(DAYS), table(MONTHS));
    let (empty, number) = (Cell::Empty, Cell::Number);
    assert_eq!(column(&days, "日期").len(), 4);
    let of_days = |name| column(&days, name);
    assert_eq!(
        of_days("补能花费（元）"),
        [number(0.0), empty.clone(), number(0.0), number(9.0)]
    );
    assert_eq!(
        of_days("充电度数（kWh）"),
        [0.0, 20.0, 0.0, 20.0].map(number)
    );
    assert_eq!(of_days("里程（km）"), [50.0, 0.0, 0.0, 0.0].map(number));
    let parked = || [empty.clone(), number(0.0), number(0.0), number(0.0)];
    for name in ["行程次数", "行驶时长（分钟）", "行驶耗电（kWh）"] {
        assert_eq!(of_days(name), parked(), "{name}");
    }
    assert_eq!(of_days("全部耗电（kWh）"), vec![empty.clone(); 4]);
    let of_months = |name| column(&months, name);
    assert_eq!(of_months("行程次数"), [empty.clone(), number(0.0)]);
    assert_eq!(of_months("充电花费（元）"), [0.0, 9.0].map(number));
    assert_eq!(of_months("换电花费（元）"), [0.0, 0.0].map(number));
    std::fs::remove_dir_all(dir).unwrap();
}
