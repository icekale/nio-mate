//! The records of a sold car can be taken along. NIO shows nothing about it any more, so whatever is
//! missing in its backup is gone.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_auth::vehicle_key;
use nio_mated::DaemonConfig;
use nio_store::companions::ListedCar;
use nio_store::trip_answers::TripAnswers;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

const T0: i64 = 1_767_196_800_000;

struct Installation {
    root: PathBuf,
    app: axum::Router,
    store: Store,
    profile: String,
}

impl Installation {
    /// The account has an ES9 only.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-sold-{}", nio_auth::random_uuid()));
        for dir in ["data/data", "keys", "web"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let config = DaemonConfig {
            port: 17861,
            data_dir: root.join("data"),
            keys_dir: root.join("keys"),
            web_dir: root.join("web"),
            web_password: String::new(),
            profile: "default".into(),
            vehicle_id: "default".into(),
            brand: Default::default(),
            login_gateway: nio_mated::login::GATEWAY.into(),
        };
        let vectors = include_str!("../../../fixtures/session/vectors.json");
        let vectors: Value = serde_json::from_str(vectors).unwrap();
        let saved = vectors["shapes"]["savedAccount"].clone();
        let mut account: nio_auth::SavedAccount = serde_json::from_value(saved).unwrap();
        account.login.cars = serde_json::from_value(json!([{"id": "es9", "name": "ES9"}])).unwrap();
        account.login.vehicle_id = Some("es9".into());
        let profile = account.login.profile.clone();
        let state = nio_mated::build_daemon_state(&config).unwrap();
        let mut core = state.core.lock().unwrap();
        core.session.persist(Some(account)).unwrap();
        drop(core);
        Self {
            app: nio_api::router(state),
            store: Store::open_data_dir(&root.join("data/data")).unwrap(),
            root,
            profile,
        }
    }

    async fn ask(&self, method: &str, path: &str, car: &str, body: &Value) -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "localhost:17861")
            .header("origin", "http://localhost:17861")
            .header("x-vehicle", vehicle_key(&self.profile, car))
            .body(Body::from(body.to_string()))
            .unwrap();
        let answer = self.app.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn order(&self, no: &str, car: &str, name: &str) {
        let order = json!({"orderNo": no, "vehicleId": car, "orderName": name}).to_string();
        let sql = "INSERT INTO orders VALUES (?1, ?2, ?3, ?4, 0)";
        let row = (&self.profile, no, T0, order);
        self.store.connection().execute(sql, row).unwrap();
    }

    fn orders(&self) -> Vec<(String, String)> {
        let sql = "SELECT order_no, json ->> '$.orderName' FROM orders ORDER BY order_no";
        let mut stmt = self.store.connection().prepare(sql).unwrap();
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn the_backup_of_a_sold_car_comes_back_as_a_former_car() {
    let old = Installation::new();
    let es8 = ListedCar {
        id: "es8".into(),
        name: "小白".into(),
        model: Some("ES8".into()),
        image: None,
    };
    old.store
        .remember_cars(&old.profile, "nio", &[es8], true, 1)
        .unwrap();
    old.store
        .remember_cars(&old.profile, "nio", &[], true, 2)
        .unwrap();
    for minute in (0..=30).step_by(5) {
        let position = json!({
            "profile": old.profile, "vehicleId": "es8", "ts": T0 + minute * 60_000,
            "lat": 31.0 + minute as f64 / 100.0, "lng": 121.5, "soc": 60, "rangeKm": 300,
            "actualRangeKm": 280, "mileage": 1000 + minute, "vehicleState": 1, "chargeState": 0,
        });
        let position = serde_json::from_value(position).unwrap();
        old.store.record_vehicle_log(&position).unwrap();
    }
    old.order("1", "es8", "换电服务");
    old.order("2", "es9", "很久以前的样子");
    let end = T0 + 30 * 60_000;
    let answer = json!({"a_new_field": 7, "track": [{"speed": 54}]});
    TripAnswers::beside(&old.store)
        .unwrap()
        .save(
            &old.profile,
            "es8",
            "trip",
            end,
            Some(&answer),
            true,
            1,
            end,
        )
        .unwrap();
    let (status, backup) = old.ask("GET", "/api/backup", "es8", &Value::Null).await;
    assert_eq!(status, 200);

    // Another computer, where only the ES9 was ever seen.
    let new = Installation::new();
    new.order("2", "es9", "现在的样子");
    let (status, _) = new.ask("GET", "/api/drives", "es8", &Value::Null).await;
    assert_eq!(status, 409, "nothing is known about it yet");
    let (status, body) = new.ask("POST", "/api/backup", "es9", &backup).await;
    assert_eq!((status, &body["companion"]), (200, &json!(true)));

    let (_, body) = new.ask("GET", "/api/session", "es9", &Value::Null).await;
    assert_eq!(body["session"]["vehicles"].as_array().unwrap().len(), 1);
    assert_eq!(body["session"]["companions"][0]["name"], "小白");
    let drives = |body: Value| body["drives"].as_array().unwrap().clone();
    let (_, before) = old.ask("GET", "/api/drives", "es8", &Value::Null).await;
    let (_, after) = new.ask("GET", "/api/drives", "es8", &Value::Null).await;
    assert_eq!(drives(after), drives(before.clone()));
    assert_eq!(drives(before).len(), 1);
    let kept = TripAnswers::beside(&new.store).unwrap();
    let kept = kept.answer(&new.profile, "es8", "trip", end, end).unwrap();
    assert_eq!(kept, Some(answer), "what NIO said about the trip");
    // The backup is about the ES8 alone, however old it is.
    let own = [("1", "换电服务"), ("2", "现在的样子")];
    let own = own.map(|(no, name)| (no.to_string(), name.to_string()));
    assert_eq!(new.orders(), own);
    let (_, body) = new.ask("GET", "/api/drives", "es9", &Value::Null).await;
    assert!(drives(body).is_empty());
}
