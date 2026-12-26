use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::{
    build_drives, build_software_updates, build_states, VehicleLogPosition, DEFAULT_USABLE_KWH,
};
use nio_store::Store;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("nio-store-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn count(store: &Store, sql: &str) -> i64 {
    store
        .connection()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

fn position(
    profile: &str,
    ts: i64,
    vehicle_state: f64,
    extra: impl FnOnce(&mut VehicleLogPosition),
) -> VehicleLogPosition {
    let mut pos = VehicleLogPosition {
        profile: Some(profile.to_string()),
        vehicle_id: "v1".to_string(),
        ts,
        lat: Some(31.20),
        lng: Some(121.40),
        soc: Some(80.0),
        range_km: Some(400.0),
        actual_range_km: Some(380.0),
        mileage: Some(1000.0),
        vehicle_state: Some(vehicle_state),
        charge_state: Some(0.0),
        charging_power_w: Some(0.0),
        inside_temp: Some(22.0),
        outside_temp: Some(16.0),
        software_version: Some("2.1.0".to_string()),
    };
    extra(&mut pos);
    pos
}

#[test]
fn fresh_database_has_v1_schema_and_frozen_pragmas() {
    let dir = temp_dir("fresh");
    let store = Store::open_data_dir(&dir).unwrap();
    assert_eq!(store.schema_version().unwrap(), 1);
    assert_eq!(
        count(
            &store,
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
        ),
        16
    );
    assert_eq!(
        count(
            &store,
            "SELECT count(*) FROM sqlite_master WHERE type='index' AND name NOT LIKE 'sqlite_%'"
        ),
        8
    );
    let conn = store.connection();
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(synchronous, 1);
    let foreign_keys: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(foreign_keys, 1);
    let busy_timeout: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(busy_timeout, 5000);
    drop(store);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn v0_database_is_upgraded_idempotently_and_keeps_rows() {
    let dir = temp_dir("v0");
    {
        let conn = rusqlite::Connection::open(dir.join("nio-mate.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE checkin_records (
               profile TEXT NOT NULL, day TEXT NOT NULL, checked_in INTEGER NOT NULL,
               continuous_days INTEGER, source TEXT, at INTEGER, PRIMARY KEY (profile, day)
             );
             INSERT INTO checkin_records VALUES ('p', '2026-01-02', 1, 4, 'legacy', 1700000000000);",
        )
        .unwrap();
    }
    for _ in 0..2 {
        let store = Store::open_data_dir(&dir).unwrap();
        assert_eq!(store.schema_version().unwrap(), 1);
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            ),
            16
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM checkin_records
                 WHERE profile='p' AND day='2026-01-02' AND continuous_days=4"
            ),
            1
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn newer_schema_version_is_not_downgraded() {
    let dir = temp_dir("newer");
    {
        let store = Store::open_data_dir(&dir).unwrap();
        store
            .connection()
            .pragma_update(None, "user_version", 2)
            .unwrap();
    }
    let store = Store::open_data_dir(&dir).unwrap();
    assert_eq!(store.schema_version().unwrap(), 2);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn legacy_nio_dash_db_is_copied_when_target_missing() {
    let dir = temp_dir("legacy");
    let legacy = dir.join("nio-dash.db");
    {
        let conn = rusqlite::Connection::open(&legacy).unwrap();
        conn.execute_batch(
            "CREATE TABLE checkin_records (
               profile TEXT NOT NULL, day TEXT NOT NULL, checked_in INTEGER NOT NULL,
               continuous_days INTEGER, source TEXT, at INTEGER, PRIMARY KEY (profile, day)
             );
             INSERT INTO checkin_records VALUES ('p', '2026-01-03', 1, 2, 'legacy', 1700000000000);",
        )
        .unwrap();
    }
    let store = Store::open_data_dir(&dir).unwrap();
    assert!(dir.join("nio-mate.db").exists());
    assert!(legacy.exists());
    assert_eq!(store.schema_version().unwrap(), 1);
    assert_eq!(
        count(
            &store,
            "SELECT count(*) FROM checkin_records WHERE day='2026-01-03'"
        ),
        1
    );
    drop(store);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn record_vehicle_log_rebuilds_derived_rows_and_replaces_duplicates() {
    let dir = temp_dir("vehicle-log");
    let store = Store::open_data_dir(&dir).unwrap();
    let positions = [
        position("shadow-test", 1_000, 1.0, |p| p.lat = Some(31.20)),
        position("shadow-test", 61_000, 1.0, |p| p.lat = Some(31.21)),
        position("shadow-test", 121_000, 0.0, |p| p.lat = Some(31.21)),
        position("shadow-test", 181_000, 0.0, |p| {
            p.software_version = Some("2.2.0".to_string())
        }),
        position("other", 1_000, 2.0, |p| p.vehicle_id = "v2".to_string()),
    ];
    for pos in &positions {
        store.record_vehicle_log(pos).unwrap();
    }
    let shadow: Vec<VehicleLogPosition> = positions
        .iter()
        .filter(|p| p.profile.as_deref() == Some("shadow-test") && p.vehicle_id == "v1")
        .cloned()
        .collect();
    let mut expected_drives = build_drives(&shadow, DEFAULT_USABLE_KWH);
    expected_drives.sort_by_key(|drive| std::cmp::Reverse(drive.start_at));
    assert_eq!(
        store.list_drives("shadow-test", "v1", None).unwrap(),
        expected_drives
    );
    assert_eq!(
        store
            .list_vehicle_states("shadow-test", "v1", None)
            .unwrap(),
        build_states(&shadow)
    );
    let mut expected_updates = build_software_updates(&shadow);
    expected_updates.sort_by_key(|update| std::cmp::Reverse(update.start_at));
    assert_eq!(
        store
            .list_software_updates("shadow-test", "v1", None)
            .unwrap(),
        expected_updates
    );
    assert_eq!(
        store
            .list_vehicle_states("other", "v2", None)
            .unwrap()
            .len(),
        1
    );
    assert!(store.list_drives("other", "v2", None).unwrap().is_empty());

    // Same (profile, vehicle_id, sampled_at) is replaced and the rebuild stays idempotent.
    let mut replaced = positions[0].clone();
    replaced.soc = Some(90.0);
    store.record_vehicle_log(&replaced).unwrap();
    assert_eq!(
        count(
            &store,
            "SELECT count(*) FROM positions WHERE profile='shadow-test'"
        ),
        4
    );
    let drives = store.list_drives("shadow-test", "v1", None).unwrap();
    assert_eq!(drives.len(), 1);
    assert_eq!(drives[0].start_soc, Some(90.0));
    assert_eq!(drives[0].energy_kwh, Some(7.5));
    drop(store);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn concurrent_first_opens_of_a_new_database_all_succeed() {
    for round in 0..20 {
        let dir =
            std::env::temp_dir().join(format!("nio-store-race-{}-{round}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nio-mate.db");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (file, barrier) = (file.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    nio_store::Store::open_file(&file).map(|_| ())
                })
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .unwrap()
                .expect("concurrent open must succeed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
