//! What an AI assistant reads with the key from the settings, and what it does not.

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_auth::{NioCar, SavedAccount, READER_FILE};
use nio_store::companions::ListedCar;
use nio_store::export::TABLES;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

const AT: i64 = 1_767_196_800_000; // 2026-01-01 00:00 in Shanghai
const DAY: i64 = 86_400_000;
const ADMIN: &str = "the-administrator";
const HOST: &str = "nas.local:17861";
const MODERN: &str = "2026-07-28";

struct House {
    app: axum::Router,
    root: PathBuf,
}

impl Drop for House {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl House {
    /// Two cars of the same name with trips, and one that was sold.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-reader-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
        let trip = "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km,
            duration_min, start_soc, end_soc, energy_kwh, start_lat, start_lng)
            VALUES (?1, 'me', ?2, ?3, ?3 + 600000, ?4, 10, 80, 76, 4, 31.2345, 121.5)";
        for (id, car, at, km) in [
            ("a", "es9", AT, 12.5),
            ("b", "es9", AT + DAY, 20.0),
            ("c", "es9", AT + 40 * DAY, 30.0),
            ("d", "second", AT, 7.0),
            ("e", "es8", AT, 9.0),
        ] {
            store.connection().execute(trip, (id, car, at, km)).unwrap();
        }
        let refill = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
            cost, energy_kwh, station_name, order_no, created_at, updated_at)
            VALUES (?1, 'me', ?2, ?3, 'swap_order', ?4, ?5, 30, '人民广场换电站', ?6, 0, 0)";
        for (id, car, kind, at, cost) in [
            ("1", "es9", "swap", AT + 3_600_000, Some(80.0)),
            ("2", "es9", "charge", AT + 40 * DAY, None),
            ("3", "es8", "swap", AT, Some(90.0)),
        ] {
            let values = (id, car, kind, at, cost, format!("order-{id}"));
            store.connection().execute(refill, values).unwrap();
        }
        let note = "去医院复查";
        store
            .save_drive_label("me", "es9", "a", None, Some(note), 1)
            .unwrap();
        let insurance =
            json!({"kind": "insurance", "amount": 6000, "per": "year", "from": "2025-06-01"});
        let insurance = serde_json::from_value(json!({"costs": [insurance]})).unwrap();
        store.save_fixed_costs("me", "es8", insurance, 1).unwrap();
        let sold = ListedCar {
            id: "es8".into(),
            name: "小白".into(),
            model: Some("ES8".into()),
            image: None,
        };
        store.remember_cars("me", "nio", &[sold], true, 1).unwrap();
        store.remember_cars("me", "nio", &[], true, 2).unwrap();

        let vectors = include_str!("../../../fixtures/session/vectors.json");
        let vectors: Value = serde_json::from_str(vectors).unwrap();
        let saved = vectors["shapes"]["savedAccount"].clone();
        let mut account: SavedAccount = serde_json::from_value(saved).unwrap();
        account.login.profile = "me".into();
        let car = |id: &str| NioCar {
            id: id.into(),
            name: "ES9".into(),
            model: None,
            image: None,
        };
        account.login.cars = vec![car("es9"), car("second")];
        account.login.vehicle_id = Some("es9".into());
        let mut session = SessionCore::memory(None);
        session.persist(Some(account)).unwrap();
        let workspace = Arc::new(StoreWorkspace::new(store, "me", "es9"));
        let app = router(build_state(session, ADMIN, workspace, &root, &root));
        Self { app, root }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Answer {
        let mut request = Request::builder().method(method).uri(path);
        request = request.header("content-type", "application/json");
        if !headers.iter().any(|(name, _)| *name == "host") {
            request = request.header("host", HOST);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body)).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&body).unwrap_or_default();
        Answer {
            status,
            headers,
            body,
        }
    }

    /// As from a page of this server, by whoever has this password.
    async fn page(&self, password: &str, method: &str, path: &str, body: Value) -> Answer {
        let origin = format!("http://{HOST}");
        let form = json!({"password": password}).to_string();
        let headers = [("origin", origin.as_str())];
        let signed = self.send("POST", "/auth/login", &headers, form).await;
        let cookie = signed.headers.get("set-cookie").unwrap();
        let cookie = cookie.to_str().unwrap().split(';').next().unwrap();
        let headers = [("origin", origin.as_str()), ("cookie", cookie)];
        self.send(method, path, &headers, body.to_string()).await
    }

    async fn set(&self, body: Value) -> Value {
        let answer = self.page(ADMIN, "POST", "/api/reader", body).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["reader"].clone()
    }

    async fn key(&self) -> String {
        let reader = self.set(json!({"on": true})).await;
        reader["key"].as_str().unwrap().into()
    }

    async fn ask(&self, key: &str, headers: &[(&str, &str)], body: Value) -> Answer {
        let bearer = format!("Bearer {key}");
        let mut all = vec![("authorization", bearer.as_str())];
        all.extend(headers);
        self.send("POST", "/mcp", &all, body.to_string()).await
    }

    /// What a tool says, and whether it calls that a mistake.
    async fn tool(&self, key: &str, name: &str, arguments: Value) -> (String, bool) {
        let call = request("tools/call", json!({"name": name, "arguments": arguments}));
        let answer = self.ask(key, &[], call).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        let result = &answer.body["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{}", answer.body));
        (text.into(), result["isError"] == true)
    }
}

fn request(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
}

/// As the revision without a handshake wants it.
fn modern(method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    request(method, params)
}

fn lines(text: &str) -> Vec<&str> {
    let table = text.split_once("\n\n").map_or("", |(_, table)| table);
    table.lines().collect()
}

#[tokio::test]
async fn nothing_is_there_until_the_owner_makes_a_key() {
    let house = House::new();
    let list = || request("tools/list", json!({}));
    let guess = format!("nm_{}", "0".repeat(64));
    assert_eq!(house.ask(&guess, &[], list()).await.status, 404);
    let state = house.page(ADMIN, "GET", "/api/reader", json!({})).await;
    assert_eq!(state.body["reader"]["on"], false);

    let made = house.set(json!({"on": true})).await;
    assert_eq!(made["address"], format!("http://{HOST}/mcp"));
    assert_eq!(made["places"], false);
    let key = made["key"].as_str().unwrap();
    assert!(key.starts_with("nm_") && key.len() == 67, "{key}");
    let file = house.root.join(READER_FILE);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains(&key[3..]), "only its hash is kept");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    assert_eq!(house.ask(key, &[], list()).await.status, 200);
    let wrong = house.ask(&guess, &[], list()).await;
    assert_eq!(wrong.status, 401);
    assert_eq!(wrong.headers["www-authenticate"], "Bearer");
    assert_eq!(
        house
            .send("POST", "/mcp", &[], list().to_string())
            .await
            .status,
        401
    );
    let state = house.page(ADMIN, "GET", "/api/reader", json!({})).await;
    let state = &state.body["reader"];
    assert!(
        state["usedAt"].is_i64() && state.get("key").is_none(),
        "{state}"
    );

    let next = house.key().await;
    assert_eq!(house.ask(key, &[], list()).await.status, 401, "replaced");
    assert_eq!(house.ask(&next, &[], list()).await.status, 200);
    house.set(json!({"on": false})).await;
    assert_eq!(house.ask(&next, &[], list()).await.status, 404);
    assert!(!file.exists());
}

#[tokio::test]
async fn the_key_opens_nothing_but_this_and_only_the_owner_makes_one() {
    let house = House::new();
    let key = house.key().await;
    let bearer = format!("Bearer {key}");
    for path in ["/api/statistics", "/api/export", "/api/reader"] {
        let headers = [("authorization", bearer.as_str())];
        let answer = house.send("GET", path, &headers, String::new()).await;
        assert_eq!(answer.status, 401, "{path}");
    }
    let member = json!({"name": "家人", "password": "a-long-password", "level": "admin", "cars": [], "accounts": []});
    let added = house.page(ADMIN, "POST", "/api/visitors", member).await;
    assert_eq!(added.status, 200, "{}", added.body);
    for (method, body) in [("GET", json!({})), ("POST", json!({"on": true}))] {
        let answer = house
            .page("a-long-password", method, "/api/reader", body)
            .await;
        assert_eq!(answer.status, 403, "{method}");
    }
    // A page elsewhere, in the browser of somebody at home.
    let list = request("tools/list", json!({}));
    let origin = [("origin", "https://elsewhere.example")];
    assert_eq!(house.ask(&key, &origin, list).await.status, 403);
    for method in ["GET", "DELETE"] {
        let headers = [("authorization", bearer.as_str())];
        let answer = house.send(method, "/mcp", &headers, String::new()).await;
        assert_eq!(answer.status, 405, "{method}");
    }
}

#[tokio::test]
async fn clients_that_shake_hands_are_served() {
    let house = House::new();
    let key = house.key().await;
    let hello = |version: &str| {
        let client = json!({"name": "test", "version": "1"});
        let params = json!({"protocolVersion": version, "capabilities": {}, "clientInfo": client});
        request("initialize", params)
    };
    for (asked, given) in [("2025-06-18", "2025-06-18"), ("2024-11-05", "2025-11-25")] {
        let answer = house.ask(&key, &[], hello(asked)).await;
        let result = &answer.body["result"];
        assert_eq!(
            (answer.status.as_u16(), &result["protocolVersion"]),
            (200, &json!(given))
        );
        assert_eq!(result["serverInfo"]["name"], "nio-mate");
        assert_eq!(result["capabilities"], json!({"tools": {}}));
        assert!(answer.headers.get("mcp-session-id").is_none());
    }
    let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let answer = house.ask(&key, &[], ready).await;
    assert_eq!((answer.status.as_u16(), answer.body), (202, Value::Null));
    let version = [("mcp-protocol-version", "2025-06-18")];
    let answer = house
        .ask(&key, &version, request("tools/list", json!({})))
        .await;
    let tools = answer.body["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["list_cars", "sum_up", "read_table"]);
    assert!(tools
        .iter()
        .all(|tool| tool["annotations"]["readOnlyHint"] == true));
    assert!(answer.body["result"].get("resultType").is_none());
    let ping = house.ask(&key, &version, request("ping", json!({}))).await;
    assert_eq!(ping.body["result"], json!({}));
    let unknown = house
        .ask(&key, &version, request("resources/list", json!({})))
        .await;
    assert_eq!(unknown.body["error"]["code"], -32601);
    for (body, code) in [("[]", -32600), ("{", -32700)] {
        let headers = [("authorization", &*format!("Bearer {key}"))];
        let answer = house.send("POST", "/mcp", &headers, body.into()).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.body["error"]["code"]),
            (400, &json!(code))
        );
    }
}

#[tokio::test]
async fn clients_without_a_handshake_are_served() {
    let house = House::new();
    let key = house.key().await;
    let headers = |method| [("mcp-protocol-version", MODERN), ("mcp-method", method)];
    let found = modern("server/discover", json!({}));
    let found = house.ask(&key, &headers("server/discover"), found).await;
    let result = &found.body["result"];
    assert_eq!(result["supportedVersions"][0], MODERN, "{}", found.body);
    assert_eq!(result["resultType"], "complete");
    assert!(result["ttlMs"].is_i64() && result["cacheScope"] == "private");
    assert_eq!(
        result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "nio-mate"
    );

    let cars = || modern("tools/call", json!({"name": "list_cars", "arguments": {}}));
    for name in ["list_cars", "=?base64?bGlzdF9jYXJz?="] {
        let mut all = headers("tools/call").to_vec();
        all.push(("mcp-name", name));
        let answer = house.ask(&key, &all, cars()).await;
        assert_eq!(
            answer.body["result"]["resultType"], "complete",
            "{}",
            answer.body
        );
    }

    let code = |answer: Answer| (answer.status.as_u16(), answer.body["error"]["code"].clone());
    let refused = |status: u16, code: i64| (status, json!(code));
    let unnamed = house.ask(&key, &headers("tools/call"), cars()).await;
    assert_eq!(code(unnamed), refused(400, -32020));
    let list = || modern("tools/list", json!({}));
    let other = house.ask(&key, &headers("tools/call"), list()).await;
    assert_eq!(code(other), refused(400, -32020));
    assert_eq!(
        code(house.ask(&key, &[], list()).await),
        refused(400, -32020)
    );
    let bare = request("tools/list", json!({}));
    let bare = house.ask(&key, &headers("tools/list"), bare).await;
    assert_eq!(code(bare), refused(400, -32602));
    let unknown = modern("prompts/list", json!({}));
    let unknown = house.ask(&key, &headers("prompts/list"), unknown).await;
    assert_eq!(code(unknown), refused(404, -32601));
    let mut later = list();
    later["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2031-01-01");
    let asked = [
        ("mcp-protocol-version", "2031-01-01"),
        ("mcp-method", "tools/list"),
    ];
    let later = house.ask(&key, &asked, later).await;
    assert_eq!(later.body["error"]["data"]["requested"], "2031-01-01");
    assert_eq!(code(later), refused(400, -32022));
}

#[tokio::test]
async fn every_car_is_found_by_its_name() {
    let house = House::new();
    let key = house.key().await;
    let (cars, _) = house.tool(&key, "list_cars", json!({})).await;
    let cars: Value = serde_json::from_str(&cars).unwrap();
    let row = |car: &Value| json!([car["car"], car["former"], car["first_day"], car["last_day"]]);
    let rows: Vec<_> = cars["cars"].as_array().unwrap().iter().map(row).collect();
    let expected = [
        json!(["ES9", false, "2026-01-01", "2026-02-10"]),
        json!(["ES9 2", false, "2026-01-01", "2026-01-01"]),
        json!(["小白", true, "2026-01-01", "2026-01-01"]),
    ];
    assert_eq!(rows, expected);
    let trips = |car| json!({"car": car, "table": "行程"});
    for (car, count) in [("ES9", 4), ("es9 2", 2), ("小白", 2)] {
        let (text, failed) = house.tool(&key, "read_table", trips(car)).await;
        assert_eq!((lines(&text).len(), failed), (count, false), "{text}");
    }
    for arguments in [json!({"table": "行程"}), trips("ET5")] {
        let (text, failed) = house.tool(&key, "read_table", arguments).await;
        assert!(failed && text.ends_with("ES9, ES9 2, 小白"), "{text}");
    }
}

#[tokio::test]
async fn sums_follow_the_days_that_were_asked_for() {
    let house = House::new();
    let key = house.key().await;
    let sum = async |arguments: Value| {
        let (text, failed) = house.tool(&key, "sum_up", arguments).await;
        assert!(!failed, "{text}");
        lines(&text)
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
    };
    let all = sum(json!({"car": "ES9"})).await;
    assert_eq!(all.len(), 2);
    assert!(
        all[0].starts_with("车,时间段,行程次数,里程（km）,"),
        "{}",
        all[0]
    );
    // 12 kWh over 62.5 km. Neither the price of the charge nor what the swap added is known.
    let row = "ES9,2026-01-01 – 2026-02-10,3,62.5,30,19.2,,1,,1,,30,80,,0,0,0,80,1,0,,,,,,,";
    assert_eq!(all[1], row);
    let months = sum(json!({"car": "ES9", "by": "month"})).await;
    assert_eq!(months.len(), 3);
    assert!(
        months[1].starts_with("ES9,2026-01,2,32.5,20,"),
        "{}",
        months[1]
    );
    assert!(
        months[2].starts_with("ES9,2026-02,1,30,10,"),
        "{}",
        months[2]
    );
    let day = json!({"car": "ES9", "from": "2026-01-02", "to": "2026-01-02"});
    assert!(sum(day).await[1].starts_with("ES9,2026-01-02 – 2026-01-02,1,20,10,"));
    // Without a name it is every car, the sold one too, and then all of them.
    for name in [json!({}), json!({"car": "所有车"})] {
        let every = sum(name).await;
        let starts = ["ES9,", "ES9 2,", "小白,", "所有车,"];
        assert_eq!(every.len(), 5);
        for (row, start) in every[1..].iter().zip(starts) {
            assert!(row.starts_with(start), "{row}");
        }
        assert!(every[4].contains(",5,78.5,50,"), "{}", every[4]);
    }
    let (text, failed) = {
        let never = json!({"car": "ES9", "from": "2025-01-01", "to": "2025-02-01"});
        house.tool(&key, "sum_up", never).await
    };
    assert!(!failed && text == "这段时间没有记录", "{text}");
    for day in ["2026-02-30", "2026-1-1", "yesterday"] {
        let asked = json!({"car": "ES9", "from": day});
        let (text, failed) = house.tool(&key, "sum_up", asked).await;
        assert!(failed && text.contains("YYYY-MM-DD"), "{text}");
    }
}

#[tokio::test]
async fn a_table_comes_newest_first_and_says_what_is_left_out() {
    let house = House::new();
    let key = house.key().await;
    let trips = |more: Value| {
        let mut asked = json!({"car": "ES9", "table": "行程"});
        asked
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        house.tool(&key, "read_table", asked)
    };
    let starts = |text: &str| {
        let rows = lines(text);
        let rows = rows[1..].iter().map(|row| row[..10].to_string());
        rows.collect::<Vec<_>>()
    };
    let (text, _) = trips(json!({"limit": 2})).await;
    assert_eq!(starts(&text), ["2026-02-10", "2026-01-02"]);
    assert!(text.contains(": 2/3\n其余的没有给出"), "{text}");
    let (text, _) = trips(json!({"limit": 1, "oldest_first": true})).await;
    assert_eq!(starts(&text), ["2026-01-01"]);
    let (text, _) = trips(json!({"from": "2026-01-02", "to": "2026-01-31"})).await;
    assert_eq!(starts(&text), ["2026-01-02"]);
    let months = json!({"car": "ES9", "table": "每月", "from": "2026-02-10"});
    let (text, _) = house.tool(&key, "read_table", months).await;
    assert_eq!(lines(&text).len(), 2, "the month of that day: {text}");
    // What began before is still there, until it was sold.
    for (from, to, count) in [
        ("2025-12-01", "2025-12-31", 1),
        ("2025-01-01", "2025-05-31", 0),
        ("2026-01-02", "2026-12-31", 0),
    ] {
        let asked = json!({"car": "小白", "table": "固定支出", "from": from, "to": to});
        let (text, _) = house.tool(&key, "read_table", asked).await;
        assert_eq!(lines(&text).len(), 1 + count, "{from}: {text}");
    }
}

#[tokio::test]
async fn places_stay_at_home_unless_the_owner_allows_them() {
    let house = House::new();
    let key = house.key().await;
    let private = [
        "31.2345",
        "去医院复查",
        "人民广场",
        "order-1",
        "地理围栏",
        "旅途",
    ];
    // A new table with such a column has to show up here.
    let columns = ["点", "纬度", "经度", "门店", "备注", "订单号"];
    let everything = async || {
        let list = house.ask(&key, &[], request("tools/list", json!({}))).await;
        let (mut all, mut heads) = (list.body.to_string(), String::new());
        for kind in &TABLES {
            let asked = json!({"car": "ES9", "table": kind.name});
            let (text, _) = house.tool(&key, "read_table", asked).await;
            heads += lines(&text).first().copied().unwrap_or_default();
            all += &text;
        }
        (all, heads)
    };
    let (closed, heads) = everything().await;
    for column in columns {
        assert!(!heads.contains(column), "{column} in {heads}");
    }
    for word in &private[..4] {
        assert!(!closed.contains(word), "{word}");
    }
    let asked = json!({"car": "ES9", "table": "地理围栏"});
    let (text, failed) = house.tool(&key, "read_table", asked.clone()).await;
    assert!(failed && !text.contains("旅途"), "{text}");

    assert_eq!(house.set(json!({"places": true})).await["places"], true);
    let (open, heads) = everything().await;
    assert!(columns.iter().all(|column| heads.contains(column)));
    for word in private {
        assert!(open.contains(word), "{word}");
    }
    assert!(!house.tool(&key, "read_table", asked).await.1);
    // Another key opens the same as the one before.
    assert_eq!(house.set(json!({"on": true})).await["places"], true);
}

#[tokio::test]
async fn in_english_nothing_of_ours_stays_chinese() {
    let house = House::new();
    let key = house.key().await;
    house.set(json!({"places": true})).await;
    let bearer = format!("Bearer {key}");
    let ask = async |method: &str, params: Value| {
        let headers = [("authorization", bearer.as_str())];
        let body = request(method, params).to_string();
        let answer = house.send("POST", "/mcp?lang=en", &headers, body).await;
        answer.body["result"].to_string()
    };
    let hello = ask("initialize", json!({"protocolVersion": "2025-06-18"})).await;
    let list = ask("tools/list", json!({})).await;
    let tables: Value = serde_json::from_str(&list).unwrap();
    let tables = &tables["tools"][2]["inputSchema"]["properties"]["table"]["enum"];
    let tables = tables.as_array().unwrap().clone();
    assert_eq!(tables.len(), TABLES.len());
    let mut all = vec![hello, list];
    for table in tables {
        let arguments = json!({"car": "ES9", "table": table, "limit": 1});
        all.push(
            ask(
                "tools/call",
                json!({"name": "read_table", "arguments": arguments}),
            )
            .await,
        );
    }
    for arguments in [
        json!({"car": "ES9"}),
        json!({"car": "ES9", "to": "2000-01-01"}),
        json!({"car": "ES9", "to": "?"}),
        json!({}),
    ] {
        all.push(
            ask(
                "tools/call",
                json!({"name": "sum_up", "arguments": arguments}),
            )
            .await,
        );
    }
    let unknown = json!({"name": "read_table", "arguments": {"car": "ES9", "table": "?"}});
    all.push(ask("tools/call", unknown).await);
    for text in all {
        // The names of cars and places are not ours.
        let text = text
            .replace("小白", "")
            .replace("去医院复查", "")
            .replace("人民广场换电站", "");
        let chinese = |c: &char| ('\u{4e00}'..='\u{9fff}').contains(c);
        assert!(!text.chars().any(|c| chinese(&c)), "{text}");
    }
}

/// Says what it was asked for instead of reading any car.
struct Cars;

impl WorkspaceHandler for Cars {
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = WorkspaceResponse> + Send>> {
        let scope = request.scope.unwrap();
        let own = scope.vehicle_id.as_deref() == Some("es9");
        let answer = match own && request.path.starts_with("/api/car-images/") {
            true => WorkspaceResponse {
                status: 200,
                content_type: "image/webp".into(),
                body: b"own".to_vec(),
            },
            false => WorkspaceResponse::json(404, json!({})),
        };
        Box::pin(async move { answer })
    }

    fn home_cars(
        &self,
        scope: WorkspaceScope,
        places: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<Value>, String>> + Send>>
    {
        let cars = scope.garage.iter();
        let cars = cars.map(|(_, car)| json!({"name": car.name, "places": places}));
        let cars = cars.collect();
        Box::pin(async move { Ok(cars) })
    }
}

#[tokio::test]
async fn home_assistant_has_a_key_of_its_own() {
    let mut house = House::new();
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let saved = vectors["shapes"]["savedAccount"].clone();
    let mut account: SavedAccount = serde_json::from_value(saved).unwrap();
    account.login.profile = "me".into();
    let car = |id: &str, model: &str| NioCar {
        id: id.into(),
        name: id.into(),
        model: Some(model.into()),
        image: None,
    };
    account.login.cars = vec![car("es9", "ES9"), car("tourer", "ET5 Touring")];
    account.login.vehicle_id = Some("es9".into());
    let mut session = SessionCore::memory(None);
    session.persist(Some(account)).unwrap();
    let pictures = house.root.join("cars");
    std::fs::create_dir_all(&pictures).unwrap();
    for model in ["ET5", "ET5T", "ET5T-small"] {
        std::fs::write(pictures.join(format!("{model}.webp")), model).unwrap();
    }
    house.app = router(build_state(
        session,
        ADMIN,
        Arc::new(Cars),
        &house.root,
        &house.root,
    ));
    let bearer = |key: &str| format!("Bearer {key}");
    let get = async |path: &str, key: &str| {
        let bearer = bearer(key);
        let headers = [("authorization", bearer.as_str())];
        house.send("GET", path, &headers, String::new()).await
    };

    assert_eq!(get("/home-assistant/cars", "nm_0").await.status, 404);
    let assistant = house.key().await;
    assert_eq!(get("/home-assistant/cars", &assistant).await.status, 404);
    let on = json!({"on": true});
    let made = house.page(ADMIN, "POST", HOME_KEY_ROUTE, on).await;
    let made = &made.body["reader"];
    assert_eq!(made["address"], format!("http://{HOST}"));
    assert_eq!(made["places"], true, "there is a map to show it on");
    let key = made["key"].as_str().unwrap();

    // Neither key opens what the other is for.
    assert_eq!(get("/home-assistant/cars", &assistant).await.status, 401);
    let list = request("tools/list", json!({}));
    assert_eq!(house.ask(key, &[], list.clone()).await.status, 401);
    assert_eq!(get("/api/tray", key).await.status, 401);

    let cars = get("/home-assistant/cars", key).await;
    assert_eq!(cars.status, 200);
    assert_eq!(cars.body["schema_version"], 1);
    assert_eq!(
        cars.body["cars"],
        json!([{"name": "es9", "places": true}, {"name": "tourer", "places": true}])
    );
    let places = json!({"places": false});
    house.page(ADMIN, "POST", HOME_KEY_ROUTE, places).await;
    let cars = get("/home-assistant/cars", key).await;
    assert_eq!(cars.body["cars"][0]["places"], false);

    let picture = async |id: &str| {
        let bearer = bearer(key);
        let id = nio_auth::vehicle_key("me", id);
        let request = Request::builder()
            .uri(format!("/home-assistant/cars/{id}/picture"))
            .header("host", HOST)
            .header("authorization", bearer);
        let request = request.body(Body::empty()).unwrap();
        let response = house.app.clone().oneshot(request).await.unwrap();
        let (status, kind) = (
            response.status().as_u16(),
            response.headers()["content-type"].clone(),
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, kind, String::from_utf8(body.to_vec()).unwrap())
    };
    assert_eq!(
        picture("es9").await,
        (200, "image/webp".parse().unwrap(), "own".into())
    );
    assert_eq!(
        picture("tourer").await,
        (200, "image/webp".parse().unwrap(), "ET5T".into()),
        "the model's picture, and not that of the ET5"
    );
    assert_eq!(picture("someone else's").await.0, 404);
    for path in [
        "/home-assistant",
        "/home-assistant/cars/x",
        "/home-assistant/../data",
    ] {
        assert_eq!(get(path, key).await.status, 404, "{path}");
    }
    let header = bearer(key);
    let headers = [("authorization", header.as_str())];
    let posted = house.send("POST", "/home-assistant/cars", &headers, "{}".into());
    assert_eq!(posted.await.status, 405);

    let member = json!({"name": "家人", "password": "a-long-password", "level": "admin", "cars": [], "accounts": []});
    house.page(ADMIN, "POST", "/api/visitors", member).await;
    let refused = house
        .page("a-long-password", "GET", HOME_KEY_ROUTE, json!({}))
        .await;
    assert_eq!(refused.status, 403);

    // Taken back, and the assistant goes on.
    let off = json!({"on": false});
    house.page(ADMIN, "POST", HOME_KEY_ROUTE, off).await;
    assert_eq!(get("/home-assistant/cars", key).await.status, 404);
    assert!(!house.root.join(nio_auth::HOME_FILE).exists());
    assert_ne!(house.ask(&assistant, &[], list).await.status, 401);
}
