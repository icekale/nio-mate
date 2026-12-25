use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::VehicleLogPosition;
use nio_store::scope_migration::migrate_legacy_scope;
use nio_store::{GeofenceInput, Store};
use rusqlite::params;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nio-scope-migration-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn db_path(dir: &Path) -> PathBuf {
    dir.join("nio-mate.db")
}

fn insert_account_rows(store: &Store) {
    for (ts, soc) in [(1_000, 50.0), (2_000, 60.0)] {
        store
            .record_vehicle_log(&VehicleLogPosition {
                profile: Some("p1".into()),
                vehicle_id: "account".into(),
                ts,
                lat: Some(31.2),
                lng: Some(121.4),
                soc: Some(soc),
                range_km: Some(300.0),
                actual_range_km: Some(280.0),
                mileage: Some(1_000.0),
                vehicle_state: Some(0.0),
                charge_state: Some(0.0),
                charging_power_w: Some(0.0),
                inside_temp: Some(22.0),
                outside_temp: Some(16.0),
                software_version: Some("2.1.0".into()),
            })
            .unwrap();
    }
    store
        .record_vehicle_snapshot(
            Some("p1"),
            Some("account"),
            5_000,
            Some(70.0),
            Some(350.0),
            Some(1_200.0),
            None,
        )
        .unwrap();
    store
        .save_car_settings(
            "p1",
            "account",
            &nio_store::CarSettingsPatch {
                usable_kwh: Some(Some(80.0)),
                ..Default::default()
            },
            10_000,
        )
        .unwrap();
    store
        .create_geofence(
            "p1",
            "account",
            &GeofenceInput {
                name: Some("家".into()),
                lat: Some(31.2),
                lng: Some(121.4),
                radius_m: Some(300.0),
                ..Default::default()
            },
            "geo-account",
            10_000,
        )
        .unwrap();
    store
        .connection()
        .execute(
            "INSERT INTO energy_sessions
                (id, profile, vehicle_id, kind, source, start_at, order_no, cost_source,
                 currency, confidence, created_at, updated_at)
             VALUES ('session-account', 'p1', 'account', 'swap', 'swap_order', 100, 'O1',
                     'none', 'CNY', 'high', 1, 1)",
            params![],
        )
        .unwrap();
    store
        .connection()
        .execute(
            "INSERT INTO energy_backfill_state
                (profile, vehicle_id, positions_count, orders_count, checked_at)
             VALUES ('p1', 'account', 0, 0, 1)",
            params![],
        )
        .unwrap();
}

#[test]
fn dry_run_reports_and_apply_migrates_account_rows_idempotently() {
    let dir = temp_dir("apply");
    let db = db_path(&dir);
    {
        let store = Store::open_data_dir(&dir).unwrap();
        insert_account_rows(&store);
    }

    let dry = migrate_legacy_scope(&db, false).unwrap();
    assert!(!dry.apply);
    assert_eq!(dry.total_conflicts, 0);
    assert_eq!(dry.migrated_rows, 0);
    assert!(dry.total_account_rows >= 6);
    let positions = dry.tables.iter().find(|t| t.table == "positions").unwrap();
    assert_eq!(positions.account_rows, 2);
    assert_eq!(positions.migrated_rows, 0);
    let backfill = dry
        .tables
        .iter()
        .find(|t| t.table == "energy_backfill_state")
        .unwrap();
    assert_eq!(backfill.account_rows, 1);

    let applied = migrate_legacy_scope(&db, true).unwrap();
    assert!(applied.apply);
    assert_eq!(applied.migrated_rows, applied.total_account_rows);
    assert_eq!(applied.total_conflicts, 0);

    let store = Store::open_data_dir(&dir).unwrap();
    let remaining: i64 = store
        .connection()
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM positions WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM vehicle_snapshots WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM car_settings WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM geofences WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM energy_sessions WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM energy_backfill_state WHERE vehicle_id = 'account')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0);
    let default_positions: i64 = store
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM positions WHERE profile = 'p1' AND vehicle_id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(default_positions, 2);
    drop(store);

    let repeat = migrate_legacy_scope(&db, true).unwrap();
    assert_eq!(repeat.total_account_rows, 0);
    assert_eq!(repeat.migrated_rows, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn apply_refuses_when_account_rows_conflict_with_default() {
    let dir = temp_dir("conflict");
    let db = db_path(&dir);
    {
        let store = Store::open_data_dir(&dir).unwrap();
        store
            .record_vehicle_snapshot(
                Some("p1"),
                Some("account"),
                5_000,
                Some(70.0),
                None,
                None,
                None,
            )
            .unwrap();
        store
            .record_vehicle_snapshot(
                Some("p1"),
                Some("default"),
                5_000,
                Some(75.0),
                None,
                None,
                None,
            )
            .unwrap();
        store
            .save_car_settings(
                "p1",
                "account",
                &nio_store::CarSettingsPatch {
                    usable_kwh: Some(Some(80.0)),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        store
            .save_car_settings(
                "p1",
                "default",
                &nio_store::CarSettingsPatch {
                    usable_kwh: Some(Some(75.0)),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        for (id, vehicle) in [
            ("session-account", "account"),
            ("session-default", "default"),
        ] {
            store
                .connection()
                .execute(
                    "INSERT INTO energy_sessions
                        (id, profile, vehicle_id, kind, source, start_at, order_no, cost_source,
                         currency, confidence, created_at, updated_at)
                     VALUES (?1, 'p1', ?2, 'swap', 'swap_order', 100, 'O1',
                             'none', 'CNY', 'high', 1, 1)",
                    params![id, vehicle],
                )
                .unwrap();
        }
    }

    let dry = migrate_legacy_scope(&db, false).unwrap();
    assert_eq!(dry.total_conflicts, 3);
    let err = migrate_legacy_scope(&db, true).unwrap_err();
    assert!(err.to_string().contains("冲突"), "{err}");

    let store = Store::open_data_dir(&dir).unwrap();
    let account_rows: i64 = store
        .connection()
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM vehicle_snapshots WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM car_settings WHERE vehicle_id = 'account')
              + (SELECT COUNT(*) FROM energy_sessions WHERE vehicle_id = 'account')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(account_rows, 3);
    drop(store);
    let _ = fs::remove_dir_all(&dir);
}
