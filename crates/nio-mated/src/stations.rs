//! Finds where the swap stations of the orders stand, on NIO's public charging map
//! (<https://chargermap.nio.com>). Only the name of the station is sent there, never the login.
//! What batteries a station holds right now is read with the login, when the owner looks.

use crate::fetch::NoRenewer;
use nio_auth::{SavedLogin, SessionMachine};
use nio_fetch::{map_coords_from_gcj02, HttpRequest, SessionClient, Transport};
use nio_store::swap_archive::station_key;
use nio_store::Store;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use url::Url;

/// What the page itself requests; the gateway refuses it without these parameters.
const SEARCH_URL: &str = "https://gateway-front-external.nio.com/moat/2001256/pe/powermap/h5/charge-map/v2/around/keywords/search?types=&app_ver=5.2.0&channel=official&client=pc&brand=nio&hash_type=sha256";
const DETAIL_URL: &str = "https://gateway-front-external.nio.com/moat/2001256/pe/powermap/h5/charge-map/v2/power-swap/detail?app_ver=5.2.0&channel=official&client=pc&brand=nio&hash_type=sha256";
const MAX_PER_ROUND: usize = 40;
const PAUSE: Duration = Duration::from_secs(1);

/// Asks for the stations that have no place yet, of any car, one per second. Stops at the first
/// failure; the rest is tried again the next time.
pub(crate) async fn locate_stations(
    transport: &impl Transport,
    store: &Store,
    profile: &str,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) {
    let mut asked = 0;
    for car in cars {
        let Ok(profile) = &store.keeper(profile, car) else {
            continue;
        };
        for name in store
            .unlocated_stations(profile, car, now)
            .unwrap_or_default()
        {
            if asked > 0 {
                tokio::time::sleep(PAUSE).await;
            }
            if asked == MAX_PER_ROUND || cancel.load(Ordering::Relaxed) {
                return;
            }
            asked += 1;
            let Ok(point) = search(transport, &name).await else {
                return;
            };
            let _ = store.save_station_lookup(profile, car, &name, point, now);
        }
    }
}

async fn search(transport: &impl Transport, name: &str) -> Result<Option<(f64, f64)>, String> {
    Ok(station_point(&search_map(transport, name).await?, name))
}

async fn search_map(transport: &impl Transport, name: &str) -> Result<Value, String> {
    let body = json!({"city": "全国", "keywords": name, "types": ""}).to_string();
    let url = Url::parse(SEARCH_URL).map_err(|err| err.to_string())?;
    ask_map(transport, url, Some(body)).await
}

pub(crate) async fn ask_map(
    transport: &impl Transport,
    url: Url,
    body: Option<String>,
) -> Result<Value, String> {
    let headers = [
        ("Content-Type", "application/json"),
        (
            "User-Agent",
            "NIO-Mate (+https://github.com/icekale/nio-mate)",
        ),
    ];
    let response = transport
        .send(HttpRequest {
            url,
            method: if body.is_some() { "POST" } else { "GET" }.to_string(),
            headers: BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into()))),
            body,
        })
        .await?;
    let body = response.json().ok_or("not JSON")?;
    if response.status != 200 || body["result_code"] != "success" {
        return Err(body["result_code"]
            .as_str()
            .unwrap_or("refused")
            .to_string());
    }
    Ok(body)
}

/// WGS-84.
fn station_point(body: &Value, name: &str) -> Option<(f64, f64)> {
    let (lng, lat) = find_station(body, name)?["location"]
        .as_str()?
        .split_once(',')?;
    Some(map_coords_from_gcj02(
        lat.trim().parse().ok()?,
        lng.trim().parse().ok()?,
    ))
}

/// Only the station of this very name counts, and only when there is a single one: a missing dot
/// can be marked by hand, a wrong one goes unnoticed.
fn find_station<'a>(body: &'a Value, name: &str) -> Option<&'a Value> {
    let key = station_key(name);
    let groups = body["data"]["search_results"].as_object()?;
    let found: Vec<&Value> = groups
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter(|item| item["point_sub_type"] == "PowerSwap")
        .filter(|item| item["name"].as_str().is_some_and(|n| station_key(n) == key))
        .filter(|item| item["location"].is_string())
        .collect();
    let first = *found.first()?;
    let single = found
        .iter()
        .all(|item| item["location"] == first["location"]);
    single.then_some(first)
}

/// The number NIO's app knows the station by. The search only gives a passing one, which the page
/// of the station exchanges for it.
async fn station_number(transport: &impl Transport, name: &str) -> Result<Option<String>, String> {
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let key = station_key(name);
    if let Some(number) = KNOWN.lock().unwrap().get(&key) {
        return Ok(Some(number.clone()));
    }
    let found = search_map(transport, name).await?;
    let Some(passing) = find_station(&found, name).and_then(|item| item["id"].as_str()) else {
        return Ok(None);
    };
    let mut url = Url::parse(DETAIL_URL).map_err(|err| err.to_string())?;
    url.query_pairs_mut().append_pair("swap_id", passing);
    let detail = ask_map(transport, url, None).await?;
    let number = detail["data"]["id"].as_str().map(str::to_string);
    if let Some(number) = &number {
        KNOWN.lock().unwrap().insert(key, number.clone());
    }
    Ok(number)
}

/// The batteries of one kind.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct BatteryKind {
    /// NIO's words, such as `长续航级` and `400V 100kWh`.
    name: String,
    size: String,
    /// Whether the car that was asked for can use them.
    fits: bool,
    ready: i64,
    total: i64,
    /// While none is ready: how long the first one still charges, such as `约33分钟`.
    next: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct StationLive {
    at: i64,
    /// Only the batteries that fit the car.
    ready: i64,
    total: i64,
    /// Cars in the queue, and those on their way with the station as their destination.
    waiting: i64,
    coming: i64,
    /// Those that fit the car first.
    kinds: Vec<BatteryKind>,
    /// How many batteries are of a kind that is not known.
    unnamed: i64,
}

const FAILED: &str = "暂时读不到这座站的电池，请稍后再试";

/// What one station holds for one car right now. The message of an error is shown to the owner.
pub(crate) async fn station_live(
    transport: &impl Transport,
    login: SavedLogin,
    vehicle_id: &str,
    name: &str,
    now: i64,
) -> Result<StationLive, String> {
    let number = station_number(transport, name).await.map_err(|_| FAILED)?;
    let number = number.ok_or("蔚来充电地图上没有找到这座站")?;
    numbered_station_live(transport, login, vehicle_id, &number, now).await
}

/// Such as `PS-NIO-3e2a8c1b-0f9d4e77`.
pub(crate) fn is_swap_number(number: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    number.starts_with("PS-") && number.len() <= 64 && number.bytes().all(plain)
}

/// The same for a station whose number is known already.
pub(crate) async fn numbered_station_live(
    transport: &impl Transport,
    login: SavedLogin,
    vehicle_id: &str,
    number: &str,
    now: i64,
) -> Result<StationLive, String> {
    let mut machine = SessionMachine::new();
    machine.restore(Some(login), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let url = nio_fetch::station_batteries_url(number, vehicle_id).map_err(|_| FAILED)?;
    let headers = BTreeMap::new();
    let (_, body) = client
        .fetch(url.as_str(), "GET", &headers, None, &mut NoRenewer)
        .await
        .map_err(|_| FAILED)?;
    let body = body.filter(|body| body["result_code"] == "success");
    Ok(body
        .and_then(|body| read_live(&body["data"], now))
        .ok_or(FAILED)?)
}

fn read_live(data: &Value, now: i64) -> Option<StationLive> {
    // Some counts are numbers, others are text.
    let count = |key: &str| {
        let value = &data[key];
        value.as_i64().or_else(|| value.as_str()?.parse().ok())
    };
    let tabs = data["battery_cap_level_sort_list"].as_array();
    let tabs = || tabs.into_iter().flatten();
    let mut kinds: Vec<_> = tabs().filter_map(battery_kind).collect();
    let mut unnamed = 0;
    for (count, batteries) in tabs().filter_map(other_batteries) {
        let others = other_kinds(batteries);
        let known: i64 = others.iter().map(|kind| kind.total).sum();
        unnamed += (count - known).max(0);
        kinds.extend(others);
    }
    Some(StationLive {
        at: now,
        ready: count("battery_valid_count")?,
        total: count("battery_count")?,
        waiting: count("wait_in_line").unwrap_or(0),
        coming: count("nav_count").unwrap_or(0),
        kinds,
        unnamed,
    })
}

/// What the numbers in `battery_cap_series` stand for. 0, 2, 3 and 8 were seen in real answers next
/// to these words. The others follow the table for `batteryPackageType` in the trade-in page of
/// NIO's app, which agrees on those four. For 6 and 9 an owner compared the counts with the app; 1,
/// 4, 5 and 7 are not confirmed yet.
const SERIES: [(&[i64], &str, &str); 9] = [
    (&[0, 3], "标准续航级", "70/75kWh"),
    (&[2], "长续航级", "400V 100kWh"),
    (&[8], "长续航级", "900V 102kWh"),
    (&[4], "超长续航级", "150kWh"),
    (&[6], "乐道标准续航级", "60kWh"),
    (&[9], "乐道长续航级", "85kWh"),
    (&[1], "", "84kWh"),
    (&[5], "", "50kWh"),
    (&[7], "", "42kWh"),
];

/// The tab of the batteries for other cars, such as `其他 (12)`: how many, and each of them.
fn other_batteries(tab: &Value) -> Option<(i64, &[Value])> {
    let (_, count) = tab["battery_tab_name"].as_str()?.rsplit_once('(')?;
    let count = count.trim_end_matches(')').trim().parse().ok()?;
    let batteries = tab["battery_list"].as_array();
    Some((count, batteries.map_or(&[], Vec::as_slice)))
}

/// NIO leaves the words out for these (`其他电池`), but still tells the number of the kind. Should
/// it name the size after all, that counts.
fn other_kinds(batteries: &[Value]) -> Vec<BatteryKind> {
    let kind = |(series, name, size): &(&[i64], &str, &str)| {
        let of_kind = batteries.iter().filter(|battery| {
            let written = battery["lower_case_desc"].as_str().unwrap_or("");
            match written.trim_matches(['(', ')']) {
                "" => battery["battery_cap_series"]
                    .as_i64()
                    .is_some_and(|number| series.contains(&number)),
                written => written == *size,
            }
        });
        // 4 is a charged one: all that NIO calls `可用` have it.
        let ready =
            |battery: &&Value| battery["status"] == 4 && battery["battery_occupied"] != true;
        BatteryKind {
            name: name.to_string(),
            size: size.to_string(),
            fits: false,
            ready: of_kind.clone().filter(ready).count() as i64,
            total: of_kind.count() as i64,
            next: None,
        }
    };
    let kinds = SERIES.iter().map(kind);
    kinds.filter(|kind| kind.total > 0).collect()
}

/// `None` for the batteries of other cars, whose tab reads `其他 (12)` instead of `长续 (2/3)`.
fn battery_kind(kind: &Value) -> Option<BatteryKind> {
    let (_, counts) = kind["battery_tab_name"].as_str()?.rsplit_once('(')?;
    let (ready, total) = counts.trim_end_matches(')').split_once('/')?;
    let ready = ready.trim().parse().ok()?;
    let batteries = kind["battery_list"].as_array();
    let batteries = || batteries.into_iter().flatten();
    let size = batteries().find_map(|battery| battery["lower_case_desc"].as_str());
    let next = batteries()
        .filter_map(|battery| {
            let minutes = battery["charging_time_desc"]
                .as_str()?
                .parse::<i64>()
                .ok()?;
            Some((minutes, battery["charging_time_desc_detail"].as_str()?))
        })
        .min();
    Some(BatteryKind {
        name: kind["battery_cap_level_desc"].as_str()?.to_string(),
        size: size.unwrap_or("").trim_matches(['(', ')']).to_string(),
        fits: true,
        ready,
        total: total.trim().parse().ok()?,
        next: next
            .filter(|_| ready == 0)
            .map(|(_, text)| text.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn only_the_station_of_the_order_is_placed() {
        let station = |name: &str, location: &str| json!({"name": name, "location": location, "point_sub_type": "PowerSwap"});
        let body = json!({"data": {"search_results": {
            "poi": [{"name": "东山服务区", "location": "120.000,30.000", "point_sub_type": "poi_guild"}],
            "recharge|ps": [
                station("上海方向G1示例高速东山服务区 蔚来换电站", "120.048,30.560"),
                station("【限高】北京方向G1示例高速东山服务区 蔚来换电站", "120.046,30.561"),
                station("万达广场 蔚来换电站", "120.100,30.100"),
                station("万达广场 蔚来换电站", "121.100,31.100"),
            ],
            // The same stations are listed once more here.
            "recharge": [station("【限高】北京方向G1示例高速东山服务区 蔚来换电站", "120.046,30.561")],
        }}});
        let (lat, lng) = station_point(&body, "G1示例高速东山服务区北京方向").unwrap();
        let (gcj_lat, gcj_lng) = nio_fetch::map_coords_to_gcj02(lat, lng);
        assert!((gcj_lat - 30.561).abs() < 1e-5 && (gcj_lng - 120.046).abs() < 1e-5);
        assert_eq!(station_point(&body, "东山服务区"), None, "a similar name");
        assert_eq!(station_point(&body, "万达广场"), None, "two of that name");
    }

    /// Answers like NIO and notes which requests carried the login.
    struct Nio(Mutex<Vec<(String, bool)>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<nio_fetch::HttpResponse, String> {
            let path = request.url.path().to_string();
            let asked = |key: &str| {
                let mut pairs = request.url.query_pairs();
                pairs
                    .find(|(k, _)| k == key)
                    .map(|(_, value)| value.into_owned())
            };
            let data = if path.ends_with("/keywords/search") {
                json!({"search_results": {"recharge|ps": [{"id": "cGFzc2luZw==", "name": "示例路 蔚来换电站",
                    "location": "120.048,30.560", "point_sub_type": "PowerSwap"}]}})
            } else if path.ends_with("/power-swap/detail") {
                assert_eq!(asked("swap_id").as_deref(), Some("cGFzc2luZw=="));
                json!({"id": "PS-NIO-1"})
            } else {
                assert_eq!(asked("swap_id").as_deref(), Some("PS-NIO-1"));
                assert_eq!(asked("vehicle_id").as_deref(), Some("vehicle-1"));
                let battery = |minutes: &str, detail: &str, size: &str| {
                    json!({"charging_time_desc": minutes,
                    "charging_time_desc_detail": detail, "lower_case_desc": size})
                };
                let other = |series: i64, status: i64, taken: bool| {
                    json!({"battery_cap_level": 999, "battery_cap_series": series, "lower_case_desc": "",
                    "battery_cap_series_desc": "其他电池", "status": status, "battery_occupied": taken})
                };
                json!({"battery_count": "4", "battery_valid_count": "2", "nav_count": 1, "wait_in_line": 3,
                "battery_cap_level_sort_list": [
                    {"battery_tab_name": "长续 (0/2)", "battery_cap_level_desc": "长续航级", "battery_list": [
                        battery("60", ">60分钟", "(400V 100kWh)"), battery("33", "约33分钟", "(400V 100kWh)")]},
                    {"battery_tab_name": "标续 (2/2)", "battery_cap_level_desc": "标准续航级", "battery_list": [
                        battery("可用", "可用", "(70/75kWh)")]},
                    {"battery_tab_name": "其他 (8)", "battery_list": [
                        other(9, 4, false), other(6, 4, false), other(6, 1, false), other(8, 4, true),
                        other(3, 4, false), other(0, 4, false), other(77, 4, false)]},
                ]})
            };
            let login = request.headers.contains_key("Authorization");
            self.0.lock().unwrap().push((path, login));
            let body = json!({"result_code": "success", "data": data});
            Ok(nio_fetch::HttpResponse {
                status: 200,
                body: serde_json::to_vec(&body).unwrap(),
            })
        }
    }

    #[tokio::test]
    async fn a_station_tells_its_batteries_and_only_that_question_carries_the_login() {
        let vectors = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/session/vectors.json"
        );
        let vectors: Value = serde_json::from_slice(&std::fs::read(vectors).unwrap()).unwrap();
        let login = &vectors["shapes"]["savedAccount"]["login"];
        let mut login: SavedLogin = serde_json::from_value(login.clone()).unwrap();
        login.expires_at = None;
        let nio = Nio(Mutex::default());
        let live = station_live(&nio, login.clone(), "vehicle-1", "示例路", 7)
            .await
            .unwrap();
        assert_eq!(
            (live.ready, live.total, live.waiting, live.coming),
            (2, 4, 3, 1)
        );
        let kinds: Vec<_> = live
            .kinds
            .iter()
            .filter(|kind| kind.fits)
            .map(|kind| (kind.size.as_str(), kind.ready, kind.next.as_deref()))
            .collect();
        assert_eq!(
            kinds,
            [("400V 100kWh", 0, Some("约33分钟")), ("70/75kWh", 2, None)]
        );
        let others: Vec<_> = live
            .kinds
            .iter()
            .filter(|kind| !kind.fits)
            .map(|kind| {
                (
                    kind.name.as_str(),
                    kind.size.as_str(),
                    kind.ready,
                    kind.total,
                )
            })
            .collect();
        assert_eq!(
            others,
            [
                ("标准续航级", "70/75kWh", 2, 2),
                ("长续航级", "900V 102kWh", 0, 1),
                ("乐道标准续航级", "60kWh", 1, 2),
                ("乐道长续航级", "85kWh", 1, 1),
            ]
        );
        assert_eq!(
            live.unnamed, 2,
            "an unknown number, and one that is not listed"
        );
        // The number of the station is only looked up once.
        station_live(&nio, login, "vehicle-1", "示例路", 8)
            .await
            .unwrap();
        let with_login: Vec<bool> = nio
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|(_, login)| *login)
            .collect();
        assert_eq!(with_login, [false, false, true, true]);
    }

    /// Notes the host and query of the battery question.
    struct Gateway(Mutex<Vec<String>>);

    impl Transport for Gateway {
        async fn send(&self, request: HttpRequest) -> Result<nio_fetch::HttpResponse, String> {
            let path = request.url.path().to_string();
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let data = if path.ends_with("/keywords/search") {
                json!({"search_results": {"recharge|ps": [{"id": "cGFzc2luZw==", "name": "示例二路 蔚来换电站",
                    "location": "120.048,30.560", "point_sub_type": "PowerSwap"}]}})
            } else if path.ends_with("/power-swap/detail") {
                json!({"id": "PS-NIO-1"})
            } else {
                self.0.lock().unwrap().push(format!(
                    "{} {} {} {} {}",
                    request.url.host_str().unwrap_or(""),
                    query.get("app_id").map_or("", String::as_str),
                    query.get("origin_app_id").map_or("", String::as_str),
                    query.get("token_app_id").map_or("", String::as_str),
                    query.contains_key("sign"),
                ));
                json!({"battery_count": "2", "battery_valid_count": "1"})
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(nio_fetch::HttpResponse {
                status: 200,
                body: serde_json::to_vec(&body).unwrap(),
            })
        }
    }

    #[tokio::test]
    async fn onvo_and_firefly_ask_nio_gateway_with_their_own_signatures() {
        let vectors = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/session/vectors.json"
        );
        let vectors: Value = serde_json::from_slice(&std::fs::read(vectors).unwrap()).unwrap();
        let mut login: SavedLogin =
            serde_json::from_value(vectors["shapes"]["savedAccount"]["login"].clone()).unwrap();
        login.expires_at = None;
        for (brand, asked) in [
            (
                nio_auth::Brand::Onvo,
                "app.nio.com 101549 1100173 1100173 true",
            ),
            (
                nio_auth::Brand::Firefly,
                "app.nio.com 101987 1100512 1100512 true",
            ),
        ] {
            login.brand = brand;
            let gateway = Gateway(Mutex::default());
            let live = station_live(&gateway, login.clone(), "vehicle-1", "示例二路", 7)
                .await
                .unwrap();
            assert_eq!((live.ready, live.total), (1, 2));
            assert_eq!(*gateway.0.lock().unwrap(), [asked]);
        }
    }
}
