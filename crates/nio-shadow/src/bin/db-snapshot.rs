//! Read-only comparison snapshot of an existing SQLite copy for one scope.
//!
//! Usage: `db-snapshot <nio-mate.db> <profile> <vehicleId> <out.json>`
//! Pair with `tsx scripts/shadow-db-compare.ts --db <copy> --profile <p> --vehicle-id <v> --actual <out.json>`.

use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use nio_store::Store;
use serde_json::{json, Value};

fn to_value<T: serde::Serialize>(result: nio_store::Result<T>) -> Result<Value, String> {
    let value = result.map_err(|err| err.to_string())?;
    serde_json::to_value(value).map_err(|err| err.to_string())
}

fn run(args: &[String]) -> Result<(), String> {
    let store = Store::open_file(Path::new(&args[0])).map_err(|err| err.to_string())?;
    let profile = &args[1];
    let vehicle_id = &args[2];
    let outputs = json!({
        "drives": to_value(store.list_drives(profile, vehicle_id, None))?,
        "states": to_value(store.list_vehicle_states(profile, vehicle_id, None))?,
        "updates": to_value(store.list_software_updates(profile, vehicle_id, None))?,
        "energySessions": to_value(store.list_energy_sessions(profile, vehicle_id, None))?,
        "energySummary": to_value(store.summarize_energy(profile, vehicle_id, None))?,
        "geofences": to_value(store.list_geofences(profile, vehicle_id))?,
        "backfillState": to_value(store.read_energy_backfill_state(profile, vehicle_id))?,
        "analyticsSummary": to_value(store.analytics_summary(profile))?,
        "checkins": to_value(store.read_checkin_history(Some(profile), 400))?,
        "orders": to_value(store.read_recent_orders(profile, 500))?,
        "carSettings": to_value(store.read_car_settings(profile, vehicle_id))?,
        "globalSettings": to_value(store.read_global_settings())?,
    });
    let snapshot = json!({
        "scenario": "db-snapshot",
        "tz": "Asia/Shanghai",
        "now": 0,
        "outputs": outputs,
    });
    let output_path = Path::new(&args[3]);
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    let body = serde_json::to_string_pretty(&snapshot).map_err(|err| err.to_string())?;
    fs::write(output_path, format!("{body}\n")).map_err(|err| err.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() != 4 {
        eprintln!("用法: db-snapshot <nio-mate.db> <profile> <vehicleId> <out.json>");
        return ExitCode::from(2);
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}
