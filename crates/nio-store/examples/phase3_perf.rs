//! Phase 3 performance baseline: full vs incremental energy sync, derived
//! rebuild on a single position insert, and snapshot retention on a large history.
//!
//! Run with: `cargo run --release -p nio-store --example phase3_perf`

use std::fs;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nio_store::Store;
use rusqlite::params;

const POSITIONS: i64 = 20_000;
const SNAPSHOTS: i64 = 30_000;
const DAY_MS: i64 = 86_400_000;

fn main() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("nio-phase3-perf-{}-{nanos}", std::process::id()));
    let store = Store::open_data_dir(&dir).expect("open store");
    let base = 1_780_000_000_000_i64;
    let step = 5 * 60_000_i64;
    let now = base + POSITIONS * step + DAY_MS;

    {
        let tx = store.connection().unchecked_transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO positions
                        (profile, vehicle_id, sampled_at, lat, lng, soc, range_km, actual_range_km,
                         mileage, vehicle_state, charge_state, charging_power_w, inside_temp,
                         outside_temp, software_version)
                     VALUES ('perf', 'v1', ?1, 31.2, 121.4, ?2, 300.0, 280.0, 1000.0, ?3, ?4,
                             7000.0, 22.0, 16.0, '1.0')",
                )
                .unwrap();
            for i in 0..POSITIONS {
                let charging = i % 72 < 24;
                let soc = 40.0 + ((i % 72) as f64) * 0.5;
                stmt.execute(params![
                    base + i * step,
                    soc,
                    if charging { 3.0 } else { 0.0 },
                    if charging { 1.0 } else { 0.0 }
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    let started = Instant::now();
    let full = store
        .sync_energy_from_positions("perf", "v1", None, now)
        .unwrap();
    let full_ms = started.elapsed().as_millis();

    let incremental_from = base + (POSITIONS - 200) * step;
    let started = Instant::now();
    let incremental = store
        .sync_energy_from_positions("perf", "v1", Some(incremental_from), now)
        .unwrap();
    let incremental_ms = started.elapsed().as_millis();

    let insert_at = base + POSITIONS * step;
    let started = Instant::now();
    store
        .record_vehicle_log(&nio_core::VehicleLogPosition {
            profile: Some("perf".into()),
            vehicle_id: "v1".into(),
            ts: insert_at,
            lat: Some(31.2),
            lng: Some(121.4),
            soc: Some(60.0),
            range_km: Some(300.0),
            actual_range_km: Some(280.0),
            mileage: Some(1_000.0),
            vehicle_state: Some(0.0),
            charge_state: Some(0.0),
            charging_power_w: Some(0.0),
            inside_temp: Some(22.0),
            outside_temp: Some(16.0),
            software_version: Some("1.0".into()),
        })
        .unwrap();
    let rebuild_ms = started.elapsed().as_millis();

    {
        let tx = store.connection().unchecked_transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO vehicle_snapshots
                        (profile, vehicle_id, sampled_at, soc, range_km, mileage, json)
                     VALUES ('perf', 'v1', ?1, 50.0, 300.0, 1000.0, NULL)",
                )
                .unwrap();
            for i in 0..SNAPSHOTS {
                let ts = now - 120 * DAY_MS + i * (120 * DAY_MS / SNAPSHOTS);
                stmt.execute(params![ts]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let started = Instant::now();
    let pruned = store.prune_vehicle_snapshots(now).unwrap();
    let prune_ms = started.elapsed().as_millis();

    println!("positions={POSITIONS}");
    println!("full_sync_ms={full_ms}");
    println!(
        "full_sessions={} samples={}",
        full.charge + full.swap,
        full.samples
    );
    println!("incremental_sync_ms={incremental_ms}");
    println!(
        "incremental_sessions={} samples={}",
        incremental.charge + incremental.swap,
        incremental.samples
    );
    println!("record_vehicle_log_rebuild_ms={rebuild_ms}");
    println!("snapshots={SNAPSHOTS}");
    println!("prune_snapshots_ms={prune_ms}");
    println!(
        "pruned_aggregated_days={} removed_old_rows={} deduped_rows={}",
        pruned.aggregated_days, pruned.removed_old_rows, pruned.deduped_rows
    );

    drop(store);
    let _ = fs::remove_dir_all(&dir);
}
