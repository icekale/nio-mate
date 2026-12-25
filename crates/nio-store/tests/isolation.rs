use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::{CostSource, EnergyKind, VehicleLogPosition};
use nio_store::{CarSettingsPatch, GeofenceInput, Store};
use serde_json::json;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nio-store-isolation-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn charging(profile: &str, vehicle_id: &str, base: i64, soc_start: f64) -> Vec<VehicleLogPosition> {
    [
        (0, soc_start),
        (60_000, soc_start + 10.0),
        (120_000, soc_start + 20.0),
    ]
    .into_iter()
    .map(|(offset, soc)| VehicleLogPosition {
        profile: Some(profile.into()),
        vehicle_id: vehicle_id.into(),
        ts: base + offset,
        lat: Some(31.2),
        lng: Some(121.4),
        soc: Some(soc),
        range_km: Some(300.0),
        actual_range_km: Some(280.0),
        mileage: Some(1_000.0),
        vehicle_state: Some(3.0),
        charge_state: Some(1.0),
        charging_power_w: Some(7_000.0),
        inside_temp: Some(22.0),
        outside_temp: Some(16.0),
        software_version: Some("2.1.0".into()),
    })
    .collect()
}

#[test]
fn profiles_and_vehicles_stay_isolated_across_repositories() {
    let dir = temp_dir("scopes");
    let store = Store::open_data_dir(&dir).unwrap();
    let base = 1_780_000_000_000_i64;
    let now = base + 3_600_000;

    store
        .save_car_settings(
            "alpha",
            "v1",
            &CarSettingsPatch {
                usable_kwh: Some(Some(100.0)),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    for pos in charging("alpha", "v1", base, 50.0) {
        store.record_vehicle_log(&pos).unwrap();
    }
    for pos in charging("alpha", "v2", base, 50.0) {
        store.record_vehicle_log(&pos).unwrap();
    }
    for pos in charging("beta", "v1", base, 50.0) {
        store.record_vehicle_log(&pos).unwrap();
    }

    store
        .create_geofence(
            "alpha",
            "v1",
            &GeofenceInput {
                name: Some("家".into()),
                lat: Some(31.2),
                lng: Some(121.4),
                radius_m: Some(300.0),
                cost_per_kwh: Some(1.0),
                ..Default::default()
            },
            "geo-alpha-v1",
            now,
        )
        .unwrap();
    for (profile, vehicle_id) in [("alpha", "v1"), ("alpha", "v2"), ("beta", "v1")] {
        store
            .sync_energy_from_positions(profile, vehicle_id, None, now)
            .unwrap();
    }

    let alpha_v1 = store.list_energy_sessions("alpha", "v1", None).unwrap();
    let alpha_v2 = store.list_energy_sessions("alpha", "v2", None).unwrap();
    let beta_v1 = store.list_energy_sessions("beta", "v1", None).unwrap();
    assert_eq!(alpha_v1.total, 1);
    assert_eq!(alpha_v2.total, 1);
    assert_eq!(beta_v1.total, 1);
    assert_eq!(alpha_v1.sessions[0].energy_kwh, Some(20.0));
    assert_eq!(alpha_v2.sessions[0].energy_kwh, Some(15.0));
    assert_eq!(beta_v1.sessions[0].energy_kwh, Some(15.0));
    assert_eq!(
        alpha_v1.sessions[0].geofence_id.as_deref(),
        Some("geo-alpha-v1")
    );
    assert_eq!(alpha_v1.sessions[0].cost_source, CostSource::Geofence);
    assert_eq!(alpha_v2.sessions[0].geofence_id, None);
    assert_eq!(alpha_v2.sessions[0].cost_source, CostSource::None);
    assert_eq!(beta_v1.sessions[0].geofence_id, None);

    store
        .record_orders_to_db(
            "alpha",
            &[json!({
                "orderType": "pe_shaman_change",
                "createTime": base / 1000,
                "orderStatus": "100",
                "orderStatusName": "已完成",
                "orderNo": "ALPHA-SWAP-1"
            })],
            now,
        )
        .unwrap();
    let beta_sync = store.sync_swap_orders_from_db("beta", "v1", now).unwrap();
    assert_eq!(beta_sync.upserted, 0);
    assert_eq!(
        store
            .list_energy_sessions("beta", "v1", None)
            .unwrap()
            .total,
        1
    );
    let alpha_sync = store.sync_swap_orders_from_db("alpha", "v1", now).unwrap();
    assert_eq!(alpha_sync.upserted, 1);
    let alpha_sessions = store.list_energy_sessions("alpha", "v1", None).unwrap();
    assert_eq!(alpha_sessions.total, 2);
    assert!(alpha_sessions
        .sessions
        .iter()
        .any(|session| session.kind == EnergyKind::Swap));
    assert_eq!(
        store
            .list_energy_sessions("alpha", "v2", None)
            .unwrap()
            .total,
        1
    );

    store
        .record_checkin_history(Some("alpha"), "2026-06-01", true, 1, "auto", 1)
        .unwrap();
    assert_eq!(
        store.read_checkin_history(Some("alpha"), 10).unwrap().len(),
        1
    );
    assert!(store
        .read_checkin_history(Some("beta"), 10)
        .unwrap()
        .is_empty());

    store
        .record_vehicle_snapshot(
            Some("alpha"),
            Some("v1"),
            base,
            Some(50.0),
            None,
            None,
            None,
        )
        .unwrap();
    store
        .record_vehicle_snapshot(
            Some("alpha"),
            Some("v2"),
            base,
            Some(50.0),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(store.analytics_summary("alpha").unwrap().snapshots, 2);
    assert_eq!(store.analytics_summary("beta").unwrap().snapshots, 0);

    drop(store);
    let _ = fs::remove_dir_all(&dir);
}
