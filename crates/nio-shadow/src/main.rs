//! Shadow replay CLI: reads a Phase 1 shadow manifest, replays the steps the Rust
//! implementation supports into a fresh `nio-store` data directory, and writes the
//! canonical snapshot JSON (`docs/contracts/shadow.md` §3/§7).
//!
//! Usage: `nio-shadow <manifest.json> <snapshot.json>`
//! Exit codes: 0 success; 1 replay / IO failure; 2 argument or manifest error.
//!
//! Query types not implemented in Rust yet are omitted from `outputs`; compare the
//! result with `tsx scripts/shadow-compare.ts --scenario <id> --only-outputs <names> --actual <file>`.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::VehicleLogPosition;
use nio_store::Store;
use serde::Deserialize;
use serde_json::{json, Value};

const SUPPORTED_TZ: &str = "Asia/Shanghai";
const KNOWN_STEP_OPS: &[&str] = &[
    "recordVehicleLog",
    "recordOrdersToDb",
    "createGeofence",
    "syncEnergyFromPositions",
    "syncSwapOrdersFromDb",
    "ensureEnergyBackfilled",
    "overrideEnergyCost",
];
const KNOWN_QUERY_TYPES: &[&str] = &[
    "listDrives",
    "listVehicleStates",
    "listSoftwareUpdates",
    "listEnergySessions",
    "getEnergySession",
    "summarizeEnergy",
    "listGeofences",
    "getDriveDetail",
    "energyBackfillState",
];

#[derive(Debug, Deserialize)]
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
struct Query {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    scenario: String,
    tz: String,
    now: i64,
    scope: Scope,
    steps: Vec<Step>,
    queries: Vec<Query>,
}

fn validate_scope(scope: &Scope, label: &str) -> Result<(), String> {
    if scope.profile.trim().is_empty() || scope.vehicle_id.trim().is_empty() {
        return Err(format!("{label} 必须是非空字符串"));
    }
    Ok(())
}

fn to_value<T: serde::Serialize>(result: nio_store::Result<T>) -> Result<Value, String> {
    let value = result.map_err(|err| err.to_string())?;
    serde_json::to_value(value).map_err(|err| err.to_string())
}

fn replay(manifest: &Manifest, store: &Store) -> Result<BTreeMap<String, Value>, String> {
    validate_scope(&manifest.scope, "manifest.scope")?;
    if manifest.tz != SUPPORTED_TZ {
        return Err(format!("manifest.tz 仅支持 {SUPPORTED_TZ}"));
    }
    if manifest.now <= 0 {
        return Err("manifest.now 必须是正整数毫秒时间戳".into());
    }
    for step in &manifest.steps {
        if !KNOWN_STEP_OPS.contains(&step.op.as_str()) {
            return Err(format!("steps: 不支持的 op: {}", step.op));
        }
        if step.op != "recordVehicleLog" {
            continue;
        }
        for pos in &step.positions {
            store
                .record_vehicle_log(pos)
                .map_err(|err| err.to_string())?;
        }
    }

    let mut queries: Vec<&Query> = manifest.queries.iter().collect();
    queries.sort_by(|a, b| a.name.cmp(&b.name));
    let mut seen = BTreeSet::new();
    let mut outputs = BTreeMap::new();
    for query in queries {
        if !seen.insert(query.name.as_str()) {
            return Err(format!("queries 中存在重复 name: {}", query.name));
        }
        if !KNOWN_QUERY_TYPES.contains(&query.kind.as_str()) {
            return Err(format!(
                "queries.{}: 不支持的 type: {}",
                query.name, query.kind
            ));
        }
        let scope = query.scope.as_ref().unwrap_or(&manifest.scope);
        validate_scope(scope, "query.scope")?;
        let value = match query.kind.as_str() {
            "listDrives" => Some(to_value(store.list_drives(
                &scope.profile,
                &scope.vehicle_id,
                query.limit,
            ))?),
            "listVehicleStates" => Some(to_value(store.list_vehicle_states(
                &scope.profile,
                &scope.vehicle_id,
                query.limit,
            ))?),
            "listSoftwareUpdates" => Some(to_value(store.list_software_updates(
                &scope.profile,
                &scope.vehicle_id,
                query.limit,
            ))?),
            "getDriveDetail" => {
                let id = query
                    .id
                    .as_deref()
                    .ok_or_else(|| format!("getDriveDetail 缺少 id: {}", query.name))?;
                Some(to_value(store.get_drive_detail(
                    &scope.profile,
                    &scope.vehicle_id,
                    id,
                ))?)
            }
            // Known query types not yet implemented in Rust are omitted on purpose.
            _ => None,
        };
        if let Some(value) = value {
            outputs.insert(query.name.clone(), value);
        }
    }
    Ok(outputs)
}

fn temp_data_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    env::temp_dir().join(format!("nio-shadow-{}-{nanos}", std::process::id()))
}

fn run(args: &[String]) -> Result<(), (u8, String)> {
    if args.len() != 2 {
        return Err((2, "用法: nio-shadow <manifest.json> <snapshot.json>".into()));
    }
    let manifest_path = Path::new(&args[0]);
    let output_path = Path::new(&args[1]);
    let text = fs::read_to_string(manifest_path).map_err(|err| {
        (
            2,
            format!("无法读取 manifest {}: {err}", manifest_path.display()),
        )
    })?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|err| {
        (
            2,
            format!("无法解析 manifest {}: {err}", manifest_path.display()),
        )
    })?;

    let data_dir = temp_data_dir();
    let result = (|| -> Result<BTreeMap<String, Value>, String> {
        let store = Store::open_data_dir(&data_dir).map_err(|err| err.to_string())?;
        replay(&manifest, &store)
    })();
    let _ = fs::remove_dir_all(&data_dir);
    let outputs = result.map_err(|message| (1, message))?;

    let snapshot = json!({
        "scenario": manifest.scenario,
        "tz": manifest.tz,
        "now": manifest.now,
        "outputs": outputs,
    });
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| (1, format!("无法创建输出目录: {err}")))?;
        }
    }
    let body = serde_json::to_string_pretty(&snapshot)
        .map_err(|err| (1, format!("无法序列化快照: {err}")))?;
    fs::write(output_path, format!("{body}\n"))
        .map_err(|err| (1, format!("无法写入快照 {}: {err}", output_path.display())))?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}
