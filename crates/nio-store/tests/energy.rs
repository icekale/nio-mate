//! Store-level parity for energy sessions and geofences: replay the shadow
//! manifests through `nio-store` and compare against the TS baseline outputs.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::{EnergyKind, VehicleLogPosition};
use nio_store::{EnergyListQuery, EnergySummaryQuery, GeofenceInput, Store};
use serde::Deserialize;
use serde_json::{json, Value};

const TOLERANCE: f64 = 0.01;
const SCENARIOS: [&str; 3] = ["charge-drive-charge", "edge-cases", "swap-order-enrichment"];
const ENERGY_QUERY_TYPES: [&str; 5] = [
    "listEnergySessions",
    "getEnergySession",
    "summarizeEnergy",
    "listGeofences",
    "energyBackfillState",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scope {
    profile: String,
    vehicle_id: String,
}

fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
struct Step {
    op: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    positions: Vec<VehicleLogPosition>,
    #[serde(default)]
    orders: Option<Vec<Value>>,
    #[serde(default)]
    input: Option<GeofenceInput>,
    #[serde(default)]
    from: Option<i64>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    cost: Option<Option<f64>>,
    #[serde(default, deserialize_with = "double_option")]
    notes: Option<Option<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryFilter {
    kind: Option<EnergyKind>,
    from: Option<f64>,
    to: Option<f64>,
    limit: Option<f64>,
    offset: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Query {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    query: Option<QueryFilter>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    scenario: String,
    now: i64,
    scope: Scope,
    steps: Vec<Step>,
    queries: Vec<Query>,
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nio-store-energy-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn scenario_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/shadow/scenarios")
        .join(name)
}

fn assert_close(expected: &Value, actual: &Value, path: &str) {
    match (expected, actual) {
        (Value::Object(expected_map), Value::Object(actual_map)) => {
            let mut expected_keys: Vec<&String> = expected_map.keys().collect();
            let mut actual_keys: Vec<&String> = actual_map.keys().collect();
            expected_keys.sort();
            actual_keys.sort();
            assert_eq!(expected_keys, actual_keys, "keys differ at {path}");
            for key in expected_keys {
                assert_close(
                    &expected_map[key.as_str()],
                    &actual_map[key.as_str()],
                    &format!("{path}.{key}"),
                );
            }
        }
        (Value::Array(expected_items), Value::Array(actual_items)) => {
            assert_eq!(
                expected_items.len(),
                actual_items.len(),
                "array length differs at {path}"
            );
            for (index, (expected_item, actual_item)) in
                expected_items.iter().zip(actual_items.iter()).enumerate()
            {
                assert_close(expected_item, actual_item, &format!("{path}[{index}]"));
            }
        }
        (Value::Number(expected_number), Value::Number(actual_number)) => {
            let expected_value = expected_number.as_f64().expect("expected number");
            let actual_value = actual_number.as_f64().expect("actual number");
            let both_integer = expected_value.fract() == 0.0 && actual_value.fract() == 0.0;
            if both_integer {
                assert_eq!(expected_value, actual_value, "integer differs at {path}");
            } else {
                assert!(
                    (expected_value - actual_value).abs() <= TOLERANCE,
                    "float differs at {path}: expected {expected_value}, actual {actual_value}"
                );
            }
        }
        _ => assert_eq!(expected, actual, "value differs at {path}"),
    }
}

#[test]
fn energy_store_matches_ts_shadow_baseline() {
    for scenario in SCENARIOS {
        let dir = scenario_dir(scenario);
        let manifest: Manifest =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest.scenario, scenario);
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();

        let data_dir = temp_dir(scenario);
        let store = Store::open_data_dir(&data_dir).unwrap();
        let mut geofence_seq = 0u32;
        for step in &manifest.steps {
            let scope = step.scope.as_ref().unwrap_or(&manifest.scope);
            match step.op.as_str() {
                "recordVehicleLog" => {
                    for pos in &step.positions {
                        store.record_vehicle_log(pos).unwrap();
                    }
                }
                "createGeofence" => {
                    geofence_seq += 1;
                    let id = format!("geo-00000000-0000-4000-8000-{geofence_seq:012}");
                    let input = step.input.as_ref().expect("createGeofence input");
                    store
                        .create_geofence(
                            &scope.profile,
                            &scope.vehicle_id,
                            input,
                            &id,
                            manifest.now,
                        )
                        .unwrap();
                }
                "syncEnergyFromPositions" => {
                    store
                        .sync_energy_from_positions(
                            &scope.profile,
                            &scope.vehicle_id,
                            step.from,
                            manifest.now,
                        )
                        .unwrap();
                }
                "recordOrdersToDb" => {
                    let orders = step.orders.as_deref().expect("recordOrdersToDb orders");
                    store
                        .record_orders_to_db(&scope.profile, orders, manifest.now)
                        .unwrap();
                }
                "syncSwapOrdersFromDb" => {
                    store
                        .sync_swap_orders_from_db(&scope.profile, &scope.vehicle_id, manifest.now)
                        .unwrap();
                }
                "overrideEnergyCost" => {
                    let id = step.id.as_deref().expect("overrideEnergyCost id");
                    let cost = step.cost.expect("overrideEnergyCost cost");
                    store
                        .override_energy_cost(
                            &scope.profile,
                            &scope.vehicle_id,
                            id,
                            cost,
                            step.notes.clone(),
                            manifest.now,
                        )
                        .unwrap();
                }
                "ensureEnergyBackfilled" => {
                    store
                        .ensure_energy_backfilled(&scope.profile, &scope.vehicle_id, manifest.now)
                        .unwrap();
                }
                _ => {}
            }
        }

        let mut checked = 0;
        for query in &manifest.queries {
            if !ENERGY_QUERY_TYPES.contains(&query.kind.as_str()) {
                continue;
            }
            let scope = query.scope.as_ref().unwrap_or(&manifest.scope);
            let actual = match query.kind.as_str() {
                "listEnergySessions" => {
                    let filter = query.query.as_ref().map(|q| EnergyListQuery {
                        kind: q.kind,
                        from: q.from,
                        to: q.to,
                        limit: q.limit,
                        offset: q.offset,
                    });
                    serde_json::to_value(
                        store
                            .list_energy_sessions(
                                &scope.profile,
                                &scope.vehicle_id,
                                filter.as_ref(),
                            )
                            .unwrap(),
                    )
                    .unwrap()
                }
                "getEnergySession" => {
                    let id = query.id.as_deref().expect("getEnergySession id");
                    serde_json::to_value(
                        store
                            .get_energy_session(&scope.profile, &scope.vehicle_id, id)
                            .unwrap(),
                    )
                    .unwrap()
                }
                "summarizeEnergy" => {
                    let filter = query.query.as_ref().map(|q| EnergySummaryQuery {
                        kind: q.kind,
                        from: q.from,
                        to: q.to,
                    });
                    serde_json::to_value(
                        store
                            .summarize_energy(&scope.profile, &scope.vehicle_id, filter.as_ref())
                            .unwrap(),
                    )
                    .unwrap()
                }
                "listGeofences" => serde_json::to_value(
                    store
                        .list_geofences(&scope.profile, &scope.vehicle_id)
                        .unwrap(),
                )
                .unwrap(),
                "energyBackfillState" => serde_json::to_value(
                    store
                        .read_energy_backfill_state(&scope.profile, &scope.vehicle_id)
                        .unwrap(),
                )
                .unwrap(),
                _ => unreachable!(),
            };
            assert_close(
                &expected["outputs"][query.name.as_str()],
                &actual,
                &format!("{scenario}.outputs.{}", query.name),
            );
            checked += 1;
        }
        assert!(checked > 0, "{scenario}: no energy outputs checked");

        drop(store);
        let _ = fs::remove_dir_all(&data_dir);
    }
}

#[test]
fn invalid_geofence_input_is_rejected() {
    let dir = temp_dir("invalid-geofence");
    let store = Store::open_data_dir(&dir).unwrap();
    let input = GeofenceInput {
        name: Some("   ".into()),
        ..Default::default()
    };
    let err = store
        .create_geofence("shadow", "v1", &input, "geo-test", 1000)
        .unwrap_err();
    assert_eq!(err.to_string(), "地理围栏参数无效");
    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn incremental_sync_backtracks_into_open_charge_segment() {
    let dir = temp_dir("incremental");
    let store = Store::open_data_dir(&dir).unwrap();
    let base = 1_780_000_000_000_i64;
    for (offset, soc) in [(0, 50.0), (60_000, 60.0), (120_000, 70.0)] {
        let pos = VehicleLogPosition {
            profile: Some("shadow".into()),
            vehicle_id: "v1".into(),
            ts: base + offset,
            lat: Some(31.2),
            lng: Some(121.4),
            soc: Some(soc),
            range_km: Some(300.0),
            actual_range_km: Some(280.0),
            mileage: Some(1000.0),
            vehicle_state: Some(3.0),
            charge_state: Some(1.0),
            charging_power_w: Some(7000.0),
            inside_temp: Some(22.0),
            outside_temp: Some(16.0),
            software_version: Some("2.1.0".into()),
        };
        store.record_vehicle_log(&pos).unwrap();
    }
    let result = store
        .sync_energy_from_positions("shadow", "v1", Some(base + 60_000), base + 180_000)
        .unwrap();
    assert_eq!(result.charge, 1);
    assert_eq!(result.samples, 3);
    let sessions = store.list_energy_sessions("shadow", "v1", None).unwrap();
    assert_eq!(sessions.total, 1);
    let session = &sessions.sessions[0];
    assert_eq!(session.start_at, base);
    assert_eq!(session.end_at, Some(base + 120_000));
    assert_eq!(session.energy_kwh, Some(15.0));
    let detail = store
        .get_energy_session("shadow", "v1", &session.id)
        .unwrap()
        .unwrap();
    assert_eq!(detail.samples.len(), 3);
    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn position_sync_merges_into_overlapping_order_swap() {
    let dir = temp_dir("swap-merge");
    let store = Store::open_data_dir(&dir).unwrap();
    let base = 1_780_000_000_000_i64;
    let now = base + 3_600_000;
    let order = json!({
        "orderType": "pe_shaman_change",
        "orderName": "换电",
        "createTime": base / 1000,
        "orderStatus": "100",
        "orderStatusName": "已完成",
        "orderNo": "SW-MERGE-1",
        "resourceAddress": "上海虹桥蔚来换电站",
        "priceCash": "30",
        "extendInfo": {
            "order_finish_info": { "finish_time": (base + 480_000) / 1000 }
        }
    });
    store.record_orders_to_db("shadow", &[order], now).unwrap();
    let synced = store.sync_swap_orders_from_db("shadow", "v1", now).unwrap();
    assert_eq!(synced.upserted, 1);
    for (offset, soc) in [(0, 30.0), (60_000, 45.0), (120_000, 60.0)] {
        let pos = VehicleLogPosition {
            profile: Some("shadow".into()),
            vehicle_id: "v1".into(),
            ts: base + offset,
            lat: Some(31.2302),
            lng: Some(121.4802),
            soc: Some(soc),
            range_km: Some(300.0),
            actual_range_km: Some(280.0),
            mileage: Some(1000.0),
            vehicle_state: Some(4.0),
            charge_state: Some(0.0),
            charging_power_w: Some(0.0),
            inside_temp: Some(22.0),
            outside_temp: Some(16.0),
            software_version: Some("2.1.0".into()),
        };
        store.record_vehicle_log(&pos).unwrap();
    }
    store
        .sync_energy_from_positions("shadow", "v1", None, now)
        .unwrap();
    let sessions = store.list_energy_sessions("shadow", "v1", None).unwrap();
    assert_eq!(sessions.total, 1);
    let session = &sessions.sessions[0];
    assert_eq!(session.id, "swap:shadow:v1:SW-MERGE-1");
    assert_eq!(session.source, nio_core::SessionSource::SwapOrder);
    assert_eq!(session.order_no.as_deref(), Some("SW-MERGE-1"));
    assert_eq!(session.start_soc, Some(30.0));
    assert_eq!(session.end_soc, Some(60.0));
    assert_eq!(session.energy_kwh, Some(22.5));
    assert_eq!(session.energy_source, nio_core::EnergySource::SocDelta);
    assert_eq!(session.lat, Some(31.2302));
    assert_eq!(session.confidence, nio_core::Confidence::High);
    assert_eq!(session.cost, Some(30.0));
    assert_eq!(session.cost_source, nio_core::CostSource::Order);
    let detail = store
        .get_energy_session("shadow", "v1", "swap:shadow:v1:SW-MERGE-1")
        .unwrap()
        .unwrap();
    assert_eq!(detail.samples.len(), 3);
    drop(store);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_swap_waits_for_a_real_rise_even_when_the_order_was_already_synced() {
    let dir = temp_dir("swap-queue");
    let store = Store::open_data_dir(&dir).unwrap();
    let at = |minute: i64| 1_780_000_000_000_i64 + minute * 60_000;
    let sample = |minute, soc: f64, state: i64| {
        let position = json!({
            "profile": "p", "vehicleId": "v", "ts": at(minute), "soc": soc,
            "vehicleState": state, "chargeState": i64::from(state == 3),
        });
        store
            .record_vehicle_log(&serde_json::from_value(position).unwrap())
            .unwrap();
    };
    let order = |number: &str, minute| {
        json!({
            "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "v",
            "createTime": at(minute), "orderStatus": "100", "priceCash": "9",
        })
    };
    let mut finished = order("finished", 120);
    finished["extendInfo"] = json!({"order_finish_info": {"finish_time": at(130)}});
    let orders = [
        order("queue", 0),
        finished,
        order("flat", 240),
        order("missing", 360),
        order("next", 380),
    ];
    sample(-1, 12.0, 1);
    sample(1, 12.0, 2);
    // The first observation after the missing swap actually belongs to the next order.
    sample(359, 20.0, 1);
    sample(386, 80.0, 2);
    store.record_orders_to_db("p", &orders, 1).unwrap();
    store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    let get = |number| {
        let id = format!("swap:p:v:{number}");
        store
            .get_energy_session("p", "v", &id)
            .unwrap()
            .unwrap()
            .session
    };
    sample(3, 14.0, 4);
    let waiting = get("queue");
    assert_eq!(
        (waiting.start_soc, waiting.end_soc, waiting.energy_kwh),
        (Some(12.0), None, None)
    );
    sample(6, 15.0, 2);
    sample(7, 16.0, 1);
    let swapped = get("queue");
    assert_eq!(
        (swapped.end_at, swapped.end_soc, swapped.energy_kwh),
        (None, Some(15.0), Some(2.25))
    );
    assert_eq!(swapped.energy_source, nio_core::EnergySource::SocDelta);

    sample(120, 20.0, 2);
    sample(125, 60.0, 4);
    sample(130, 80.0, 2);
    assert_eq!(get("finished").end_soc, Some(80.0));
    // The rise during the subsequent charge belongs to that charge alone.
    sample(240, 40.0, 2);
    sample(250, 40.0, 3);
    sample(260, 60.0, 3);
    assert_eq!(get("flat").end_soc, None);
    assert_eq!(get("missing").end_soc, None);
    assert_eq!(get("next").energy_kwh, Some(45.0));
    let summary = store.summarize_energy("p", "v", None).unwrap();
    assert_eq!(summary.bucket.swap_energy_kwh, 92.25);

    // The order can report no gain even when the sampled SOC rose. Only an absent
    // figure falls back to the estimate, and the SOC still comes from the car.
    for (number, kwh) in [
        ("queue", Some(-1.3)),
        ("finished", Some(0.0)),
        ("next", None),
    ] {
        store
            .save_swap_detail("p", number, None, kwh, at(400))
            .unwrap();
    }
    let archive = store.swap_archive("p", "v").unwrap();
    for (number, index, kwh, soc) in [("queue", 0, -1.3, 15.0), ("finished", 1, 0.0, 80.0)] {
        let row = get(number);
        let swap = &archive.swaps[index];
        assert_eq!((row.energy_kwh, row.end_soc), (Some(kwh), Some(soc)));
        assert_eq!(row.energy_source, nio_core::EnergySource::Order);
        assert_eq!(swap.energy_kwh, row.energy_kwh);
        assert_eq!(swap.energy_source, row.energy_source);
        assert!(swap.reading.is_none());
    }
    assert_eq!(
        archive.swaps[4].energy_source,
        nio_core::EnergySource::SocDelta
    );
    assert_eq!(archive.swaps[4].energy_kwh, Some(45.0));
    let summary = store.summarize_energy("p", "v", None).unwrap();
    assert_eq!(summary.bucket.swap_energy_kwh, 45.0);
    assert_eq!(summary.avg_cost_per_kwh, Some(0.2));
    let recorded = store.list_energy_sessions("p", "v", None).unwrap();
    let raw = recorded
        .sessions
        .iter()
        .find(|row| row.id == swapped.id)
        .unwrap();
    assert_eq!(
        (raw.end_soc, raw.energy_kwh),
        (Some(12.0), None),
        "as seen by MQTT"
    );
    fs::remove_dir_all(dir).unwrap();
}

/// The station is around the corner: the odometer, in whole kilometres, says that the car stood.
#[test]
fn a_charge_at_home_does_not_take_what_a_swap_brought() {
    let dir = temp_dir("swap-near-home");
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let base = 1_780_000_000_000_i64;
    let minute = 60_000;
    let sample = |at: i64, charging: bool, soc: f64| {
        let position = json!({
            "profile": "p", "vehicleId": "v", "ts": base + at * minute, "lat": 31.0, "lng": 121.5,
            "soc": soc, "mileage": 1000, "vehicleState": if charging { 3 } else { 2 },
            "chargeState": i64::from(charging), "chargingPowerW": if charging { 7000 } else { 0 },
        });
        store
            .record_vehicle_log(&serde_json::from_value(position).unwrap())
            .unwrap();
    };
    sample(0, false, 20.0);
    // Nothing was read during the swap. Plugged in at home a few minutes after it.
    sample(128, true, 90.0);
    sample(180, true, 98.0);
    sample(200, false, 100.0);
    let charges = || {
        store
            .sync_energy_from_positions("p", "v", Some(base), 1)
            .unwrap();
        let list = store.list_energy_sessions("p", "v", None).unwrap();
        let charges = list.sessions.into_iter();
        let charges = charges.filter(|row| row.kind == EnergyKind::Charge);
        let charges = charges.map(|row| (row.start_soc, row.end_soc, row.energy_kwh));
        charges.collect::<Vec<_>>()
    };
    assert_eq!(charges(), [(Some(20.0), Some(100.0), Some(60.0))]);
    let order = json!({
        "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "v", "priceCash": "90",
        "createTime": (base + 120 * minute) / 1000, "orderStatus": "100",
        "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
    });
    store.record_orders_to_db("p", &[order], 1).unwrap();
    store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    assert_eq!(charges(), [(Some(90.0), Some(100.0), Some(7.5))]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn older_geofence_rules_gain_the_notify_column() {
    let dir = std::env::temp_dir().join(format!("nio-store-notify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("nio-mate.db");
    let store = Store::open_file(&file).unwrap();
    let input = serde_json::from_value(serde_json::json!({
        "name": "Home", "lat": 31.0, "lng": 121.5, "radiusM": 100.0, "costPerKwh": 0.5, "notify": true,
    }))
    .unwrap();
    assert!(
        store
            .create_geofence("p", "v", &input, "g", 1)
            .unwrap()
            .notify
    );
    store
        .connection()
        .execute_batch("ALTER TABLE geofence_rules DROP COLUMN notify")
        .unwrap();
    drop(store);

    let store = Store::open_file(&file).unwrap();
    let on = serde_json::json!({"notify": true});
    assert!(!store.list_geofences("p", "v").unwrap()[0].notify);
    store
        .update_geofence("p", "v", "g", on.as_object().unwrap(), 2)
        .unwrap();
    let fence = &store.list_geofences("p", "v").unwrap()[0];
    assert!(fence.notify && fence.cost_per_kwh == 0.5);
    std::fs::remove_dir_all(dir).unwrap();
}

type Costs = (Option<f64>, Option<f64>, String);

/// What the geofence says the only charge cost, what it counts with, and why.
fn costs_of(store: &Store) -> Costs {
    let sql = "SELECT geofence_cost, cost, cost_source FROM energy_sessions";
    let connection = store.connection();
    let row = connection.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
    row.unwrap()
}

#[test]
fn a_charge_in_a_geofence_without_a_price_costs_nobody_knows_what() {
    let dir = std::env::temp_dir().join(format!("nio-store-free-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("nio-mate.db");
    let store = Store::open_file(&file).unwrap();
    let unknown: Costs = (None, None, "none".to_string());
    let free: Costs = (Some(0.0), Some(0.0), "geofence".to_string());
    store
        .connection()
        .execute_batch(
            "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, lat, lng,
                energy_kwh, created_at, updated_at)
             VALUES ('c', 'p', 'v', 'charge', 'positions', 1780000000000, 31.0, 121.5, 10.0, 1, 1)",
        )
        .unwrap();
    let home = json!({"name": "Home", "lat": 31.0, "lng": 121.5, "radiusM": 100.0});
    let home: GeofenceInput = serde_json::from_value(home).unwrap();
    store.create_geofence("p", "v", &home, "g", 1).unwrap();
    assert_eq!(costs_of(&store), unknown);
    let change = |patch: Value| {
        let fence = store.update_geofence("p", "v", "g", patch.as_object().unwrap(), 2);
        fence.unwrap().unwrap().free
    };
    assert!(change(json!({"free": true})));
    assert_eq!(costs_of(&store), free);
    // A price replaces the mark, also when only the price is sent.
    assert!(!change(json!({"costPerKwh": 0.5})));
    assert_eq!(costs_of(&store).1, Some(5.0));
    change(json!({"costPerKwh": 0}));
    drop(store);

    // A database from before the mark stored 0 without a price. A price of 0 was entered by hand.
    let opened = |tariffs: &str, cost: i64, source: &str| {
        let store = Store::open_file(&file).unwrap();
        store
            .connection()
            .execute_batch(&format!(
                "UPDATE geofence_rules SET tariffs = '{tariffs}';
                 UPDATE energy_sessions SET geofence_cost = 0, cost = {cost}, cost_source = '{source}';
                 ALTER TABLE geofence_rules DROP COLUMN free"
            ))
            .unwrap();
        drop(store);
        costs_of(&Store::open_file(&file).unwrap())
    };
    assert_eq!(opened("[]", 0, "geofence"), unknown);
    let by_hand = (None, Some(7.0), "manual".to_string());
    assert_eq!(opened("[]", 7, "manual"), by_hand);
    let from = |day: &str| format!(r#"[{{"from":"{day}","costPerKwh":0,"periods":[]}}]"#);
    let always = r#"[{"costPerKwh":0,"periods":[]}]"#;
    assert_eq!(opened(always, 0, "geofence"), free);
    assert_eq!(opened(&from("2026-05-29"), 0, "geofence"), free);
    assert_eq!(opened(&from("2026-05-30"), 0, "geofence"), unknown);

    // So does a backup from then.
    let store = Store::open_file(&file).unwrap();
    store
        .connection()
        .execute_batch("UPDATE geofence_rules SET tariffs = '[]'; UPDATE energy_sessions SET geofence_cost = 0, cost = 0, cost_source = 'geofence'")
        .unwrap();
    let mut backup = store.export_vehicle("p", "p", "v").unwrap();
    let rules = &mut backup["tables"]["geofence_rules"];
    let columns = rules["columns"].as_array_mut().unwrap();
    let mark = columns.iter().position(|name| name == "free").unwrap();
    columns.remove(mark);
    for row in rules["rows"].as_array_mut().unwrap() {
        row.as_array_mut().unwrap().remove(mark);
    }
    store.import_vehicle("p", "p", "v", &backup, None).unwrap();
    assert_eq!(costs_of(&store), unknown);
    fs::remove_dir_all(dir).unwrap();
}
