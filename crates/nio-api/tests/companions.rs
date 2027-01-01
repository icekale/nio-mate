//! Cars that have left the account: their records can still be looked at, and nothing else.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_auth::{vehicle_key, Brand, NioCar, SavedAccount};
use nio_store::companions::ListedCar;
use nio_store::Store;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const AT: i64 = 1_767_196_800_000;
const ADMIN: &str = "the-administrator";

fn account(car: &str) -> SavedAccount {
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let saved = vectors["shapes"]["savedAccount"].clone();
    let mut account: SavedAccount = serde_json::from_value(saved).unwrap();
    account.login.profile = "me".into();
    account.login.brand = Brand::Nio;
    account.login.cars = vec![NioCar {
        id: car.into(),
        name: "ES9".into(),
        model: None,
        image: None,
    }];
    account.login.vehicle_id = Some(car.into());
    account
}

struct Pages {
    app: axum::Router,
    root: std::path::PathBuf,
}

impl Pages {
    /// The account has an ES9; the ES8 it had before was sold.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-former-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::open_file(&root.join("nio-mate.db")).unwrap();
        for (car, at) in [("es8", AT), ("es9", AT + 1)] {
            let sql = "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km,
                    duration_min) VALUES (?1, 'me', ?1, ?2, ?2 + 60000, 12, 1)";
            store.connection().execute(sql, (car, at)).unwrap();
            let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                    cost, created_at, updated_at) VALUES (?1, 'me', ?1, 'swap', 'swap_order', ?2, 80, 0, 0)";
            store.connection().execute(sql, (car, at)).unwrap();
            // Its last sample says that camping mode is on.
            let sql =
                "INSERT INTO positions (profile, vehicle_id, sampled_at, lat, lng, vehicle_state,
                    details) VALUES ('me', ?1, ?2, 31.2, 121.5, 2, '{\"camping\": 1}')";
            store.connection().execute(sql, (car, at)).unwrap();
        }
        let es8 = ListedCar {
            id: "es8".into(),
            name: "小白".into(),
            model: Some("ES8".into()),
            image: None,
        };
        store.remember_cars("me", "nio", &[es8], true, 1).unwrap();
        store.remember_cars("me", "nio", &[], true, 2).unwrap();
        let mut session = SessionCore::memory(None);
        session.persist(Some(account("es9"))).unwrap();
        let workspace = Arc::new(StoreWorkspace::new(store, "me", "es9"));
        let app = router(build_state(session, ADMIN, workspace, &root, &root));
        Self { app, root }
    }

    async fn sign_in(&self, password: &str) -> String {
        let request = Request::builder().method("POST").uri("/auth/login");
        let request = request.header("host", "127.0.0.1:17861");
        let request = request.header("content-type", "application/json");
        let body = json!({ "password": password }).to_string();
        let request = request.body(Body::from(body)).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let cookie = response.headers()["set-cookie"].to_str().unwrap();
        cookie.split(';').next().unwrap().to_string()
    }

    async fn ask(
        &self,
        who: &str,
        method: &str,
        path: &str,
        car: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("cookie", who)
            .header("x-dash", "1")
            .header("x-vehicle", vehicle_key("me", car));
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn companions(&self, who: &str) -> Vec<Value> {
        let (_, body) = self
            .ask(who, "GET", "/api/session", "es9", Value::Null)
            .await;
        assert_eq!(body["session"]["vehicles"].as_array().unwrap().len(), 1);
        body["session"]["companions"].as_array().unwrap().clone()
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn a_sold_car_keeps_its_records_and_can_only_be_looked_at() {
    let pages = Pages::new();
    let me = pages.sign_in(ADMIN).await;
    let cars = pages.companions(&me).await;
    assert_eq!(cars.len(), 1);
    assert_eq!(
        (&cars[0]["name"], &cars[0]["model"]),
        (&json!("小白"), &json!("ES8"))
    );
    // Orders say with this which car they are for.
    assert_eq!(cars[0]["id"], "es8");
    let (status, body) = pages
        .ask(&me, "GET", "/api/drives", "es8", Value::Null)
        .await;
    assert_eq!(
        (status, &body["drives"][0]["id"]),
        (StatusCode::OK, &json!("es8"))
    );

    // Camping goes on in the car of today, not in one that was sold.
    for (car, over) in [("es8", true), ("es9", false)] {
        let (_, body) = pages
            .ask(&me, "GET", "/api/camping", car, Value::Null)
            .await;
        assert_eq!(body["records"].as_array().unwrap().len(), 1, "{car}");
        assert_eq!(body["records"][0]["endAt"].is_i64(), over, "{car}");
    }

    // Nothing is read for it or changed, not even by the administrator.
    for (method, path) in [
        ("POST", "/api/fetch-now"),
        ("PUT", "/api/drives/labels"),
        ("PUT", "/api/car-settings"),
        ("GET", "/api/station-live"),
        ("GET", "/api/station-map"),
        ("GET", "/api/route-plan"),
        ("POST", "/api/backup"),
        ("GET", "/api/tray"),
    ] {
        let (status, _) = pages.ask(&me, method, path, "es8", json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let (status, _) = pages
        .ask(&me, "POST", "/api/select", "es8", Value::Null)
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "other devices keep their car"
    );

    // Except its name, and whether it is listed.
    let change = json!({"name": "我的 ES8", "hidden": true});
    let (status, _) = pages
        .ask(&me, "PUT", "/api/companion", "es8", change.clone())
        .await;
    assert_eq!(status, StatusCode::OK);
    let cars = pages.companions(&me).await;
    assert_eq!(
        (&cars[0]["name"], &cars[0]["hidden"]),
        (&json!("我的 ES8"), &json!(true))
    );
    let (status, _) = pages.ask(&me, "PUT", "/api/companion", "es9", change).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a car of the account keeps NIO's name"
    );
}

#[tokio::test]
async fn a_visitor_sees_a_sold_car_only_when_it_is_shared() {
    let pages = Pages::new();
    let me = pages.sign_in(ADMIN).await;
    let keys = ["es9", "es8"].map(|car| vehicle_key("me", car));
    for (name, cars, expected) in [("爸爸", &keys[..1], 0), ("妈妈", &keys[..], 1)] {
        let password = format!("password-{name}");
        let visitor = json!({"name": name, "level": "all", "cars": cars, "accounts": [], "password": password});
        let (status, _) = pages
            .ask(&me, "POST", "/api/visitors", "es9", visitor)
            .await;
        assert_eq!(status, StatusCode::OK);
        let who = pages.sign_in(&password).await;
        assert_eq!(pages.companions(&who).await.len(), expected, "{name}");
        let (status, _) = pages
            .ask(&who, "GET", "/api/drives", "es8", Value::Null)
            .await;
        assert_eq!(status == StatusCode::OK, expected == 1, "{name}");
        let (status, _) = pages
            .ask(&who, "GET", "/api/backup", "es8", Value::Null)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}");
        let (status, _) = pages
            .ask(
                &who,
                "PUT",
                "/api/companion",
                "es8",
                json!({"hidden": true}),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}");
    }
}

#[tokio::test]
async fn a_car_that_is_not_in_the_account_can_be_left_out_of_the_totals() {
    let pages = Pages::new();
    let me = pages.sign_in(ADMIN).await;
    let all = "/api/statistics?vehicles=all";
    let (_, body) = pages.ask(&me, "GET", all, "es9", Value::Null).await;
    let cars = body["vehicles"].as_array().unwrap();
    assert_eq!(cars.len(), 2);
    assert_eq!(
        (&cars[0]["listed"], &cars[0]["key"]),
        (&Value::Null, &Value::Null)
    );
    let key = json!(vehicle_key("me", "es8"));
    assert_eq!((&cars[1]["listed"], &cars[1]["key"]), (&json!(false), &key));
    assert_eq!(cars[1]["leftOut"], false);

    for (change, expected) in [
        (json!({"leftOut": true}), true),
        // The other settings do not touch it.
        (json!({"name": "我的 ES8", "hidden": true}), true),
        (json!({"leftOut": false}), false),
    ] {
        let (status, _) = pages
            .ask(&me, "PUT", "/api/companion", "es8", change.clone())
            .await;
        assert_eq!(status, StatusCode::OK);
        for path in [all, "/api/swap-archive?vehicles=all"] {
            let (_, body) = pages.ask(&me, "GET", path, "es9", Value::Null).await;
            assert_eq!(body["vehicles"][1]["leftOut"], expected, "{path} {change}");
        }
    }
}

#[tokio::test]
async fn a_car_found_a_moment_ago_can_be_left_out_at_once() {
    let pages = Pages::new();
    let me = pages.sign_in(ADMIN).await;
    assert_eq!(pages.companions(&me).await.len(), 1);
    // An order for somebody else's car arrives after the page asked which cars there are.
    let store = Store::open_file(&pages.root.join("nio-mate.db")).unwrap();
    let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, cost,
            created_at, updated_at) VALUES ('f', 'me', 'friend', 'swap', 'swap_order', ?1, 80, 0, 0)";
    store.connection().execute(sql, [AT]).unwrap();
    let all = "/api/statistics?vehicles=all";
    let (_, body) = pages.ask(&me, "GET", all, "es9", Value::Null).await;
    assert_eq!(body["vehicles"].as_array().unwrap().len(), 3);
    let change = json!({"leftOut": true});
    let (status, _) = pages
        .ask(&me, "PUT", "/api/companion", "friend", change)
        .await;
    assert_eq!(status, StatusCode::OK);
}
