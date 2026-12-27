//! Finds where the swap stations of the orders stand, on NIO's public charging map
//! (<https://chargermap.nio.com>). Only the name of the station is sent, never the login.

use nio_fetch::{map_coords_from_gcj02, HttpRequest, Transport};
use nio_store::swap_archive::station_key;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

/// What the page itself requests; the gateway refuses it without these parameters.
const SEARCH_URL: &str = "https://gateway-front-external.nio.com/moat/2001256/pe/powermap/h5/charge-map/v2/around/keywords/search?types=&app_ver=5.2.0&channel=official&client=pc&brand=nio&hash_type=sha256";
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
    let headers = [
        ("Content-Type", "application/json"),
        (
            "User-Agent",
            "NIO-Mate (+https://github.com/icekale/nio-mate)",
        ),
    ];
    let response = transport
        .send(HttpRequest {
            url: Url::parse(SEARCH_URL).map_err(|err| err.to_string())?,
            method: "POST".to_string(),
            headers: BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into()))),
            body: Some(json!({"city": "全国", "keywords": name, "types": ""}).to_string()),
        })
        .await?;
    let body = response.json().ok_or("not JSON")?;
    if response.status != 200 || body["result_code"] != "success" {
        return Err("refused".to_string());
    }
    Ok(station_point(&body, name))
}

/// WGS-84. Only the station of this very name counts, and only when there is a single one: a
/// missing dot can be marked by hand, a wrong one goes unnoticed.
fn station_point(body: &Value, name: &str) -> Option<(f64, f64)> {
    let key = station_key(name);
    let groups = body["data"]["search_results"].as_object()?;
    let mut places: Vec<&str> = groups
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter(|item| item["point_sub_type"] == "PowerSwap")
        .filter(|item| item["name"].as_str().is_some_and(|n| station_key(n) == key))
        .filter_map(|item| item["location"].as_str())
        .collect();
    places.sort_unstable();
    places.dedup();
    let [place] = places[..] else {
        return None;
    };
    let (lng, lat) = place.split_once(',')?;
    Some(map_coords_from_gcj02(
        lat.trim().parse().ok()?,
        lng.trim().parse().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
