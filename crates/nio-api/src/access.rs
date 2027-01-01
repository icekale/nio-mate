//! What each visitor may ask for. Everything is decided here on the server; the pages only leave out
//! what would be refused.

use nio_auth::{Level, Rights, Visitor};
use serde_json::{json, Value};

/// Names, hides and shows again a car that has left the account.
pub const COMPANION_ROUTE: &str = "/api/companion";

/// Who sent a request: the administrator, or somebody the administrator let in.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    pub visitor: Option<Visitor>,
}

impl Caller {
    /// The rights that limit this caller; an administrator has none.
    pub fn limits(&self) -> Option<&Rights> {
        let rights = self.visitor.as_ref().map(|visitor| &visitor.rights);
        rights.filter(|rights| rights.level < Level::Admin)
    }
}

/// The level a request needs. `None` is refused to every visitor below the administrator, so a new
/// route stays closed until it is listed here.
pub fn level_for(method: &str, path: &str) -> Option<Level> {
    let under = |prefixes: &[&str]| prefixes.iter().any(|prefix| path.starts_with(prefix));
    if method == "GET" {
        let status = matches!(
            path,
            "/api/session"
                | "/api/notifications"
                | "/api/app-update"
                | "/api/tray"
                | "/api/card-layout"
                | "/api/car-settings"
                | "/api/dispatch"
                | "/api/global-settings"
                | "/api/fetch-log"
                | "/api/software-updates"
                | "/api/vehicle-photos"
                | "/data/vehicle.json"
                | "/data/last-fetch.json"
                // These need the account to be shared too.
                | "/api/analytics"
                | "/api/checkin-history"
                | "/api/welfare"
                | "/api/stock-watch"
                | "/data/checkin.json"
                | "/data/checkin-history.json"
                | "/data/last-fetch-checkin.json"
                | "/data/welfare.json"
                | "/data/stock-watch.json"
        );
        if status || under(&["/api/vehicle-photos/", "/api/car-images/"]) {
            return Some(Level::Status);
        }
        let all = matches!(
            path,
            "/api/battery"
                | "/api/camping"
                | "/api/drive-rules"
                | "/api/drives"
                | "/api/earlier-drives"
                | "/api/energy-sessions"
                | "/api/energy-summary"
                | "/api/fixed-costs"
                | "/api/geocode/reverse"
                | "/api/geofences"
                | "/api/import-progress"
                | "/api/journeys"
                | "/api/maintenance"
                | "/api/parking"
                | "/api/parking-spot"
                | "/api/places"
                | "/api/route-plan"
                | "/api/station-live"
                | "/api/station-map"
                | "/api/station-map/detail"
                | "/api/station-map/search"
                | "/api/statistics"
                | "/api/swap-archive"
                | "/api/temperatures"
                | "/api/tracks"
                | "/api/trip-energy"
                | "/api/tyres"
                | "/api/vehicle-states"
                | "/data/change.json"
                | "/data/daily-history.json"
                | "/data/daily.json"
                | "/data/history.json"
                | "/data/journey-history.json"
                | "/data/journey.json"
                | "/data/last-fetch-change.json"
                | "/data/power.json"
        );
        let all = all || under(&["/api/drives/", "/api/energy-sessions/"]);
        return all.then_some(Level::All);
    }
    // Only changes which car this device shows.
    if (method, path) == ("POST", "/api/select") {
        return Some(Level::Status);
    }
    let writes = matches!(method, "POST" | "PUT" | "DELETE");
    let operate = matches!(
        path,
        "/api/car-settings"
            | "/api/card-layout"
            | "/api/companion"
            | "/api/drive-rules"
            | "/api/fetch-change"
            | "/api/fetch-checkin"
            | "/api/fetch-now"
            | "/api/fetch-vehicle"
            | "/api/fixed-costs"
            | "/api/geofences"
            | "/api/journeys"
            | "/api/maintenance"
            | "/api/parking-spot"
            | "/api/software-updates"
            | "/api/stock-watch/ack-alert"
            | "/api/stock-watch/check"
            | "/api/swap-archive"
            | "/api/verify"
            | "/api/welfare/refresh"
    ) || under(&[
        "/api/drives/",
        "/api/energy-sessions/",
        "/api/geofences/",
        "/api/vehicle-photos/",
    ]);
    (writes && operate).then_some(Level::Operate)
}

/// What can be asked about a car that has left the account: its records. Nothing about how it is
/// now, nothing NIO would have to answer, and no changes besides its name.
pub fn of_companion(method: &str, path: &str) -> bool {
    if path == COMPANION_ROUTE {
        return method == "PUT";
    }
    let records = level_for(method, path) == Some(Level::All)
        && !matches!(
            path,
            "/api/import-progress"
                | "/api/route-plan"
                | "/api/station-live"
                | "/api/station-map"
                | "/api/station-map/detail"
                | "/api/station-map/search"
        );
    let looks = matches!(
        path,
        // The backup only for the administrator, like that of every car.
        "/api/backup"
            | "/api/car-settings"
            | "/api/card-layout"
            | "/api/global-settings"
            | "/api/software-updates"
    );
    let looks = looks || path.starts_with("/api/car-images/");
    method == "GET" && (records || looks)
}

/// What only NIO can answer, with a login it still accepts. Everything else is kept here.
pub fn asks_nio(method: &str, path: &str) -> bool {
    let reads = matches!(
        path,
        "/api/fetch-change"
            | "/api/fetch-checkin"
            | "/api/fetch-now"
            | "/api/fetch-vehicle"
            | "/api/welfare/refresh"
    );
    path == "/api/station-live" || method == "POST" && reads
}

/// The parts of a car's report that say nothing about where it is.
const PLACELESS: [&str; 14] = [
    "vehicle_id",
    "soc_status",
    "exterior_status",
    "hvac_status",
    "door_status",
    "window_status",
    "tyre_status",
    "light_status",
    "heating_status",
    "maintain_status",
    "fota_status",
    "offcar_mode_status",
    "lv_batt_status",
    "connection_status",
];

/// Answers that [`trim`] has to look at.
pub fn needs_trim(path: &str) -> bool {
    matches!(
        path,
        "/data/vehicle.json"
            | "/data/change.json"
            | "/api/tray"
            | "/api/fetch-log"
            | "/api/dispatch"
    )
}

/// Leaves out what an answer holds beyond the rights of this visitor. `shared` says whether the
/// points and benefits in it belong to an account this visitor may see, `cars` are the ids of the
/// cars this visitor sees.
pub fn trim(path: &str, rights: &Rights, shared: bool, cars: &[String], body: &mut Value) {
    match path {
        "/data/vehicle.json" => {
            let Some(data) = body.get_mut("data").and_then(Value::as_object_mut) else {
                return;
            };
            if !shared {
                data.remove("checked_in");
            }
            if rights.level < Level::All {
                data.retain(|key, _| matches!(key.as_str(), "alarm" | "checked_in" | "status"));
                if let Some(status) = data.get_mut("status").and_then(Value::as_object_mut) {
                    status.retain(|key, _| PLACELESS.contains(&key.as_str()));
                }
            }
        }
        // The orders of the whole account, with addresses.
        "/data/change.json" => {
            let Some(result) = body.get_mut("resultData") else {
                return;
            };
            if let Some(orders) = result.get_mut("data").and_then(Value::as_array_mut) {
                orders.retain(|order| match order["vehicleId"].as_str().map(str::trim) {
                    Some(id) if !id.is_empty() => cars.iter().any(|car| car == id),
                    _ => shared,
                });
                let count = orders.len();
                result["total"] = json!(count);
            }
        }
        // Where and since when each car stands; the settings are needed to sort the cars.
        "/api/dispatch" if rights.level < Level::All => body["dispatch"]["cars"] = json!([]),
        "/api/tray" => {
            // The log names places and the orders are those of the whole account.
            body["logs"] = json!([]);
            body["orders"] = Value::Null;
            body["access"] = json!(rights.level);
            if !shared {
                body["checkins"] = json!([]);
                body["checkin"] = json!({
                    "checkedIn": false, "continuousDays": 0, "credit": null, "claimable": 0,
                    "boxes": 0, "welfareAt": null, "welfareError": null,
                });
            }
        }
        "/api/fetch-log" => {
            let logs = body.get_mut("logs").and_then(Value::as_array_mut);
            let Some(logs) = logs else {
                return;
            };
            let all = rights.level >= Level::All;
            logs.retain(|entry| match entry["slot"].as_str() {
                Some("checkin" | "welfare" | "stock_watch") => shared,
                _ => all,
            });
            for entry in logs.iter_mut().filter_map(Value::as_object_mut) {
                entry.remove("detail");
            }
        }
        _ => {}
    }
}

/// An alert says which cars it is about and which level it takes to read it. One without a car
/// concerns the administrator only.
pub fn may_hear(rights: &Rights, notice: &Value) -> bool {
    // One watch runs for all accounts, and what it watches is public.
    if notice["tag"] == "stock" {
        return !rights.accounts.is_empty();
    }
    let cars = notice["cars"].as_array().into_iter().flatten();
    let cars: Vec<_> = cars.filter_map(Value::as_str).collect();
    let level = serde_json::from_value(notice["level"].clone()).unwrap_or(Level::All);
    !cars.is_empty() && rights.level >= level && cars.iter().all(|key| rights.cars.contains(*key))
}
