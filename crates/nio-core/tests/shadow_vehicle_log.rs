//! Shadow parity for the vehicle-log derivations: replay every
//! `recordVehicleLog` step of the three Phase 1 scenarios and compare the
//! `listDrives` / `listVehicleStates` / `listSoftwareUpdates` outputs against
//! the TS oracle baselines in `fixtures/shadow/scenarios/*/expected.json`.

use nio_core::{
    build_drives, build_software_updates, build_states, DriveRecord, SoftwareUpdateRecord,
    VehicleLogPosition, VehicleStateRecord, DEFAULT_USABLE_KWH,
};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

const TOLERANCE: f64 = 0.01;
const SCENARIOS: [&str; 3] = ["charge-drive-charge", "swap-order-enrichment", "edge-cases"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scope {
    profile: String,
    vehicle_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    op: String,
    #[serde(default)]
    positions: Vec<VehicleLogPosition>,
}

#[derive(Debug, Deserialize)]
struct Query {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    scenario: String,
    scope: Scope,
    steps: Vec<Step>,
    queries: Vec<Query>,
}

fn profile_of(pos: &VehicleLogPosition) -> &str {
    match pos.profile.as_deref() {
        Some(value) if !value.is_empty() => value,
        _ => "local",
    }
}

/// Mirrors `recordVehicleLog`: per-position upsert keyed by (profile, vehicle_id, ts).
fn replay_positions(manifest: &Manifest) -> Vec<VehicleLogPosition> {
    let mut rows: Vec<VehicleLogPosition> = Vec::new();
    for step in &manifest.steps {
        if step.op != "recordVehicleLog" {
            continue;
        }
        for pos in &step.positions {
            let mut row = pos.clone();
            row.profile = Some(profile_of(pos).to_string());
            let same = |existing: &VehicleLogPosition| {
                profile_of(existing) == profile_of(&row)
                    && existing.vehicle_id == row.vehicle_id
                    && existing.ts == row.ts
            };
            match rows.iter_mut().find(|existing| same(existing)) {
                Some(existing) => *existing = row,
                None => rows.push(row),
            }
        }
    }
    rows
}

fn scoped(rows: &[VehicleLogPosition], scope: &Scope) -> Vec<VehicleLogPosition> {
    rows.iter()
        .filter(|p| profile_of(p) == scope.profile && p.vehicle_id == scope.vehicle_id)
        .cloned()
        .collect()
}

fn drives_output(
    rows: &[VehicleLogPosition],
    scope: &Scope,
    limit: Option<usize>,
) -> Vec<DriveRecord> {
    let mut drives = build_drives(&scoped(rows, scope), DEFAULT_USABLE_KWH);
    drives.sort_by_key(|drive| std::cmp::Reverse(drive.start_at));
    drives.truncate(limit.unwrap_or(200));
    drives
}

fn states_output(
    rows: &[VehicleLogPosition],
    scope: &Scope,
    limit: Option<usize>,
) -> Vec<VehicleStateRecord> {
    let mut states = build_states(&scoped(rows, scope));
    states.sort_by_key(|state| std::cmp::Reverse(state.start_at));
    states.truncate(limit.unwrap_or(500));
    states.reverse();
    states
}

fn updates_output(
    rows: &[VehicleLogPosition],
    scope: &Scope,
    limit: Option<usize>,
) -> Vec<SoftwareUpdateRecord> {
    let mut updates = build_software_updates(&scoped(rows, scope));
    updates.sort_by_key(|update| std::cmp::Reverse(update.start_at));
    updates.truncate(limit.unwrap_or(100));
    updates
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

fn scenario_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/shadow/scenarios")
        .join(name)
}

#[test]
fn vehicle_log_outputs_match_ts_shadow_baseline() {
    for scenario in SCENARIOS {
        let dir = scenario_dir(scenario);
        let manifest: Manifest =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest.scenario, scenario);
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
        let rows = replay_positions(&manifest);
        let mut compared = 0usize;
        for query in &manifest.queries {
            let scope = query.scope.as_ref().unwrap_or(&manifest.scope);
            let actual = match query.kind.as_str() {
                "listDrives" => {
                    serde_json::to_value(drives_output(&rows, scope, query.limit)).unwrap()
                }
                "listVehicleStates" => {
                    serde_json::to_value(states_output(&rows, scope, query.limit)).unwrap()
                }
                "listSoftwareUpdates" => {
                    serde_json::to_value(updates_output(&rows, scope, query.limit)).unwrap()
                }
                _ => continue,
            };
            let expected_value = &expected["outputs"][query.name.as_str()];
            assert_close(
                expected_value,
                &actual,
                &format!("{scenario}.outputs.{}", query.name),
            );
            compared += 1;
        }
        assert!(
            compared > 0,
            "{scenario}: no vehicle-log queries were compared"
        );
    }
}
