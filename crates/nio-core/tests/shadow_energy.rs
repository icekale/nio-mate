//! Shadow parity for energy segmentation: replay the manifest positions the same
//! way `recordVehicleLog` stores them (INSERT OR REPLACE per profile/vehicle/ts),
//! then compare `build_energy_segments` against the TS `energySessions` and
//! `getEnergySession` baselines for the two positions-only scenarios.

use nio_core::{build_energy_segments, VehicleLogPosition, DEFAULT_USABLE_KWH};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;

const TOLERANCE: f64 = 0.01;
const SCENARIOS: [&str; 2] = ["charge-drive-charge", "edge-cases"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scope {
    profile: String,
    vehicle_id: String,
}

#[derive(Debug, Deserialize)]
struct Step {
    op: String,
    #[serde(default)]
    positions: Vec<VehicleLogPosition>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    scenario: String,
    scope: Scope,
    steps: Vec<Step>,
}

fn profile_of(pos: &VehicleLogPosition) -> &str {
    match pos.profile.as_deref() {
        Some(value) if !value.is_empty() => value,
        _ => "local",
    }
}

/// Mirrors `recordVehicleLog`: upsert keyed by (profile, vehicle_id, ts), last write wins.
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
fn charge_segments_match_ts_shadow_baseline() {
    for scenario in SCENARIOS {
        let dir = scenario_dir(scenario);
        let manifest: Manifest =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest.scenario, scenario);
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
        let rows = replay_positions(&manifest);
        let scoped: Vec<VehicleLogPosition> = rows
            .into_iter()
            .filter(|p| {
                profile_of(p) == manifest.scope.profile && p.vehicle_id == manifest.scope.vehicle_id
            })
            .collect();
        let segments = build_energy_segments(&scoped, DEFAULT_USABLE_KWH);

        let outputs = expected["outputs"].as_object().expect("outputs object");
        let expected_sessions = outputs["energySessions"]["sessions"]
            .as_array()
            .expect("energySessions.sessions array");
        assert_eq!(
            segments.len(),
            expected_sessions.len(),
            "{scenario}: segment count differs"
        );

        for segment in &segments {
            let id = format!(
                "charge:{}:{}:{}",
                manifest.scope.profile, manifest.scope.vehicle_id, segment.first_at
            );
            let expected_session = expected_sessions
                .iter()
                .find(|session| session["id"].as_str() == Some(id.as_str()))
                .unwrap_or_else(|| panic!("{scenario}: missing expected session {id}"));

            let actual_value = serde_json::to_value(segment).unwrap();
            let actual_obj = actual_value.as_object().unwrap();
            let mut projected_expected = Map::new();
            let mut projected_actual = actual_obj.clone();
            projected_actual.remove("samples");
            projected_actual.remove("firstAt");
            for key in actual_obj.keys() {
                if key == "samples" || key == "firstAt" {
                    continue;
                }
                projected_expected.insert(key.clone(), expected_session[key].clone());
            }
            assert_close(
                &Value::Object(projected_expected),
                &Value::Object(projected_actual),
                &format!("{scenario}.session.{id}"),
            );

            let expected_samples = outputs
                .values()
                .find_map(|value| {
                    let obj = value.as_object()?;
                    let session = obj.get("session")?.as_object()?;
                    if session.get("id").and_then(Value::as_str) == Some(id.as_str()) {
                        Some(obj.get("samples")?.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| panic!("{scenario}: missing sample detail for {id}"));
            let actual_samples = serde_json::to_value(&segment.samples).unwrap();
            assert_close(
                &expected_samples,
                &actual_samples,
                &format!("{scenario}.samples.{id}"),
            );
        }
    }
}
