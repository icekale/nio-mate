//! The cars as Home Assistant's integration reads them: the same state that goes to an MQTT broker,
//! and why a car is not read any more. Fields: `docs/contracts/http-api.md`.

use nio_api::WorkspaceScope;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// What says where the car is.
const PLACES: [&str; 4] = ["latitude", "longitude", "position_at", "geofence"];

/// Every car of the accounts that has been read once. Those of an account the owner has unbound
/// are left out. Reads files and the database, so not for an async thread.
pub fn cars(
    db_dir: &Path,
    env: &BTreeMap<String, String>,
    scope: &WorkspaceScope,
    places: bool,
    now: i64,
) -> Result<Vec<Value>, String> {
    let store = Store::open_data_dir(db_dir).map_err(|err| {
        eprintln!("[home-assistant] 读取记录失败: {err}");
        "读取数据库失败".to_string()
    })?;
    let cars = scope.garage.iter();
    let cars = cars.filter(|(_, car)| !scope.unbound.contains(&car.id));
    let states = cars.filter_map(|(profile, car)| {
        let id = nio_auth::vehicle_key(profile, &car.id);
        let fences = store.list_geofences(profile, &car.id).unwrap_or_default();
        let known = (profile.as_str(), car, id.as_str());
        let mut state = crate::mqtt::car_state(&store, db_dir, known, &fences, now)?;
        state["stopped"] = if scope.ended.contains(&car.id) {
            json!("login")
        } else if nio_fetch::poll::car_paused(env, &car.id) {
            json!("paused")
        } else {
            Value::Null
        };
        if !places {
            for field in PLACES {
                state[field] = Value::Null;
            }
        }
        Some(state)
    });
    Ok(states.collect())
}
