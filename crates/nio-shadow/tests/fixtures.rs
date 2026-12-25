use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

const TOLERANCE: f64 = 0.01;
const SCENARIOS: [&str; 3] = ["charge-drive-charge", "swap-order-enrichment", "edge-cases"];
const VEHICLE_LOG_QUERY_TYPES: [&str; 4] = [
    "listDrives",
    "listVehicleStates",
    "listSoftwareUpdates",
    "getDriveDetail",
];
const ENERGY_QUERY_TYPES: [&str; 4] = [
    "listEnergySessions",
    "getEnergySession",
    "summarizeEnergy",
    "listGeofences",
];
const UNSUPPORTED_ENERGY_STEP_OPS: [&str; 4] = [
    "recordOrdersToDb",
    "syncSwapOrdersFromDb",
    "ensureEnergyBackfilled",
    "overrideEnergyCost",
];

fn scope_key(
    scope: Option<&Value>,
    default_profile: &str,
    default_vehicle_id: &str,
) -> (String, String) {
    match scope {
        Some(scope) => (
            scope["profile"].as_str().unwrap_or("").to_string(),
            scope["vehicleId"].as_str().unwrap_or("").to_string(),
        ),
        None => (default_profile.to_string(), default_vehicle_id.to_string()),
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_output(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "nio-shadow-out-{tag}-{}-{nanos}.json",
        std::process::id()
    ))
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
fn rust_snapshot_matches_ts_baseline_for_supported_outputs() {
    for scenario in SCENARIOS {
        let dir = repo_root().join("fixtures/shadow/scenarios").join(scenario);
        let manifest_path = dir.join("manifest.json");
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();

        let (default_profile, default_vehicle_id) = scope_key(Some(&manifest["scope"]), "", "");
        let mut unsupported_scopes: BTreeSet<(String, String)> = BTreeSet::new();
        for step in manifest["steps"].as_array().unwrap() {
            let op = step["op"].as_str().unwrap_or("");
            if UNSUPPORTED_ENERGY_STEP_OPS.contains(&op) {
                unsupported_scopes.insert(scope_key(
                    step.get("scope"),
                    &default_profile,
                    &default_vehicle_id,
                ));
            }
        }

        let mut expected_names: Vec<String> = manifest["queries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|query| {
                let kind = query["type"].as_str().unwrap_or("");
                if VEHICLE_LOG_QUERY_TYPES.contains(&kind) {
                    return true;
                }
                if !ENERGY_QUERY_TYPES.contains(&kind) {
                    return false;
                }
                let scope = scope_key(query.get("scope"), &default_profile, &default_vehicle_id);
                !unsupported_scopes.contains(&scope)
            })
            .map(|query| query["name"].as_str().unwrap().to_string())
            .collect();
        assert!(
            !expected_names.is_empty(),
            "{scenario}: no supported queries in manifest"
        );
        expected_names.sort();

        let output_path = temp_output(scenario);
        let status = Command::new(env!("CARGO_BIN_EXE_nio-shadow"))
            .arg(&manifest_path)
            .arg(&output_path)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "{scenario}: nio-shadow exited with {status}"
        );
        let snapshot: Value =
            serde_json::from_str(&fs::read_to_string(&output_path).unwrap()).unwrap();
        let _ = fs::remove_file(&output_path);

        assert_eq!(snapshot["scenario"], manifest["scenario"]);
        assert_eq!(snapshot["tz"], manifest["tz"]);
        assert_eq!(snapshot["now"], manifest["now"]);

        let mut actual_names: Vec<String> = snapshot["outputs"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        actual_names.sort();
        assert_eq!(
            actual_names, expected_names,
            "{scenario}: output names differ"
        );
        for name in &expected_names {
            assert_close(
                &expected["outputs"][name.as_str()],
                &snapshot["outputs"][name.as_str()],
                &format!("{scenario}.outputs.{name}"),
            );
        }
    }
}

#[test]
fn missing_arguments_exit_with_code_2() {
    let output = Command::new(env!("CARGO_BIN_EXE_nio-shadow"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
