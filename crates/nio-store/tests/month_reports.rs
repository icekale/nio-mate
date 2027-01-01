use nio_store::swap_readings::{DayUse, MonthCounts};
use nio_store::Store;

const DAY: i64 = 86_400_000;
/// 2027-01-01 00:00 in Shanghai.
const NEW_YEAR: i64 = 1_798_732_800_000;

#[test]
fn a_month_whose_report_comes_late_is_asked_for_again() {
    let dir = std::env::temp_dir().join(format!("nio-month-reports-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let due = |now: i64| {
        let months = store.unread_months("p", "v", now).unwrap();
        months.iter().any(|month| month == "2026-12")
    };
    let read = |days: &[(&str, f64)], now: i64| {
        let days = days.iter().map(|(day, km)| {
            let used = DayUse { km: *km, kwh: 5.0 };
            (day.to_string(), used)
        });
        store
            .save_month_use(
                "p",
                "v",
                "2026-12",
                days.collect(),
                MonthCounts::default(),
                now,
            )
            .unwrap();
    };
    // Read two days after its end, before NIO made the report.
    read(&[], NEW_YEAR + 2 * DAY);
    assert!(!due(NEW_YEAR + 2 * DAY + 1), "once a day");
    assert!(due(NEW_YEAR + 3 * DAY));
    read(&[("2026-12-31", 20.0)], NEW_YEAR + 3 * DAY);
    assert!(!due(NEW_YEAR + 5 * DAY), "it is complete");
    // The car stood still: not for ever.
    read(&[], NEW_YEAR + 16 * DAY);
    assert!(!due(NEW_YEAR + 20 * DAY));
    std::fs::remove_dir_all(dir).unwrap();
}
