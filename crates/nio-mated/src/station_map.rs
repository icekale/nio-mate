//! What NIO's public charging map (<https://chargermap.nio.com>) knows about a place the owner looks
//! at: the stations around it, and where to refill on a long trip. Asked only while the page is
//! open, and never with the login. Coordinates are GCJ-02 both ways, as on the map tiles.

use crate::stations::ask_map;
use nio_fetch::Transport;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use url::Url;

pub(crate) const PATHS: [&str; 4] = [
    "/api/station-map",
    "/api/station-map/detail",
    "/api/station-map/search",
    "/api/route-plan",
];

const MAP_URL: &str =
    "https://gateway-front-external.nio.com/moat/2001256/pe/powermap/h5/charge-map/";
/// What the page itself sends; the gateway refuses requests without it.
const CLIENT: [(&str, &str); 5] = [
    ("app_ver", "5.2.0"),
    ("channel", "official"),
    ("client", "pc"),
    ("brand", "nio"),
    ("hash_type", "sha256"),
];
const FAILED: &str = "蔚来充电地图暂时没有回答，请稍后再试";
/// Stations of other brands stand so close that NIO only lists them near by.
const OTHERS_KM: f64 = 5.0;

type Query = BTreeMap<String, String>;
/// The status and the message shown to the owner.
type Problem = (u16, &'static str);

pub(crate) async fn answer(
    transport: &impl Transport,
    path: &str,
    query: &str,
) -> Result<Value, Problem> {
    let query: Query = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    match path {
        "/api/station-map" => around(transport, &query).await,
        "/api/station-map/detail" => detail(transport, &query).await,
        "/api/station-map/search" => search(transport, &query).await,
        "/api/route-plan" => plan(transport, &query).await,
        _ => Err((404, "not_found")),
    }
}

fn map_url(path: &str, params: &[(&str, &str)]) -> Result<Url, Problem> {
    let mut url = Url::parse(&format!("{MAP_URL}{path}")).map_err(|_| (500, FAILED))?;
    url.query_pairs_mut()
        .extend_pairs(params)
        .extend_pairs(CLIENT);
    Ok(url)
}

async fn ask(
    transport: &impl Transport,
    path: &str,
    params: &[(&str, &str)],
    body: Option<Value>,
) -> Result<Value, Problem> {
    let url = map_url(path, params)?;
    let mut answer = ask_map(transport, url, body.map(|body| body.to_string()))
        .await
        .map_err(|why| match why.as_str() {
            // Seen a few times among many questions in a row; asked again later it answers.
            "client_is_denied" => (429, "蔚来充电地图这次没有接受请求，请过一会儿再试"),
            _ => (502, FAILED),
        })?;
    Ok(answer["data"].take())
}

fn number(query: &Query, key: &str, from: f64, to: f64) -> Option<f64> {
    let value: f64 = query.get(key)?.trim().parse().ok()?;
    (from..=to).contains(&value).then_some(value)
}

/// `latitude,longitude` of a place in or near China.
fn point(text: &str) -> Option<(f64, f64)> {
    let (lat, lng) = text.split_once(',')?;
    let (lat, lng): (f64, f64) = (lat.trim().parse().ok()?, lng.trim().parse().ok()?);
    ((3.0..=54.0).contains(&lat) && (73.0..=136.0).contains(&lng)).then_some((lat, lng))
}

/// NIO writes the longitude first.
fn location(value: &Value) -> Option<(f64, f64)> {
    let (lng, lat) = value.as_str()?.split_once(',')?;
    Some((lat.trim().parse().ok()?, lng.trim().parse().ok()?))
}

async fn around(transport: &impl Transport, query: &Query) -> Result<Value, Problem> {
    let place = query.get("at").and_then(|text| point(text));
    let (Some((lat, lng)), Some(km)) = (place, number(query, "km", 0.1, 100.0)) else {
        return Err((400, "请求的位置或范围不正确"));
    };
    let others = query.get("others").is_some_and(|value| value == "1") && km <= OTHERS_KM;
    let params = [
        // The level of the page's own map decides whether other brands are listed.
        ("map_level", if others { "14" } else { "10" }),
        // The answer is only this precise too, about 100 metres.
        ("latitude", &format!("{lat:.3}")),
        ("longitude", &format!("{lng:.3}")),
        ("distance", &format!("{:.0}", km * 1000.0)),
    ];
    let filter = json!({"filter_request": {"recharge|ps": null, "recharge|cs": null}});
    let data = ask(transport, "v2/around", &params, Some(filter)).await?;
    let mut stations: Vec<Value> = data["resources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(station)
        .collect();
    let km_of = |station: &Value| station["km"].as_f64().unwrap_or(f64::MAX);
    stations.sort_by(|a, b| km_of(a).total_cmp(&km_of(b)));
    Ok(json!({"stations": stations}))
}

/// `None` for the stations without a distance: NIO adds one far away to every answer.
fn station(item: &Value) -> Option<Value> {
    let (lat, lng) = location(&item["location"])?;
    let kind = match item["point_sub_type"].as_str()? {
        "PowerSwap" => "swap",
        "NioChargeStationNpc" | "NioChargeStationDest" => "nio",
        _ => "other",
    };
    let list = |key: &str| item[key].as_array().into_iter().flatten();
    let hours = || list("hints").filter_map(|hint| hint["text"].as_str());
    let bad = list("tag_list_new")
        .filter(|tag| tag["type"] == "negative")
        .find_map(|tag| tag["text"].as_str());
    // The hours, or that it is closed right now.
    let closed = bad.or_else(|| hours().find(|text| !text.starts_with("营业时间")));
    let tags: Vec<&str> = list("tag_list_new")
        .filter(|tag| tag["type"] != "negative")
        .filter_map(|tag| tag["text"].as_str())
        .collect();
    Some(json!({
        "id": item["id"].as_str()?,
        "name": item["name"].as_str()?,
        "kind": kind,
        "lat": lat,
        "lng": lng,
        "km": item["crow_flight_distance"].as_f64()? / 1000.0,
        "closed": closed,
        "hours": hours().find_map(|text| text.strip_prefix("营业时间")).map(str::trim),
        "tags": tags,
    }))
}

async fn detail(transport: &impl Transport, query: &Query) -> Result<Value, Problem> {
    let id = query.get("id").filter(|id| {
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"+/=-_".contains(&b);
        (1..=200).contains(&id.len()) && id.bytes().all(plain)
    });
    let id = id.ok_or((400, "没有指明是哪座站"))?;
    let (path, key) = match query.get("kind").map(String::as_str) {
        Some("swap") => ("v2/power-swap/detail", "swap_id"),
        _ => ("v2/charge-station/detail", "group_id"),
    };
    let data = ask(transport, path, &[(key, id)], None).await?;
    // The number NIO's app knows the station by; its batteries are read with it.
    Ok(json!({"detail": {"number": data["id"].as_str(), "address": data["address"].as_str()}}))
}

async fn search(transport: &impl Transport, query: &Query) -> Result<Value, Problem> {
    let words = query.get("q").map(|q| q.trim()).unwrap_or_default();
    if words.is_empty() || words.chars().count() > 60 {
        return Err((400, "请输入地名"));
    }
    let body = json!({"city": "全国", "keywords": words});
    let data = ask(transport, "v1/power/suggest", &[], Some(body)).await?;
    let places: Vec<Value> = data["pois"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|poi| {
            let (lat, lng) = location(&poi["location"])?;
            Some(json!({"name": poi["name"].as_str()?, "address": poi["address"].as_str(), "lat": lat, "lng": lng}))
        })
        .collect();
    Ok(json!({"places": places}))
}

async fn plan(transport: &impl Transport, query: &Query) -> Result<Value, Problem> {
    let end = |key: &str| query.get(key).and_then(|text| point(text));
    let (Some(from), Some(to)) = (end("from"), end("to")) else {
        return Err((400, "请选好起点和终点"));
    };
    // About 100 metres; NIO refuses a trip to where it starts.
    if (from.0 - to.0).abs() < 1e-3 && (from.1 - to.1).abs() < 1e-3 {
        return Err((400, "起点和终点太近，不用规划"));
    }
    let (Some(per100), Some(kwh)) = (
        number(query, "per100", 5.0, 60.0),
        number(query, "kwh", 10.0, 200.0),
    ) else {
        return Err((400, "请填写电耗（5–60）和电池容量（10–200）"));
    };
    let name = |key: &str, other: &str| {
        let name = query.get(key).map(|name| name.trim()).unwrap_or_default();
        let short: String = name.chars().take(60).collect();
        if short.is_empty() {
            other.to_string()
        } else {
            short
        }
    };
    let place = |(lat, lng): (f64, f64)| format!("{lng:.5},{lat:.5}");
    let mut body = json!({
        "orig": place(from),
        "orig_poi_name": name("fromName", "起点"),
        "dest": place(to),
        "dest_poi_name": name("toName", "终点"),
        "avg_kilo_energy": per100,
        // Anything but a whole number is refused, and only the sizes NIO sells are given swaps.
        "full_battery_cap": kwh.round() as i64,
    });
    // Decides which stations fit the car.
    let model = query.get("model").filter(|model| {
        (1..=12).contains(&model.len()) && model.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    if let Some(model) = model {
        body["model_type"] = json!(model);
    }
    let data = ask(transport, "v2/energy-plan/multi", &[], Some(body)).await?;
    let plans: Vec<Value> = data["plans"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(route)
        .collect();
    if plans.is_empty() {
        return Err((404, "没有找到能开过去的路线"));
    }
    Ok(json!({"plans": plans}))
}

fn route(plan: &Value) -> Option<Value> {
    let summary = &plan["summary"];
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let minutes = |key: &str| {
        summary[key]
            .as_f64()
            .map(|seconds| (seconds / 60.0).round())
    };
    let mut line: Vec<(f64, f64)> = plan["steps"]
        .as_array()?
        .iter()
        .filter_map(|step| step["polyline"].as_str())
        .flat_map(|part| part.split(';'))
        .filter_map(|pair| {
            let (lng, lat) = pair.split_once(',')?;
            Some((lat.parse().ok()?, lng.parse().ok()?))
        })
        .collect();
    line.dedup();
    let stops: Vec<Value> = plan["card_steps"]
        .as_array()?
        .iter()
        .filter_map(|stop| {
            let (lat, lng) = location(&stop["location"])?;
            let kind = match stop["resource_type"].as_str() {
                Some("PowerSwap") => Some("swap"),
                Some(_) => Some("charge"),
                None => None,
            };
            Some(json!({
                "id": stop["resource_id"].as_str(),
                "name": stop["title"].as_str()?,
                "kind": kind,
                "lat": lat,
                "lng": lng,
                // NIO's words, such as `到达电量：31%，加电时间：约7分钟`.
                "note": text(&stop["subtitle"]),
                "next": text(&stop["distance_desc"]),
            }))
        })
        .collect();
    (line.len() > 1 && stops.len() > 1).then(|| {
        json!({
            "label": text(&summary["tag_desc"]),
            "km": summary["drive_distance"].as_f64().map(|metres| metres / 1000.0),
            "minutes": minutes("total_route_duration"),
            "refillMinutes": minutes("plan_charge_duration"),
            "refills": stops.iter().filter(|stop| !stop["kind"].is_null()).count(),
            "toll": text(&summary["toll_charge_desc"]),
            "risk": summary["has_risk"] == true,
            "stops": stops,
            "line": line,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use std::sync::Mutex;

    /// Gives one answer and keeps what was asked.
    struct Map(Value, Mutex<Vec<HttpRequest>>);

    impl Map {
        fn with(data: Value) -> Self {
            Self(data, Mutex::default())
        }
        fn asked(&self) -> (String, Value) {
            let requests = self.1.lock().unwrap();
            let last = requests.last().unwrap();
            assert!(!last.headers.contains_key("Authorization"), "no login");
            assert_eq!(last.url.host_str(), Some("gateway-front-external.nio.com"));
            let body = last.body.as_deref().unwrap_or("null");
            (last.url.to_string(), serde_json::from_str(body).unwrap())
        }
    }

    impl Transport for Map {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.1.lock().unwrap().push(request);
            let body = json!({"result_code": "success", "data": self.0});
            Ok(HttpResponse {
                status: 200,
                body: serde_json::to_vec(&body).unwrap(),
            })
        }
    }

    #[tokio::test]
    async fn stations_are_listed_nearest_first_and_say_when_they_are_closed() {
        let item = |id: &str, kind: &str, metres: Option<f64>, tag: Value, hint: &str| {
            let mut item = json!({"id": id, "name": id, "point_sub_type": kind, "location": "120.100,30.200",
                "tag_list_new": [tag], "hints": [{"text": hint}]});
            if let Some(metres) = metres {
                item["crow_flight_distance"] = json!(metres);
            }
            item
        };
        let good = json!({"text": "换电站4.0", "type": "positive"});
        let open = "营业时间 00:00-24:00";
        let map = Map::with(json!({"resources": [
            item("far", "NioChargeStationDest", None, good.clone(), open),
            item("asleep", "PowerSwap", Some(2500.0), good.clone(), "休息中"),
            item("broken", "PowerSwap", Some(3000.0), json!({"text": "维护中", "type": "negative"}), open),
            item("near", "ThirdChargeStation", Some(500.0), good.clone(), open),
        ]}));
        let found = answer(&map, "/api/station-map", "at=30.20004,120.1&km=5&others=1")
            .await
            .unwrap();
        let rows: Vec<_> = found["stations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].clone(),
                    row["kind"].clone(),
                    row["closed"].clone(),
                )
            })
            .collect();
        assert_eq!(
            json!(rows),
            json!([
                ["near", "other", null],
                ["asleep", "swap", "休息中"],
                ["broken", "swap", "维护中"]
            ])
        );
        assert_eq!(
            (&found["stations"][0]["lat"], &found["stations"][0]["hours"]),
            (&json!(30.2), &json!("00:00-24:00"))
        );
        let (url, body) = map.asked();
        assert!(url.contains("map_level=14&latitude=30.200&longitude=120.100&distance=5000"));
        assert!(body["filter_request"]
            .as_object()
            .unwrap()
            .contains_key("recharge|cs"));

        // Other brands only near by, or thousands would come back.
        let _ = answer(&map, "/api/station-map", "at=30.2,120.1&km=50&others=1").await;
        assert!(map.asked().0.contains("map_level=10&"));
    }

    #[tokio::test]
    async fn a_trip_lists_its_stops_and_the_way() {
        let map = Map::with(json!({"plans": [{
            "summary": {"tag_desc": "时间最短", "drive_distance": 1221994, "total_route_duration": 50836,
                "plan_charge_duration": 420, "toll_charge_desc": "约 ¥624", "has_risk": false},
            "steps": [{"polyline": "120.1,30.2;120.2,30.3"}, {"polyline": "120.2,30.3;120.3,30.4"}],
            "card_steps": [
                {"location": "120.1,30.2", "title": "甲地", "subtitle": "起点，出发电量：80%", "distance_desc": "行驶243km"},
                {"location": "120.2,30.3", "title": "示例服务区", "subtitle": "到达电量：31%，加电时间：约7分钟",
                    "resource_id": "abc=", "resource_type": "PowerSwap", "distance_desc": "行驶320km"},
                {"location": "120.3,30.4", "title": "乙地", "subtitle": "终点，到达电量：37%"},
            ]}, {"summary": {}, "steps": [], "card_steps": []}]}));
        let trip = "from=30.2,120.1&to=30.4,120.3&toName=%E4%B9%99%E5%9C%B0&per100=18.5&kwh=99.6";
        let found = answer(&map, "/api/route-plan", &format!("{trip}&model=ET7"))
            .await
            .unwrap();
        let plans = found["plans"].as_array().unwrap();
        assert_eq!(plans.len(), 1, "without a way there is nothing to show");
        let plan = &plans[0];
        assert_eq!(
            plan["line"],
            json!([[30.2, 120.1], [30.3, 120.2], [30.4, 120.3]])
        );
        assert_eq!(
            (&plan["refills"], &plan["minutes"], &plan["refillMinutes"]),
            (&json!(1), &json!(847.0), &json!(7.0))
        );
        assert_eq!(
            (&plan["stops"][1]["kind"], &plan["stops"][2]["kind"]),
            (&json!("swap"), &Value::Null)
        );
        let (_, body) = map.asked();
        assert_eq!(
            body,
            json!({"orig": "120.10000,30.20000", "orig_poi_name": "起点", "dest": "120.30000,30.40000", "dest_poi_name": "乙地",
                "avg_kilo_energy": 18.5, "full_battery_cap": 100, "model_type": "ET7"})
        );

        let nowhere = Map::with(json!({}));
        let none = answer(&nowhere, "/api/route-plan", trip).await;
        assert_eq!(none.unwrap_err().0, 404);
    }

    #[tokio::test]
    async fn a_refusal_is_told_apart_from_a_failure() {
        struct Refusing(&'static str);
        impl Transport for Refusing {
            async fn send(&self, _: HttpRequest) -> Result<HttpResponse, String> {
                let body = serde_json::to_vec(&json!({"result_code": self.0})).unwrap();
                Ok(HttpResponse { status: 200, body })
            }
        }
        for (code, status) in [("client_is_denied", 429), ("internal_error", 502)] {
            let refused = answer(&Refusing(code), "/api/station-map", "at=30.2,120.1&km=5").await;
            assert_eq!(refused.unwrap_err().0, status);
        }
    }

    #[tokio::test]
    async fn unusable_questions_never_leave_the_device() {
        let map = Map::with(json!({}));
        for (path, query) in [
            ("/api/station-map", ""),
            ("/api/station-map", "at=48.85,2.35&km=5"),
            ("/api/station-map", "at=30.2,120.1&km=5000"),
            ("/api/station-map", "at=NaN,120.1&km=5"),
            ("/api/station-map/detail", "kind=swap"),
            ("/api/station-map/detail", "kind=swap&id=a%26b"),
            ("/api/station-map/search", "q=%20"),
            ("/api/route-plan", "from=30.2,120.1&per100=18&kwh=100"),
            (
                "/api/route-plan",
                "from=30.2,120.1&to=30.2,120.1&per100=18&kwh=100",
            ),
            (
                "/api/route-plan",
                "from=30.2,120.1&to=31.2,120.1&per100=0&kwh=100",
            ),
        ] {
            let refused = answer(&map, path, query).await.unwrap_err();
            assert_eq!(refused.0, 400, "{path}?{query}");
        }
        assert!(map.1.lock().unwrap().is_empty());
    }
}
