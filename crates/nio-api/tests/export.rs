//! Everything about every car in one file that needs nothing from this app.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_auth::{NioCar, SavedAccount};
use nio_store::companions::ListedCar;
use nio_store::export::TABLES;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

const AT: i64 = 1_767_196_800_000; // 2026-01-01 00:00 in Shanghai
const ADMIN: &str = "the-administrator";

struct Pages {
    app: axum::Router,
    root: PathBuf,
}

impl Drop for Pages {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Pages {
    /// Two cars of the same name, and one that was sold.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-export-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
        let sql = "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km,
            duration_min, start_soc, end_soc) VALUES (?1, 'me', ?2, ?3, ?3 + 600000, 12.5, 10, 80, 76)";
        for (id, car, at) in [
            ("a", "es9", AT),
            ("b", "es9", AT + 40 * 86_400_000),
            ("c", "es8", AT),
        ] {
            store.connection().execute(sql, (id, car, at)).unwrap();
        }
        let sql =
            "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, cost,
            created_at, updated_at) VALUES ('s', 'me', 'es8', 'swap', 'swap_order', ?1, 80, 0, 0)";
        store.connection().execute(sql, [AT]).unwrap();
        for step in 0..4 {
            let position = json!({
                "profile": "me", "vehicleId": "es9", "ts": AT + step * 120_000, "lat": 31.0 + step as f64 * 0.01,
                "lng": 121.5, "soc": 80 - step, "mileage": 1000 + step, "vehicleState": 1,
            });
            let sql =
                "INSERT INTO positions (profile, vehicle_id, sampled_at, lat, lng, soc, mileage,
                vehicle_state) VALUES ('me', 'es9', ?1, ?2, 121.5, ?3, ?4, 1)";
            let number = |key: &str| position[key].as_f64().unwrap();
            let values = (
                number("ts"),
                number("lat"),
                number("soc"),
                number("mileage"),
            );
            store.connection().execute(sql, values).unwrap();
        }
        store
            .save_drive_label("me", "es9", "a", Some("通勤"), Some("=1+1, \"早\""), 1)
            .unwrap();
        let order = json!({
            "orderType": "pe_shaman_change", "orderName": "换电", "orderNo": "77", "vehicleId": "es9",
            "priceCash": "90", "createTime": AT + 3_600_000, "orderStatus": "100",
            "orderStatusName": "已完成", "resourceAddress": "城北体育中心", "vinCode": "SECRETVIN",
        });
        store.record_orders_to_db("me", &[order], 1).unwrap();
        let es8 = ListedCar {
            id: "es8".into(),
            name: "小白/旧".into(),
            model: None,
            image: None,
        };
        store.remember_cars("me", "nio", &[es8], true, 1).unwrap();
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
        account.login.cars = vec![car("es9"), car("new")];
        account.login.vehicle_id = Some("es9".into());
        let mut session = SessionCore::memory(None);
        session.persist(Some(account)).unwrap();
        let workspace = Arc::new(StoreWorkspace::new(store, "me", "es9"));
        let app = router(build_state(session, ADMIN, workspace, &root, &root));
        Self { app, root }
    }

    async fn ask(
        &self,
        method: &str,
        path: &str,
        cookie: &str,
        body: Value,
    ) -> (StatusCode, String, String, Vec<u8>) {
        let request = Request::builder().method(method).uri(path);
        let car = nio_auth::vehicle_key("me", "es9");
        let request = request
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("x-vehicle", &car)
            .header("cookie", cookie);
        let request = request
            .header("x-dash", "1")
            .header("content-type", "application/json");
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let head = |name: &str| {
            let value = response.headers().get(name);
            value.map_or(String::new(), |value| value.to_str().unwrap().to_string())
        };
        let (status, kind, cookie) = (response.status(), head("content-type"), head("set-cookie"));
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let cookie = cookie.split(';').next().unwrap_or_default().to_string();
        (status, kind, cookie, body.to_vec())
    }

    /// The files by name, unpacked by a program that knows nothing of ours.
    async fn export(&self, query: &str) -> BTreeMap<String, String> {
        let (.., admin, _) = self
            .ask("POST", "/auth/login", "", json!({"password": ADMIN}))
            .await;
        let (status, kind, _, body) = self
            .ask("GET", &format!("/api/export{query}"), &admin, json!({}))
            .await;
        assert_eq!((status, kind.as_str()), (StatusCode::OK, "application/zip"));
        let file = self.root.join("all.zip");
        std::fs::write(&file, body).unwrap();
        let script = "import json, sys, zipfile\nz = zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\nprint(json.dumps({n: z.read(n).decode('utf-8') for n in z.namelist()}))";
        let out = std::process::Command::new("python3")
            .args(["-c", script])
            .arg(&file)
            .output();
        let out = out.expect("python3 unpacks the file");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

#[tokio::test]
async fn every_car_gets_a_folder_with_tables_and_tracks() {
    let pages = Pages::new();
    let files = pages.export("").await;
    let names: Vec<_> = files.keys().map(String::as_str).collect();
    // The second car has no records yet. The sold one has, and its name is no path.
    assert!(
        names.iter().all(|name| !name.starts_with("ES9 2/")),
        "{names:?}"
    );
    assert!(names.contains(&"小白 旧/行程.csv"), "{names:?}");
    let trips = &files["ES9/行程.csv"];
    assert!(
        trips.starts_with("\u{feff}开始时间,结束时间,起点,"),
        "{trips}"
    );
    assert_eq!(trips.lines().count(), 3);
    let first = trips.lines().nth(1).unwrap();
    assert!(
        first.starts_with("2026-01-01 00:00:00,2026-01-01 00:10:00,,,12.5,10,"),
        "{first}"
    );
    // A note that a spreadsheet would run as a formula.
    assert!(
        first.ends_with("通勤,\"'=1+1, \"\"早\"\"\",本应用"),
        "{first}"
    );
    assert_eq!(files["ES9/车况采样.csv"].lines().count(), 5);
    let orders = &files["ES9/订单.csv"];
    assert!(
        orders.contains("2026-01-01 01:00:00,换电,已完成,90,城北体育中心,77"),
        "{orders}"
    );
    let tracks = &files["ES9/轨迹/2026-01.gpx"];
    assert!(
        tracks.contains("<trk><name>2026-01-01 00:00</name>"),
        "{tracks}"
    );
    assert!(
        tracks.contains("<time>2025-12-31T16:02:00Z</time>"),
        "{tracks}"
    );
    assert!(
        !names.contains(&"ES9/轨迹/2026-02.gpx"),
        "nothing was seen on the way"
    );
    assert!(
        !names.iter().any(|name| name.contains("维保")),
        "tables without rows stay out"
    );
    let guide = &files["说明.txt"];
    for kind in &TABLES {
        assert!(guide.contains(&format!("\n{}.csv  {}\n", kind.name, kind.about)));
    }
    let all: String = files.values().map(String::as_str).collect();
    for secret in ["SECRETVIN", "made-up-token", "\"token\""] {
        assert!(!all.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn in_english_nothing_of_ours_stays_chinese() {
    let pages = Pages::new();
    let files = pages.export("?lang=en").await;
    assert!(
        files["ES9/Trips.csv"].starts_with("\u{feff}Start time,End time,Start,End,Distance (km),"),
        "{}",
        files["ES9/Trips.csv"]
    );
    let chinese = |text: &str| text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    // The names of cars and places are not ours.
    let left = files.iter().filter(|(name, _)| !name.ends_with(".gpx"));
    for (name, text) in left {
        let text = text
            .replace("小白 旧", "")
            .replace("通勤", "")
            .replace('早', "");
        let text = text.replace("换电,已完成", "").replace("城北体育中心", "");
        assert!(!chinese(&text), "{name}: {text}");
        assert!(!chinese(&name.replace("小白 旧", "")), "{name}");
    }
}

#[tokio::test]
async fn only_the_administrator_gets_it() {
    let pages = Pages::new();
    let ask = |method, path, cookie, body| pages.ask(method, path, cookie, body);
    assert_eq!(
        ask("GET", "/api/export", "", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (.., admin, _) = ask("POST", "/auth/login", "", json!({"password": ADMIN})).await;
    let visitor = json!({"name": "家人", "password": "a-long-password", "level": "operate", "cars": [nio_auth::vehicle_key("me", "es9")], "accounts": []});
    assert_eq!(
        ask("POST", "/api/visitors", &admin, visitor).await.0,
        StatusCode::OK
    );
    let (.., visitor, _) = ask(
        "POST",
        "/auth/login",
        "",
        json!({"password": "a-long-password"}),
    )
    .await;
    assert_eq!(
        ask("GET", "/api/statistics", &visitor, json!({})).await.0,
        StatusCode::OK
    );
    assert_eq!(
        ask("GET", "/api/export", &visitor, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ask("POST", "/api/export", &admin, json!({})).await.0,
        StatusCode::METHOD_NOT_ALLOWED
    );
}
