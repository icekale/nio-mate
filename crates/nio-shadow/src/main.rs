//! Shadow replay CLI: reads a Phase 1 shadow manifest, replays the steps the Rust
//! implementation supports into a fresh `nio-store` data directory, and writes the
//! canonical snapshot JSON (`docs/contracts/shadow.md` §3/§7).
//!
//! Usage: `nio-shadow <manifest.json> <snapshot.json>`
//! Exit codes: 0 success; 1 replay / IO failure; 2 argument or manifest error.
//!
//! Replays `recordVehicleLog`, `recordOrdersToDb`, `createGeofence` (deterministic
//! `geo-` UUID counter), `syncEnergyFromPositions`, `syncSwapOrdersFromDb` and
//! `overrideEnergyCost`. Energy query outputs are emitted only for scopes without
//! unsupported write steps; other unimplemented query types are omitted from
//! `outputs`. Compare with
//! `tsx scripts/shadow-compare.ts --scenario <id> --only-outputs <names> --actual <file>`.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use nio_core::{EnergyKind, VehicleLogPosition};
use nio_store::{EnergyListQuery, EnergySummaryQuery, GeofenceInput, Store};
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

impl Scope {
    fn key(&self) -> (String, String) {
        (self.profile.clone(), self.vehicle_id.clone())
    }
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

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListQueryInput {
    kind: Option<EnergyKind>,
    from: Option<f64>,
    to: Option<f64>,
    limit: Option<f64>,
    offset: Option<f64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SummaryQueryInput {
    kind: Option<EnergyKind>,
    from: Option<f64>,
    to: Option<f64>,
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
    #[serde(default)]
    query: Option<Value>,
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

fn parse_list_query(query: &Option<Value>, name: &str) -> Result<Option<EnergyListQuery>, String> {
    let Some(value) = query else {
        return Ok(None);
    };
    let input: ListQueryInput = serde_json::from_value(value.clone())
        .map_err(|err| format!("queries.{name}.query: {err}"))?;
    Ok(Some(EnergyListQuery {
        kind: input.kind,
        from: input.from,
        to: input.to,
        limit: input.limit,
        offset: input.offset,
    }))
}

fn parse_summary_query(
    query: &Option<Value>,
    name: &str,
) -> Result<Option<EnergySummaryQuery>, String> {
    let Some(value) = query else {
        return Ok(None);
    };
    let input: SummaryQueryInput = serde_json::from_value(value.clone())
        .map_err(|err| format!("queries.{name}.query: {err}"))?;
    Ok(Some(EnergySummaryQuery {
        kind: input.kind,
        from: input.from,
        to: input.to,
    }))
}

fn replay(manifest: &Manifest, store: &Store) -> Result<BTreeMap<String, Value>, String> {
    validate_scope(&manifest.scope, "manifest.scope")?;
    if manifest.tz != SUPPORTED_TZ {
        return Err(format!("manifest.tz 仅支持 {SUPPORTED_TZ}"));
    }
    if manifest.now <= 0 {
        return Err("manifest.now 必须是正整数毫秒时间戳".into());
    }
    let mut unsupported_scopes = BTreeSet::new();
    let mut geofence_seq: u64 = 0;
    for step in &manifest.steps {
        if !KNOWN_STEP_OPS.contains(&step.op.as_str()) {
            return Err(format!("steps: 不支持的 op: {}", step.op));
        }
        let scope = step.scope.as_ref().unwrap_or(&manifest.scope);
        validate_scope(scope, "step.scope")?;
        match step.op.as_str() {
            "recordVehicleLog" => {
                for pos in &step.positions {
                    store
                        .record_vehicle_log(pos)
                        .map_err(|err| err.to_string())?;
                }
            }
            "recordOrdersToDb" => {
                let orders = step
                    .orders
                    .as_ref()
                    .ok_or_else(|| "recordOrdersToDb 缺少 orders".to_string())?;
                store
                    .record_orders_to_db(&scope.profile, orders, manifest.now)
                    .map_err(|err| err.to_string())?;
            }
            "createGeofence" => {
                let input = step
                    .input
                    .as_ref()
                    .ok_or_else(|| "createGeofence 缺少 input".to_string())?;
                geofence_seq += 1;
                let id = format!("geo-00000000-0000-4000-8000-{geofence_seq:012}");
                store
                    .create_geofence(&scope.profile, &scope.vehicle_id, input, &id, manifest.now)
                    .map_err(|err| err.to_string())?;
            }
            "syncEnergyFromPositions" => {
                store
                    .sync_energy_from_positions(
                        &scope.profile,
                        &scope.vehicle_id,
                        step.from,
                        manifest.now,
                    )
                    .map_err(|err| err.to_string())?;
            }
            "syncSwapOrdersFromDb" => {
                store
                    .sync_swap_orders_from_db(&scope.profile, &scope.vehicle_id, manifest.now)
                    .map_err(|err| err.to_string())?;
            }
            "overrideEnergyCost" => {
                let id = step
                    .id
                    .as_deref()
                    .ok_or_else(|| "overrideEnergyCost 缺少 id".to_string())?;
                let cost = step
                    .cost
                    .ok_or_else(|| "overrideEnergyCost 缺少 cost".to_string())?;
                store
                    .override_energy_cost(
                        &scope.profile,
                        &scope.vehicle_id,
                        id,
                        cost,
                        step.notes.clone(),
                        manifest.now,
                    )
                    .map_err(|err| err.to_string())?;
            }
            _ => {
                unsupported_scopes.insert(scope.key());
            }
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
        let energy_ready = !unsupported_scopes.contains(&scope.key());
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
            "listEnergySessions" if energy_ready => {
                let filter = parse_list_query(&query.query, &query.name)?;
                Some(to_value(store.list_energy_sessions(
                    &scope.profile,
                    &scope.vehicle_id,
                    filter.as_ref(),
                ))?)
            }
            "getEnergySession" if energy_ready => {
                let id = query
                    .id
                    .as_deref()
                    .ok_or_else(|| format!("getEnergySession 缺少 id: {}", query.name))?;
                Some(to_value(store.get_energy_session(
                    &scope.profile,
                    &scope.vehicle_id,
                    id,
                ))?)
            }
            "summarizeEnergy" if energy_ready => {
                let filter = parse_summary_query(&query.query, &query.name)?;
                Some(to_value(store.summarize_energy(
                    &scope.profile,
                    &scope.vehicle_id,
                    filter.as_ref(),
                ))?)
            }
            "listGeofences" if energy_ready => Some(to_value(
                store.list_geofences(&scope.profile, &scope.vehicle_id),
            )?),
            // Known query types not yet implemented in Rust (or reading scopes with
            // unsupported write steps) are omitted on purpose.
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
