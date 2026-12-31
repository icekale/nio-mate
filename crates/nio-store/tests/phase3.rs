use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_store::{CarSettingsPatch, GlobalSettingsPatch, Store};
use rusqlite::params;
use serde_json::json;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nio-store-phase3-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

type DailyRow = (
    i64,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
);

#[test]
fn settings_round_trip_and_partial_patch() {
    let dir = temp_dir("settings");
    let store = Store::open_data_dir(&dir).unwrap();

    let defaults = store.read_car_settings("shadow", "v1").unwrap();
    assert_eq!(defaults.usable_kwh, None);
    assert!(!defaults.lfp_battery);
    assert_eq!(defaults.preferred_range, "rated");
    assert_eq!(defaults.updated_at, None);

    let saved = store
        .save_car_settings(
            "shadow",
            "v1",
            &CarSettingsPatch {
                capacity_changes: None,
                usable_kwh: Some(Some(82.5)),
                lfp_battery: Some(true),
                preferred_range: Some("ideal".into()),
            },
            1_000,
        )
        .unwrap();
    assert_eq!(saved.usable_kwh, Some(82.5));
    assert!(saved.lfp_battery);
    assert_eq!(saved.preferred_range, "ideal");
    assert_eq!(saved.updated_at, Some(1_000));

    let patched = store
        .save_car_settings(
            "shadow",
            "v1",
            &CarSettingsPatch {
                usable_kwh: Some(Some(70.0)),
                ..Default::default()
            },
            2_000,
        )
        .unwrap();
    assert_eq!(patched.usable_kwh, Some(70.0));
    assert!(patched.lfp_battery);
    assert_eq!(patched.preferred_range, "ideal");
    assert_eq!(patched.updated_at, Some(2_000));

    let cleared = store
        .save_car_settings(
            "shadow",
            "v1",
            &CarSettingsPatch {
                usable_kwh: Some(None),
                ..Default::default()
            },
            3_000,
        )
        .unwrap();
    assert_eq!(cleared.usable_kwh, None);
    assert_eq!(store.read_car_settings("shadow", "v1").unwrap(), cleared);

    let global_defaults = store.read_global_settings().unwrap();
    assert_eq!(global_defaults.unit_of_length, "km");
    assert_eq!(global_defaults.theme_mode, "system");

    let global = store
        .save_global_settings(
            &GlobalSettingsPatch {
                theme_mode: Some("dark".into()),
                unit_of_length: Some("mi".into()),
                ..Default::default()
            },
            4_000,
        )
        .unwrap();
    assert_eq!(global.theme_mode, "dark");
    assert_eq!(global.unit_of_length, "mi");
    assert_eq!(global.unit_of_temperature, "C");
    assert_eq!(global.language, "zh");
    assert_eq!(store.read_global_settings().unwrap(), global);

    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn checkin_orders_notifications_and_summary() {
    let dir = temp_dir("activity");
    let store = Store::open_data_dir(&dir).unwrap();

    store
        .record_checkin_history(Some("shadow"), "2026-06-01", true, 3, "auto", 1_000)
        .unwrap();
    store
        .record_checkin_history(Some("shadow"), "2026-06-02", false, 0, "auto", 2_000)
        .unwrap();
    store
        .record_checkin_history(Some("shadow"), "2026-06-01", true, 4, "manual", 1_500)
        .unwrap();
    let history = store.read_checkin_history(Some("shadow"), 10).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].day, "2026-06-01");
    assert_eq!(history[0].continuous_days, 4);
    assert_eq!(history[0].source, "manual");
    assert_eq!(history[0].at, 1_500);
    assert_eq!(history[1].day, "2026-06-02");
    assert!(!history[1].checked_in);

    store
        .record_orders_to_db(
            "shadow",
            &[
                json!({"orderNo": "A", "createTime": 100}),
                json!({"orderNo": "B", "createTime": 200}),
            ],
            10_000,
        )
        .unwrap();
    let orders = store.read_recent_orders("shadow", 10).unwrap();
    assert_eq!(orders.len(), 2);
    assert_eq!(orders[0]["orderNo"], "B");
    assert_eq!(orders[1]["orderNo"], "A");

    store
        .record_notification_to_db("tag", "title", "body", 20_000)
        .unwrap();
    store
        .record_vehicle_snapshot(
            Some("shadow"),
            Some("v1"),
            5_000,
            Some(80.0),
            Some(400.0),
            Some(1234.0),
            Some(&json!({"ok": true})),
        )
        .unwrap();

    let summary = store.analytics_summary("shadow").unwrap();
    assert_eq!(summary.profile, "shadow");
    assert_eq!(summary.checkin_days, 2);
    assert_eq!(summary.checked_in_days, 1);
    assert_eq!(summary.last_checkin_day.as_deref(), Some("2026-06-02"));
    assert_eq!(summary.orders, 2);
    assert_eq!(summary.snapshots, 1);
    assert_eq!(summary.notifications, 1);
    assert_eq!(summary.latest_snapshot_at, Some(5_000));

    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prune_snapshots_aggregates_old_rows_and_dedupes_mid_rows() {
    let dir = temp_dir("retention");
    let store = Store::open_data_dir(&dir).unwrap();
    let now = 1_781_496_000_000_i64; // 2026-06-15 12:00 Asia/Shanghai
    let hour = 3_600_000_i64;

    let old1 = now - 100 * DAY_MS;
    let old2 = old1 + hour;
    let old3 = old1 + 26 * hour;
    let old4 = old3 + hour;
    for (ts, soc, range, mileage) in [
        (old1, Some(10.0), Some(100.0), Some(1_000.0)),
        (old2, Some(20.0), Some(120.0), Some(1_100.0)),
        (old3, Some(30.0), None, Some(2_000.0)),
        (old4, None, Some(180.0), Some(2_100.0)),
    ] {
        store
            .record_vehicle_snapshot(Some("shadow"), Some("v1"), ts, soc, range, mileage, None)
            .unwrap();
    }

    let mid1 = now - 30 * DAY_MS;
    let mid2 = mid1 + hour;
    let mid3 = mid1 + 2 * hour;
    let mid4 = mid1 + 26 * hour;
    let mid5 = now - 10 * DAY_MS;
    let mid6 = mid5 + hour;
    let recent1 = now - 2 * DAY_MS;
    let recent2 = recent1 + hour;
    for ts in [mid1, mid2, mid3, mid4, mid5, mid6, recent1, recent2] {
        store
            .record_vehicle_snapshot(Some("shadow"), Some("v1"), ts, Some(50.0), None, None, None)
            .unwrap();
    }

    let result = store.prune_vehicle_snapshots(now).unwrap();
    assert_eq!(result.aggregated_days, 2);
    assert_eq!(result.removed_old_rows, 4);
    assert_eq!(result.deduped_rows, 3);

    let day_a = local_day_key(old1, SHANGHAI_OFFSET_MS);
    let day_b = local_day_key(old3, SHANGHAI_OFFSET_MS);
    let read_daily = |day: &str| -> DailyRow {
        store
            .connection()
            .query_row(
                "SELECT samples, soc_min, soc_max, soc_avg, range_min, range_max, mileage_max
                 FROM vehicle_daily WHERE profile = 'shadow' AND vehicle_id = 'v1' AND day = ?1",
                params![day],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .unwrap()
    };
    assert_eq!(
        read_daily(&day_a),
        (
            2,
            Some(10.0),
            Some(20.0),
            Some(15.0),
            Some(100.0),
            Some(120.0),
            Some(1_100.0)
        )
    );
    assert_eq!(
        read_daily(&day_b),
        (
            2,
            Some(30.0),
            Some(30.0),
            Some(30.0),
            Some(180.0),
            Some(180.0),
            Some(2_100.0)
        )
    );

    let remaining: Vec<i64> = {
        let mut stmt = store
            .connection()
            .prepare("SELECT sampled_at FROM vehicle_snapshots ORDER BY sampled_at ASC")
            .unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(remaining, vec![mid3, mid4, mid6, recent1, recent2]);

    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn raw_snapshots_that_leave_the_table_can_still_be_read() {
    let dir = temp_dir("archive");
    let store = Store::open_data_dir(&dir).unwrap();
    let hour = 3_600_000_i64;
    let first = 1_781_496_000_000_i64; // 2026-06-15 12:00 Asia/Shanghai
    let day = local_day_key(first, SHANGHAI_OFFSET_MS);
    let raw = |hours: i64| json!({"data": {"status": {"window_status": {"open": hours}}}});
    let record = |hours: i64| {
        let ts = first + hours * hour;
        store
            .record_vehicle_snapshot(
                Some("p"),
                Some("v1"),
                ts,
                Some(62.0),
                Some(418.0),
                None,
                Some(&raw(hours)),
            )
            .unwrap();
    };
    let kept = |store: &Store| -> Vec<(i64, Option<f64>, serde_json::Value)> {
        let rows = store.archived_snapshots("p", "v1", &day).unwrap();
        rows.into_iter()
            .map(|row| {
                let json = serde_json::from_str(&row.json.unwrap()).unwrap();
                ((row.sampled_at - first) / hour, row.range_km, json)
            })
            .collect()
    };
    (0..3).for_each(record);

    // After a week only the last one of the day stays in the table, after 90 days none.
    store.prune_vehicle_snapshots(first + 8 * DAY_MS).unwrap();
    let expected = |hours: i64| (hours, Some(418.0), raw(hours));
    assert_eq!(kept(&store), [expected(0), expected(1)]);
    store.prune_vehicle_snapshots(first + 100 * DAY_MS).unwrap();
    assert_eq!(kept(&store), [expected(0), expected(1), expected(2)]);

    // The backup file has them too.
    let backup = store.export_vehicle("p", "p", "v1").unwrap();
    let other_dir = temp_dir("archive-restored");
    let restored = Store::open_data_dir(&other_dir).unwrap();
    restored
        .import_vehicle("p", "p", "v1", &backup, None)
        .unwrap();
    assert_eq!(kept(&restored), kept(&store));

    // An archive that cannot be read is neither replaced nor a reason to delete.
    store
        .write_document(
            "p",
            "v1",
            &format!("raw_snapshots/{day}"),
            Some(&json!("?")),
            0,
        )
        .unwrap();
    record(5);
    assert!(store.prune_vehicle_snapshots(first + 100 * DAY_MS).is_err());
    let left: i64 = store
        .connection()
        .query_row("SELECT COUNT(*) FROM vehicle_snapshots", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 1);

    drop((store, restored));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&other_dir);
}
