use crate::access::COMPANION_ROUTE;
use crate::export::{self, Tongue};
use crate::mcp;
use crate::server::{
    WorkspaceHandler, WorkspaceRequest, WorkspaceResponse, WorkspaceScope, EXPORT_ROUTE,
};
use nio_store::companions::Companion;
use nio_store::earlier_accounts::EarlierAccount;
use nio_store::{
    CapacityChange, CarSettingsPatch, EnergyKind, EnergyListQuery, EnergySummaryQuery,
    GlobalSettingsPatch, Store,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

type Answer = Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>>;

/// The pages ask for the session every few seconds; years of records are not searched each time.
const COMPANIONS_KEPT_MS: i64 = 60_000;

struct Known {
    profiles: Vec<String>,
    current: BTreeSet<String>,
    at: i64,
    cars: Vec<Companion>,
}

pub struct StoreWorkspace {
    store: Mutex<Store>,
    companions: Mutex<Option<Known>>,
    profile: String,
    vehicle_id: String,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn query_pairs(query: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn query_get<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn all_vehicles(query: &str) -> bool {
    query_get(&query_pairs(query), "vehicles") == Some("all")
}

fn parse_epoch_param(raw: Option<&str>) -> Result<Option<f64>, ()> {
    let Some(raw) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let value: f64 = raw.parse().map_err(|_| ())?;
    if !value.is_finite() || value < 0.0 {
        return Err(());
    }
    Ok(Some(if value < 1e11 { value * 1000.0 } else { value }))
}

struct Filters {
    kind: Option<EnergyKind>,
    from: Option<f64>,
    to: Option<f64>,
}

fn parse_energy_filters(query: &str) -> Result<Filters, &'static str> {
    let pairs = query_pairs(query);
    let kind = match query_get(&pairs, "kind")
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        None => None,
        Some("charge") => Some(EnergyKind::Charge),
        Some("swap") => Some(EnergyKind::Swap),
        Some(_) => return Err("无效的能源类型"),
    };
    let from = parse_epoch_param(query_get(&pairs, "from")).map_err(|_| "时间范围无效")?;
    let to = parse_epoch_param(query_get(&pairs, "to")).map_err(|_| "时间范围无效")?;
    if let (Some(from), Some(to)) = (from, to) {
        if to <= from {
            return Err("时间范围无效");
        }
    }
    Ok(Filters { kind, from, to })
}

fn parse_paging(query: &str) -> Option<(i64, i64)> {
    let pairs = query_pairs(query);
    let parse = |name: &str, fallback: i64, min: i64, max: i64| -> Option<i64> {
        let raw = query_get(&pairs, name)
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let Some(raw) = raw else {
            return Some(fallback);
        };
        if !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let value: i64 = raw.parse().ok()?;
        if value < min || value > max {
            return None;
        }
        Some(value)
    };
    let limit = parse("limit", 100, 1, 500)?;
    let offset = parse("offset", 0, 0, i64::MAX / 2)?;
    Some((limit, offset))
}

fn json_response(status: u16, body: Value) -> WorkspaceResponse {
    WorkspaceResponse::json(status, body)
}

const GEOFENCE_FIELDS: [&str; 12] = [
    "name",
    "lat",
    "lng",
    "radiusM",
    "costPerKwh",
    "costPerMinute",
    "sessionFee",
    "tariffs",
    "free",
    "parking",
    "notify",
    "notes",
];

/// The statistics of a car. One that has left the account costs nothing after its last record.
fn statistics_of(
    store: &Store,
    profile: &str,
    vehicle_id: &str,
    until: Option<i64>,
) -> nio_store::Result<Value> {
    let now = until.unwrap_or_else(now_ms);
    let mut statistics = store.vehicle_statistics(profile, vehicle_id, now)?;
    if let Some(until) = until {
        statistics.fixed_costs.end_at(until);
    }
    Ok(json!(statistics))
}

/// Every car in the lists of the accounts or with records, in the lists' order, each with what
/// `read` finds out about it. `read` also gets the last record of a car that has left. Such a car
/// has a `key`, to change whether it counts in the totals: the pages leave it out when `leftOut`.
fn every_car(
    store: &Store,
    profile: &str,
    selected: &str,
    scope: &WorkspaceScope,
    key: &str,
    read: impl Fn(&str, &str, Option<i64>) -> nio_store::Result<Value>,
) -> nio_store::Result<Vec<Value>> {
    store.ensure_energy_backfilled(profile, selected, now_ms())?;
    let (cars, limited) = (scope.all_cars(), scope.limited);
    let mut vehicles: Vec<(String, String, Option<&nio_auth::NioCar>)> = cars
        .iter()
        .map(|(owner, car)| (owner.clone(), car.id.clone(), Some(car)))
        .collect();
    let current: BTreeSet<_> = cars.iter().map(|(_, car)| car.id.clone()).collect();
    let mut accounts = vec![scope.account_profile()];
    accounts.extend(scope.accounts.iter().map(String::as_str));
    if scope.accounts.is_empty() {
        accounts.extend(cars.iter().map(|(owner, _)| owner.as_str()));
    }
    let mut seen = BTreeSet::new();
    accounts.retain(|account| !limited && seen.insert(*account));
    let mut left = Vec::new();
    for account in accounts {
        for (owner, id) in store.cars_of(account)? {
            // Records from before a car was chosen are no car of their own.
            let nobody = id == nio_core::DEFAULT_VEHICLE && !vehicles.is_empty();
            if !nobody && !vehicles.iter().any(|(_, known, _)| *known == id) {
                vehicles.push((owner, id, None));
            }
        }
        left.extend(store.companions(account, &current)?);
    }
    vehicles
        .into_iter()
        .map(|(owner, id, car)| {
            let shown = id == selected && owner == profile;
            let left = left.iter().find(|left| car.is_none() && left.id == id);
            let until = left.map(|car| car.last_at);
            let (name, model) = match car {
                Some(car) => (Some(car.name.clone()), car.model.clone()),
                None => store.name_of_car(&owner, &id)?,
            };
            let mut entry = json!({
                "name": name,
                "model": model,
                "selected": shown,
                key: read(&owner, &id, until.or(scope.until.filter(|_| shown)))?,
            });
            if car.is_none() {
                entry["listed"] = json!(false);
            }
            if let Some(left) = left {
                entry["key"] = json!(nio_auth::vehicle_key(&owner, &id));
                entry["leftOut"] = json!(left.left_out);
            }
            Ok(entry)
        })
        .collect()
}

/// The same cars, each with a name of its own.
fn named_cars(
    store: &Store,
    profile: &str,
    selected: &str,
    scope: &WorkspaceScope,
    tongue: Tongue,
) -> nio_store::Result<Vec<mcp::Car>> {
    let found = RefCell::new(Vec::new());
    let read = |owner: &str, id: &str, until: Option<i64>| {
        let car = (owner.to_string(), id.to_string(), until);
        found.borrow_mut().push(car);
        Ok(Value::Null)
    };
    let listed = every_car(store, profile, selected, scope, "records", read)?;
    let mut cars: Vec<mcp::Car> = Vec::new();
    for (car, (profile, id, until)) in listed.iter().zip(found.into_inner()) {
        let name = match car["name"].as_str() {
            Some(name) => name.to_string(),
            None => tongue.say("老伙伴"),
        };
        let name = export::numbered(&name, |name| {
            cars.iter().any(|car| car.name.eq_ignore_ascii_case(name))
        });
        cars.push(mcp::Car {
            name,
            model: car["model"].as_str().map(str::to_string),
            former: car["listed"] == false,
            counted: car["leftOut"] != true,
            profile,
            id,
            until,
        });
    }
    Ok(cars)
}

fn not_found() -> WorkspaceResponse {
    json_response(404, json!({"ok": false, "error": "not_found"}))
}

fn decode_path_id(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn json_object(body: &[u8]) -> Option<serde_json::Map<String, Value>> {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(serde_json::Map::new());
    }
    match serde_json::from_str::<Value>(trimmed).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn parse_car_patch(map: &serde_json::Map<String, Value>) -> CarSettingsPatch {
    let mut patch = CarSettingsPatch::default();
    if let Some(value) = map.get("usableKwh").and_then(Value::as_f64) {
        if value.is_finite() && value > 0.0 && value < 1000.0 {
            patch.usable_kwh = Some(Some(value));
        }
    }
    if let Some(value) = map.get("capacityChanges") {
        // An unreadable list becomes an invalid entry, which saving refuses.
        let invalid = || {
            vec![CapacityChange {
                from: String::new(),
                usable_kwh: 0.0,
            }]
        };
        let changes = serde_json::from_value(value.clone());
        patch.capacity_changes = Some(changes.unwrap_or_else(|_| invalid()));
    }
    if let Some(value) = map.get("lfpBattery").and_then(Value::as_bool) {
        patch.lfp_battery = Some(value);
    }
    if let Some(value) = map.get("preferredRange").and_then(Value::as_str) {
        if value == "rated" || value == "ideal" {
            patch.preferred_range = Some(value.to_string());
        }
    }
    patch
}

fn parse_global_patch(map: &serde_json::Map<String, Value>) -> GlobalSettingsPatch {
    let mut patch = GlobalSettingsPatch::default();
    let text = |key: &str, allowed: &[&str]| -> Option<String> {
        let value = map.get(key).and_then(Value::as_str)?;
        allowed.contains(&value).then(|| value.to_string())
    };
    patch.unit_of_length = text("unitOfLength", &["km", "mi"]);
    patch.unit_of_temperature = text("unitOfTemperature", &["C", "F"]);
    patch.preferred_range = text("preferredRange", &["rated", "ideal"]);
    patch.theme_mode = text("themeMode", &["light", "system", "dark"]);
    if let Some(language) = map.get("language").and_then(Value::as_str) {
        let trimmed = language.trim();
        if !trimmed.is_empty() {
            patch.language = Some(trimmed.to_string());
        }
    }
    patch
}

fn parse_cost_body(
    map: &serde_json::Map<String, Value>,
) -> Result<(Option<f64>, Option<Option<String>>), &'static str> {
    let Some(raw_cost) = map.get("cost") else {
        return Err("费用必须是非负数字");
    };
    let cost = if raw_cost.is_null() {
        None
    } else if let Some(value) = raw_cost.as_f64() {
        if value.is_finite() && (0.0..=1e9).contains(&value) {
            Some(value)
        } else {
            return Err("费用必须是非负数字");
        }
    } else {
        return Err("费用必须是非负数字");
    };
    let mut notes = None;
    if let Some(raw_notes) = map.get("notes") {
        if raw_notes.is_null() {
            notes = Some(None);
        } else if let Some(text) = raw_notes.as_str() {
            let trimmed = text.trim();
            if trimmed.encode_utf16().count() > 500 {
                return Err("备注过长");
            }
            notes = Some(if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            });
        } else {
            return Err("备注过长");
        }
    }
    Ok((cost, notes))
}

impl StoreWorkspace {
    pub fn new(store: Store, profile: impl Into<String>, vehicle_id: impl Into<String>) -> Self {
        Self {
            store: Mutex::new(store),
            companions: Mutex::new(None),
            profile: profile.into(),
            vehicle_id: vehicle_id.into(),
        }
    }

    /// Follows the signed-in account and selected car; the startup values only apply
    /// when a request carries no session.
    fn owner<'a>(&'a self, request: &'a WorkspaceRequest) -> (&'a str, &'a str) {
        self.owner_in(request.scope.as_ref())
    }

    fn owner_in<'a>(&'a self, scope: Option<&'a WorkspaceScope>) -> (&'a str, &'a str) {
        match scope {
            Some(scope) => (
                nio_core::canonical_profile(Some(scope.profile.as_str())),
                scope
                    .vehicle_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .unwrap_or(nio_core::DEFAULT_VEHICLE),
            ),
            None => (self.profile.as_str(), self.vehicle_id.as_str()),
        }
    }

    fn account<'a>(request: &'a WorkspaceRequest, profile: &'a str) -> &'a str {
        let scope = request.scope.as_ref();
        scope.map_or(profile, |scope| match scope.account_profile() {
            "" => profile,
            account => account,
        })
    }

    /// Where the records of a car are, for the account that has it.
    pub fn keeper(&self, account: &str, vehicle_id: &str) -> nio_store::Result<String> {
        self.store.lock().unwrap().keeper(account, vehicle_id)
    }

    /// The selected car's part of the database.
    pub fn backup(&self, request: &WorkspaceRequest) -> nio_store::Result<Value> {
        let (profile, vehicle) = self.owner(request);
        let store = self.store.lock().unwrap();
        store.export_vehicle(profile, Self::account(request, profile), vehicle)
    }

    /// `left_at` is for a car that is not in the account any more.
    pub fn restore(
        &self,
        request: &WorkspaceRequest,
        database: &Value,
        left_at: Option<i64>,
    ) -> nio_store::Result<()> {
        let (profile, vehicle) = self.owner(request);
        let store = self.store.lock().unwrap();
        let account = Self::account(request, profile);
        store.import_vehicle(profile, account, vehicle, database, left_at)?;
        *self.companions.lock().unwrap() = None;
        Ok(())
    }

    /// Reading every trip takes seconds, so it happens on a connection of its own.
    fn export(&self, request: WorkspaceRequest) -> Answer {
        if request.method != "GET" {
            let refused = json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            return Box::pin(async move { refused });
        }
        let (profile, vehicle) = self.owner(&request);
        let (profile, vehicle) = (profile.to_string(), vehicle.to_string());
        let store = self.store.lock().unwrap().another();
        let work = move || -> nio_store::Result<Vec<u8>> {
            let (store, now) = (store?, now_ms());
            let pairs = query_pairs(&request.query);
            let tongue = Tongue {
                english: query_get(&pairs, "lang") == Some("en"),
            };
            let scope = request.scope.unwrap_or_default();
            let mut folders = Vec::new();
            for car in named_cars(&store, &profile, &vehicle, &scope, tongue)? {
                let of = (car.profile.as_str(), car.id.as_str());
                let folder = export::folder(&store, of, now, car.until, tongue)?;
                folders.push((car.name, folder));
            }
            Ok(export::file(folders, now, tongue))
        };
        Box::pin(async move {
            let failed = || {
                json_response(
                    500,
                    json!({"ok": false, "error": "读取数据库失败，没有导出"}),
                )
            };
            match tokio::task::spawn_blocking(work).await {
                Ok(Ok(body)) => WorkspaceResponse {
                    status: 200,
                    content_type: "application/zip".into(),
                    body,
                },
                Ok(Err(err)) => {
                    eprintln!("[nio-api] 导出失败: {err}");
                    failed()
                }
                Err(_) => failed(),
            }
        })
    }

    fn serve_sync(&self, request: WorkspaceRequest) -> WorkspaceResponse {
        let path = request.path.as_str();
        let method = request.method.as_str();
        let store = self.store.lock().unwrap();
        let (profile, vehicle) = self.owner(&request);
        let until = request.scope.as_ref().and_then(|scope| scope.until);
        // Time stands still for a car that has left the account.
        let today = until.unwrap_or_else(now_ms);

        if path == COMPANION_ROUTE {
            if method != "PUT" || until.is_none() {
                return not_found();
            }
            let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let (name, hidden) = (input["name"].as_str(), input["hidden"].as_bool());
            let left_out = input["leftOut"].as_bool();
            let saved = store.save_companion(profile, vehicle, name, hidden, left_out, now_ms());
            *self.companions.lock().unwrap() = None;
            return match saved {
                Ok(()) => json_response(200, json!({"ok": true})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        let account = Self::account(&request, profile);
        if path == "/api/analytics" && method == "GET" {
            return match store.analytics_summary(account) {
                Ok(summary) => json_response(200, json!({"ok": true, "summary": summary})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/checkin-history" && method == "GET" {
            return match (
                store.read_checkin_history(Some(account), 365),
                store.analytics_summary(account),
            ) {
                (Ok(history), Ok(summary)) => json_response(
                    200,
                    json!({"ok": true, "history": history, "summary": summary}),
                ),
                (Err(err), _) | (_, Err(err)) => {
                    json_response(500, json!({"ok": false, "error": err.to_string()}))
                }
            };
        }
        if path == "/api/drives" && method == "GET" {
            let limit = url::form_urlencoded::parse(request.query.as_bytes())
                .find(|(key, _)| key == "limit")
                .and_then(|(_, value)| value.parse().ok())
                .unwrap_or(200)
                .clamp(1, 100_000);
            return match store.labelled_drives(profile, vehicle, limit) {
                Ok(drives) => json_response(200, json!({"ok": true, "drives": drives})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/drives/labels" {
            if method != "PUT" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let ids = serde_json::from_value::<Vec<String>>(input["ids"].clone());
            // A missing category must not be taken for "back to the rules".
            let category = input
                .get("category")
                .filter(|v| v.is_null() || v.is_string());
            let (Ok(ids), Some(category)) = (ids, category) else {
                return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
            };
            return match store.save_drive_categories(
                profile,
                vehicle,
                &ids,
                category.as_str(),
                now_ms(),
            ) {
                Ok(saved) => json_response(200, json!({"ok": true, "saved": saved})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/drive-rules" {
            let saved = match method {
                "GET" => store.drive_rules(profile, vehicle),
                "PUT" => {
                    let rules = json_object(&request.body)
                        .and_then(|mut map| serde_json::from_value(map.remove("rules")?).ok());
                    let Some(rules) = rules else {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    };
                    store.save_drive_rules(profile, vehicle, rules, now_ms())
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            return match saved {
                Ok(rules) => json_response(200, json!({"ok": true, "rules": rules})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if let Some(rest) = path.strip_prefix("/api/drives/") {
            if let Some(id) = rest.strip_suffix("/join").filter(|id| !id.contains('/')) {
                let Some(id) = decode_path_id(id) else {
                    return json_response(400, json!({"ok": false, "error": "请求路径无效"}));
                };
                let changed = match method {
                    "PUT" => store.join_drive(profile, vehicle, &id, now_ms()),
                    "DELETE" => store
                        .split_drive(profile, vehicle, &id, now_ms())
                        .map(|found| found.then_some(id)),
                    _ => {
                        return json_response(
                            405,
                            json!({"ok": false, "error": "method_not_allowed"}),
                        )
                    }
                };
                return match changed {
                    Ok(Some(id)) => json_response(200, json!({"ok": true, "id": id})),
                    Ok(None) => not_found(),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if let Some(id) = rest.strip_suffix("/label").filter(|id| !id.contains('/')) {
                if method != "PUT" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let (Some(id), Some(map)) = (decode_path_id(id), json_object(&request.body)) else {
                    return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                };
                let text = |key: &str| map.get(key).and_then(Value::as_str);
                let saved = store.save_drive_label(
                    profile,
                    vehicle,
                    &id,
                    text("category"),
                    text("note"),
                    now_ms(),
                );
                return match saved {
                    Ok(true) => json_response(200, json!({"ok": true, "id": id})),
                    Ok(false) => not_found(),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if !rest.contains('/') {
                if method != "GET" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let Some(id) = decode_path_id(rest) else {
                    return json_response(400, json!({"ok": false, "error": "请求路径无效"}));
                };
                if id.starts_with("nio-") {
                    return match store.earlier_positions(profile, vehicle, &id) {
                        Ok(Some(positions)) => {
                            json_response(200, json!({"ok": true, "positions": positions}))
                        }
                        Ok(None) => not_found(),
                        Err(err) => {
                            json_response(500, json!({"ok": false, "error": err.to_string()}))
                        }
                    };
                }
                return match store.get_drive_detail(profile, vehicle, &id) {
                    Ok(Some(detail)) => {
                        let (from, to) = (detail.drive.start_at, detail.drive.end_at);
                        let measured = store.trip_of_drive(profile, vehicle, from, to);
                        let track = store.track_of_drive(profile, vehicle, &detail.drive);
                        json_response(
                            200,
                            json!({
                                "ok": true, "drive": detail.drive, "positions": detail.positions,
                                "measured": measured.unwrap_or_default(),
                                "track": track.unwrap_or_default(),
                            }),
                        )
                    }
                    Ok(None) => not_found(),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
        }
        if path == "/api/vehicle-states" && method == "GET" {
            let states = store.vehicle_state_details(profile, vehicle);
            let earlier = query_get(&query_pairs(&request.query), "earlier") == Some("1");
            let states = states.and_then(|mut states| {
                if earlier {
                    let until = states
                        .first()
                        .map_or(i64::MAX, |first| first.state.start_at);
                    let mut all = store.earlier_parked(profile, vehicle, until)?;
                    all.append(&mut states);
                    states = all;
                }
                if let Some(last) = states.last_mut() {
                    last.state.end_at = last.state.end_at.or(until);
                }
                Ok(states)
            });
            return match states {
                Ok(states) => json_response(200, json!({"ok": true, "states": states})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/software-updates" {
            match method {
                "GET" => {}
                "PUT" => {
                    let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                    let version = input["version"].as_str().unwrap_or("");
                    let Ok(note) = serde_json::from_value(input["note"].clone()) else {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    };
                    let saved = store.save_release_note(profile, vehicle, version, note, now_ms());
                    if let Err(err) = saved {
                        return json_response(400, json!({"ok": false, "error": err.to_string()}));
                    }
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            }
            return match store.software_history(profile, vehicle) {
                Ok(mut history) => {
                    for entry in &mut history.updates {
                        entry.update.end_at = entry.update.end_at.or(until);
                    }
                    json_response(
                        200,
                        json!({
                            "ok": true, "coming": history.coming,
                            "updates": history.updates, "earlier": history.earlier,
                        }),
                    )
                }
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/battery" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            // A swap that is not among the records yet would mix two batteries.
            let history = store
                .ensure_energy_backfilled(profile, vehicle, now_ms())
                .and_then(|()| store.battery_history(profile, vehicle));
            return match history {
                Ok(battery) => json_response(200, json!({"ok": true, "battery": battery})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/trip-energy" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.trip_energies(profile, vehicle, today) {
                Ok(energy) => json_response(200, json!({"ok": true, "energy": energy})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/earlier-drives" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.labelled_earlier_drives(profile, vehicle) {
                Ok(drives) => json_response(200, json!({"ok": true, "drives": drives})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/places" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.place_history(profile, vehicle, today) {
                Ok(history) => json_response(200, json!({"ok": true, "history": history})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/temperatures" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.temperature_history(profile, vehicle, today) {
                Ok(history) => json_response(200, json!({"ok": true, "temperatures": history})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/tyres" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.tyre_history(profile, vehicle, today) {
                Ok(history) => json_response(200, json!({"ok": true, "tyres": history})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/camping" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.camping_records(profile, vehicle) {
                Ok(mut records) => {
                    // Nothing goes on in a car that has left the account.
                    if let Some(last) = records.first_mut() {
                        last.end_at = last.end_at.or(until);
                    }
                    json_response(200, json!({"ok": true, "records": records}))
                }
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/tracks" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.track_map(profile, vehicle) {
                Ok(map) => json_response(200, json!({"ok": true, "map": map})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/swap-archive" {
            if method == "GET" && all_vehicles(&request.query) {
                let scope = request.scope.clone().unwrap_or_default();
                let read = |owner: &str, id: &str, _| {
                    let swaps = store.swap_costs(owner, id);
                    swaps.map(|swaps| json!(swaps))
                };
                let cars = every_car(&store, profile, vehicle, &scope, "swaps", read);
                // It may have found a car that can be changed right away.
                *self.companions.lock().unwrap() = None;
                return match cars {
                    Ok(vehicles) => json_response(200, json!({"ok": true, "vehicles": vehicles})),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            let now = now_ms();
            let archive = match method {
                "GET" => store
                    .ensure_energy_backfilled(profile, vehicle, now)
                    .and_then(|()| store.swap_archive(profile, vehicle)),
                "PUT" => {
                    let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                    let malformed =
                        || json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                    let point = match (&input["lat"], &input["lng"]) {
                        (Value::Null, Value::Null) => None,
                        (lat, lng) => match (lat.as_f64(), lng.as_f64()) {
                            (Some(lat), Some(lng)) => Some((lat, lng)),
                            _ => return malformed(),
                        },
                    };
                    let station = input["station"].as_str().unwrap_or("");
                    let saved = store.mark_station(profile, vehicle, station, point, now);
                    if let Err(err) = saved {
                        return json_response(400, json!({"ok": false, "error": err.to_string()}));
                    }
                    store.swap_archive(profile, vehicle)
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            let answer = archive.and_then(|archive| {
                let mut archive = json!(archive);
                if until.is_none() {
                    archive["perk"] = json!(store.swap_perk(profile, vehicle, now)?);
                }
                Ok(archive)
            });
            return match answer {
                Ok(archive) => json_response(200, json!({"ok": true, "archive": archive})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/journeys" {
            let saved = match method {
                "GET" => store.journeys(profile, vehicle),
                "PUT" => {
                    let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                    let Ok(journeys) = serde_json::from_value(input["journeys"].clone()) else {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    };
                    store.save_journeys(profile, vehicle, journeys, now_ms())
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            return match saved {
                Ok(journeys) => json_response(200, json!({"ok": true, "journeys": journeys})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/parking-spot" {
            let result = match method {
                "GET" => store.parking_spot(profile, vehicle),
                "DELETE" => store
                    .write_document(profile, vehicle, "parking_spot", None, now_ms())
                    .map(|()| None),
                "PUT" => {
                    let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                    let saved = store.save_parking_spot(
                        profile,
                        vehicle,
                        input["spot"].as_str().unwrap_or(""),
                        input["photo"].as_str(),
                        now_ms(),
                    );
                    match saved {
                        Ok(spot) => Ok(Some(spot)),
                        Err(err) => {
                            return json_response(
                                400,
                                json!({"ok": false, "error": err.to_string()}),
                            )
                        }
                    }
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            return match result {
                Ok(spot) => json_response(200, json!({"ok": true, "spot": spot})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/maintenance" {
            let records = match method {
                "GET" => store.maintenance(profile, vehicle),
                "PUT" => {
                    let input: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                    let cost = &input["cost"];
                    if !cost.is_null() && !cost.is_number() {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    }
                    let order_no = input["orderNo"].as_str().unwrap_or("");
                    store.save_maintenance_cost(profile, vehicle, order_no, cost.as_f64(), now_ms())
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            return match records {
                Ok(records) => json_response(200, json!({"ok": true, "records": records})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/dispatch" {
            let settings = match method {
                "GET" => store.dispatch_settings(),
                "PUT" => {
                    let Ok(settings) = serde_json::from_slice(&request.body) else {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    };
                    store.save_dispatch_settings(settings, now_ms())
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            let settings = match settings {
                Ok(settings) => settings,
                Err(err) => {
                    return json_response(400, json!({"ok": false, "error": err.to_string()}))
                }
            };
            let cars = request.scope.as_ref().map(|scope| scope.all_cars());
            let cars = cars.unwrap_or_default();
            let standing: nio_store::Result<Vec<_>> = cars
                .iter()
                .map(|(owner, car)| store.car_standing(owner, &car.id))
                .collect();
            return match standing {
                Ok(cars) => json_response(
                    200,
                    json!({"ok": true, "dispatch": {"settings": settings, "cars": cars}}),
                ),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/fixed-costs" {
            let costs = match method {
                "GET" => store.fixed_costs(profile, vehicle),
                "PUT" => {
                    let Ok(costs) = serde_json::from_slice(&request.body) else {
                        return json_response(
                            400,
                            json!({"ok": false, "error": "请求内容格式不正确"}),
                        );
                    };
                    store.save_fixed_costs(profile, vehicle, costs, now_ms())
                }
                _ => {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}))
                }
            };
            return match costs {
                Ok(costs) => json_response(200, json!({"ok": true, "fixedCosts": costs})),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/parking" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            return match store.parking_summary(profile, vehicle, today) {
                Ok(parking) => json_response(200, json!({"ok": true, "parking": parking})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/statistics" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            if all_vehicles(&request.query) {
                let scope = request.scope.clone().unwrap_or_default();
                let read = |owner: &str, id: &str, until| statistics_of(&store, owner, id, until);
                let cars = every_car(&store, profile, vehicle, &scope, "statistics", read);
                // It may have found a car that can be changed right away.
                *self.companions.lock().unwrap() = None;
                return match cars {
                    Ok(vehicles) => json_response(200, json!({"ok": true, "vehicles": vehicles})),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            let statistics = store
                .ensure_energy_backfilled(profile, vehicle, now_ms())
                .and_then(|_| statistics_of(&store, profile, vehicle, until));
            return match statistics {
                Ok(statistics) => json_response(200, json!({"ok": true, "statistics": statistics})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/energy-summary" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            let filters = match parse_energy_filters(&request.query) {
                Ok(filters) => filters,
                Err(error) => return json_response(400, json!({"ok": false, "error": error})),
            };
            let now = now_ms();
            if let Err(err) = store.ensure_energy_backfilled(profile, vehicle, now) {
                return json_response(500, json!({"ok": false, "error": err.to_string()}));
            }
            let query = EnergySummaryQuery {
                kind: filters.kind,
                from: filters.from,
                to: filters.to,
            };
            return match store.summarize_energy(profile, vehicle, Some(&query)) {
                Ok(summary) => json_response(200, json!({"ok": true, "summary": summary})),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/energy-sessions" {
            if method != "GET" {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            let filters = match parse_energy_filters(&request.query) {
                Ok(filters) => filters,
                Err(error) => return json_response(400, json!({"ok": false, "error": error})),
            };
            let Some((limit, offset)) = parse_paging(&request.query) else {
                return json_response(400, json!({"ok": false, "error": "分页参数无效"}));
            };
            let now = now_ms();
            if let Err(err) = store.ensure_energy_backfilled(profile, vehicle, now) {
                return json_response(500, json!({"ok": false, "error": err.to_string()}));
            }
            let query = EnergyListQuery {
                kind: filters.kind,
                from: filters.from,
                to: filters.to,
                ..Default::default()
            };
            let (first, count) = (offset as usize, limit as usize);
            let result = store.list_energy_history(profile, vehicle, &query, count, first);
            let result = result.and_then(|list| {
                let sessions = store.with_prices(profile, list.sessions)?;
                Ok((sessions, list.total))
            });
            return match result {
                Ok((sessions, total)) => json_response(
                    200,
                    json!({"ok": true, "sessions": sessions, "total": total, "limit": limit, "offset": offset}),
                ),
                Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if let Some(rest) = path.strip_prefix("/api/energy-sessions/") {
            if let Some(id_raw) = rest.strip_suffix("/cost") {
                if id_raw.contains('/') {
                    return not_found();
                }
                if method != "PUT" && method != "POST" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let Some(id) = decode_path_id(id_raw) else {
                    return json_response(400, json!({"ok": false, "error": "请求路径无效"}));
                };
                let Some(map) = json_object(&request.body) else {
                    return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                };
                let (cost, notes) = match parse_cost_body(&map) {
                    Ok(parsed) => parsed,
                    Err(error) => return json_response(400, json!({"ok": false, "error": error})),
                };
                let now = now_ms();
                let _ = store.ensure_energy_backfilled(profile, vehicle, now);
                return match store.override_energy_cost(profile, vehicle, &id, cost, notes, now) {
                    Ok(Some(session)) => {
                        json_response(200, json!({"ok": true, "session": session}))
                    }
                    Ok(None) => not_found(),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if !rest.contains('/') {
                if method != "GET" {
                    return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
                }
                let Some(id) = decode_path_id(rest) else {
                    return json_response(400, json!({"ok": false, "error": "请求路径无效"}));
                };
                let now = now_ms();
                let _ = store.ensure_energy_backfilled(profile, vehicle, now);
                let detail = store.get_energy_session(profile, vehicle, &id);
                let detail = detail.and_then(|detail| {
                    let Some(detail) = detail else {
                        return Ok(None);
                    };
                    let session = store.with_prices(profile, vec![detail.session])?.pop();
                    Ok(session.map(|session| (session, detail.samples)))
                });
                return match detail {
                    Ok(Some((session, samples))) => json_response(
                        200,
                        json!({"ok": true, "session": session, "samples": samples}),
                    ),
                    Ok(None) => not_found(),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
        }
        if path == "/api/geofences" {
            if method == "GET" {
                return match store.list_geofences(profile, vehicle) {
                    Ok(geofences) => {
                        json_response(200, json!({"ok": true, "geofences": geofences}))
                    }
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if method == "POST" {
                let Some(map) = json_object(&request.body) else {
                    return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                };
                let Ok(input) =
                    serde_json::from_value::<nio_store::GeofenceInput>(Value::Object(map))
                else {
                    return json_response(400, json!({"ok": false, "error": "地理围栏参数无效"}));
                };
                if input.name.is_none()
                    || input.lat.is_none()
                    || input.lng.is_none()
                    || input.radius_m.is_none()
                {
                    return json_response(400, json!({"ok": false, "error": "地理围栏参数无效"}));
                }
                let now = now_ms();
                let id = format!("geo-{}", nio_auth::random_uuid());
                return match store.create_geofence(profile, vehicle, &input, &id, now) {
                    Ok(geofence) => json_response(201, json!({"ok": true, "geofence": geofence})),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
        }
        if let Some(rest) = path.strip_prefix("/api/geofences/") {
            if rest.contains('/') {
                return not_found();
            }
            if !matches!(method, "PUT" | "POST" | "DELETE") {
                return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
            }
            let Some(id) = decode_path_id(rest) else {
                return json_response(400, json!({"ok": false, "error": "请求路径无效"}));
            };
            if method == "DELETE" {
                return match store.delete_geofence(profile, vehicle, &id, now_ms()) {
                    Ok(true) => json_response(200, json!({"ok": true, "id": id})),
                    Ok(false) => not_found(),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            let Some(mut patch) = json_object(&request.body) else {
                return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
            };
            patch.retain(|key, _| GEOFENCE_FIELDS.contains(&key.as_str()));
            // Only notes and the parking rule can be cleared; the other fields always need a value.
            let clearable = |key: &str| matches!(key, "notes" | "parking");
            if patch.is_empty() || patch.iter().any(|(k, v)| v.is_null() && !clearable(k)) {
                return json_response(400, json!({"ok": false, "error": "地理围栏参数无效"}));
            }
            return match store.update_geofence(profile, vehicle, &id, &patch, now_ms()) {
                Ok(Some(geofence)) => json_response(200, json!({"ok": true, "geofence": geofence})),
                Ok(None) => not_found(),
                Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
            };
        }
        if path == "/api/car-settings" {
            if method == "GET" {
                let measured = store
                    .measured_capacity(profile, vehicle)
                    .unwrap_or_default();
                let measured = measured.last().map(|(_, kwh)| kwh);
                return match store.read_car_settings(profile, vehicle) {
                    Ok(settings) => json_response(
                        200,
                        json!({"ok": true, "settings": settings, "measuredKwh": measured}),
                    ),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if method == "PUT" || method == "POST" {
                let Some(map) = json_object(&request.body) else {
                    return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                };
                let patch = parse_car_patch(&map);
                return match store.save_car_settings(profile, vehicle, &patch, now_ms()) {
                    Ok(settings) => json_response(200, json!({"ok": true, "settings": settings})),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
        }
        if path == "/api/global-settings" {
            if method == "GET" {
                return match store.read_global_settings() {
                    Ok(settings) => json_response(200, json!({"ok": true, "settings": settings})),
                    Err(err) => json_response(500, json!({"ok": false, "error": err.to_string()})),
                };
            }
            if method == "PUT" || method == "POST" {
                let Some(map) = json_object(&request.body) else {
                    return json_response(400, json!({"ok": false, "error": "请求内容格式不正确"}));
                };
                let patch = parse_global_patch(&map);
                return match store.save_global_settings(&patch, now_ms()) {
                    Ok(settings) => json_response(200, json!({"ok": true, "settings": settings})),
                    Err(err) => json_response(400, json!({"ok": false, "error": err.to_string()})),
                };
            }
            return json_response(405, json!({"ok": false, "error": "method_not_allowed"}));
        }
        not_found()
    }
}

impl WorkspaceHandler for StoreWorkspace {
    fn has_records(&self) -> bool {
        let found = self.store.lock().unwrap().has_records();
        // What cannot be read may well be something.
        found.unwrap_or(true)
    }

    fn companions(&self, profiles: &[String], current: &BTreeSet<String>) -> Vec<Companion> {
        let now = now_ms();
        let fresh = |known: &Known| {
            let age = now - known.at;
            known.profiles == profiles
                && known.current == *current
                && (0..COMPANIONS_KEPT_MS).contains(&age)
        };
        if let Some(known) = self.companions.lock().unwrap().as_ref() {
            if fresh(known) {
                return known.cars.clone();
            }
        }
        // Always the store first, as when a name is saved: the other way round both could wait.
        let store = self.store.lock().unwrap();
        let cars = profiles.iter().map(|profile| {
            let profile = nio_core::canonical_profile(Some(profile.as_str()));
            store.companions(profile, current)
        });
        let cars = match cars.collect::<nio_store::Result<Vec<_>>>() {
            Ok(cars) => cars.concat(),
            Err(err) => {
                eprintln!("[nio-api] 老伙伴读取失败: {err}");
                return Vec::new();
            }
        };
        *self.companions.lock().unwrap() = Some(Known {
            profiles: profiles.to_vec(),
            current: current.clone(),
            at: now,
            cars: cars.clone(),
        });
        cars
    }

    fn earlier_accounts(
        &self,
        listed: &[(String, String)],
        current: &BTreeSet<String>,
    ) -> Result<Vec<EarlierAccount>, String> {
        let found = self.store.lock().unwrap().earlier_accounts(listed, current);
        let mut found = found.map_err(|err| err.to_string())?;
        found.retain(|account| nio_auth::is_account_profile(&account.profile));
        Ok(found)
    }

    fn delete_account(&self, account: &EarlierAccount) -> Result<(), String> {
        let store = self.store.lock().unwrap();
        let deleted = store.delete_account(account);
        *self.companions.lock().unwrap() = None;
        deleted.map_err(|err| format!("记录没有删除完，请重试：{err}"))
    }

    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        if request.path == EXPORT_ROUTE {
            return self.export(request);
        }
        let response = self.serve_sync(request);
        Box::pin(async move { response })
    }

    /// On a connection of its own as well.
    fn answer(&self, asked: mcp::Asked) -> Pin<Box<dyn Future<Output = mcp::Answered> + Send>> {
        let (profile, vehicle) = self.owner_in(asked.scope.as_ref());
        let (profile, vehicle) = (profile.to_string(), vehicle.to_string());
        let store = self.store.lock().unwrap().another();
        let work = move || {
            mcp::answer(&asked, || {
                let store = store?;
                let cars = asked.scope.as_ref();
                let cars =
                    cars.map(|scope| named_cars(&store, &profile, &vehicle, scope, asked.tongue));
                let cars = cars.transpose()?.unwrap_or_default();
                Ok((store, cars))
            })
        };
        Box::pin(async move {
            let done = tokio::task::spawn_blocking(work).await;
            done.unwrap_or((500, None))
        })
    }
}
