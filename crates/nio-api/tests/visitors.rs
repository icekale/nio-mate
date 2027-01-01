//! People the administrator lets in, and what each of them gets to see.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_auth::{vehicle_key, Brand, NioCar, SavedAccount};
use serde_json::{json, Value};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tower::ServiceExt;

const ADMIN: &str = "the-administrator";

/// Answers every question with everything it could hold.
struct Full;

impl WorkspaceHandler for Full {
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        let scope = request.scope.unwrap();
        let garage: Vec<_> = scope.garage.iter().map(|(_, car)| car.id.clone()).collect();
        let body = match request.path.as_str() {
            "/data/vehicle.json" => json!({"data": {
                "checked_in": {"checked": true},
                "position": {"latitude": 1.0},
                "status": {"soc_status": {"soc": 50}, "position_status": {"latitude": 1.0}},
            }}),
            "/data/change.json" => json!({"resultData": {"total": 3, "data": [
                {"orderNo": "1", "vehicleId": "es9"}, {"orderNo": "2", "vehicleId": "et7"}, {"orderNo": "3"},
            ]}}),
            _ => json!({"car": scope.vehicle_id, "garage": garage}),
        };
        Box::pin(async move { WorkspaceResponse::json(200, body) })
    }
}

fn account(profile: &str, brand: Brand, cars: &[&str]) -> SavedAccount {
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let saved = vectors["shapes"]["savedAccount"].clone();
    let mut account: SavedAccount = serde_json::from_value(saved).unwrap();
    account.login.profile = profile.into();
    account.login.brand = brand;
    let car = |id: &&str| NioCar {
        id: id.to_string(),
        name: id.to_string(),
        model: None,
        image: None,
    };
    account.login.cars = cars.iter().map(car).collect();
    account.login.vehicle_id = cars.first().map(|id| id.to_string());
    account
}

struct House {
    app: axum::Router,
    root: PathBuf,
}

impl House {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-visitors-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        Self::open(root)
    }

    fn open(root: PathBuf) -> Self {
        let mut session = SessionCore::memory(None);
        session
            .persist(Some(account("me", Brand::Nio, &["es9", "et7"])))
            .unwrap();
        session
            .persist(Some(account("me", Brand::Onvo, &["l90"])))
            .unwrap();
        let app = router(build_state(session, ADMIN, Arc::new(Full), &root, &root));
        Self { app, root }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> (StatusCode, Value, Option<String>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "nas.example")
            .header("origin", "http://nas.example")
            .header("x-dash", "1");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body)).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let cookie = response.headers().get("set-cookie");
        let cookie = cookie.map(|value| value.to_str().unwrap().split(';').next().unwrap().into());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body, cookie)
    }

    /// The cookie a browser gets for this password.
    async fn enter(&self, password: &str) -> Option<String> {
        let headers = [("content-type", "application/json")];
        let body = json!({"password": password}).to_string();
        self.send("POST", "/auth/login", &headers, body).await.2
    }

    async fn ask(&self, who: &str, path: &str, car: &str) -> (StatusCode, Value) {
        let headers = [("cookie", who), ("x-vehicle", car)];
        let (status, body, _) = self.send("GET", path, &headers, String::new()).await;
        (status, body)
    }

    async fn write(&self, who: &str, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let es9 = vehicle_key("me", "es9");
        let headers = [("cookie", who), ("x-vehicle", es9.as_str())];
        let (status, body, _) = self.send(method, path, &headers, body.to_string()).await;
        (status, body)
    }
}

fn visitor(level: &str, password: &str, cars: &[&str], accounts: &[String]) -> Value {
    let cars: Vec<_> = cars.iter().map(|car| vehicle_key("me", car)).collect();
    json!({"name": level, "level": level, "password": password, "cars": cars, "accounts": accounts})
}

#[tokio::test]
async fn a_visitor_sees_the_ticked_cars_as_far_as_the_level_goes() {
    let house = House::new();
    let admin = house.enter(ADMIN).await.unwrap();
    let (_, body) = house.ask(&admin, "/api/session", "").await;
    assert_eq!(body["access"]["level"], "admin");
    let nio = body["accounts"][0]["key"].as_str().unwrap().to_string();
    for body in [
        visitor("status", "sees-little", &["es9"], &[]),
        visitor("all", "sees-more", &["es9"], &[nio]),
        visitor("operate", "does-things", &["l90"], &[]),
    ] {
        let (status, _) = house.write(&admin, "POST", "/api/visitors", body).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (es9, et7, l90) = (
        vehicle_key("me", "es9"),
        vehicle_key("me", "et7"),
        vehicle_key("me", "l90"),
    );

    // The condition of one car, without where it is.
    let guest = house.enter("sees-little").await.unwrap();
    let (_, body) = house.ask(&guest, "/api/session", "").await;
    assert_eq!(
        body["access"],
        json!({"level": "status", "name": "status", "protected": true})
    );
    let cars = body["session"]["vehicles"].as_array().unwrap();
    assert_eq!((cars.len(), &cars[0]["id"]), (1, &json!("es9")));
    assert_eq!(body["session"]["nioAccount"], Value::Null);
    let (_, body) = house.ask(&guest, "/data/vehicle.json", &es9).await;
    let place_free = json!({"data": {"status": {"soc_status": {"soc": 50}}}});
    assert_eq!(body, place_free);
    for path in [
        "/api/drives",
        "/data/history.json",
        "/api/welfare",
        "/api/config",
        "/api/new",
    ] {
        let (status, _) = house.ask(&guest, path, &es9).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    for car in [&et7, &l90] {
        let (status, _) = house.ask(&guest, "/data/vehicle.json", car).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    // Everything about that car and the account, but nothing to change.
    let family = house.enter("sees-more").await.unwrap();
    let (_, body) = house.ask(&family, "/api/drives", &es9).await;
    assert_eq!(body, json!({"car": "es9", "garage": ["es9"]}));
    let (_, body) = house.ask(&family, "/data/change.json", &es9).await;
    let orders = body["resultData"]["data"].as_array().unwrap();
    let orders: Vec<_> = orders.iter().map(|order| &order["orderNo"]).collect();
    assert_eq!(orders, ["1", "3"], "not the order of the other car");
    let (status, _) = house.ask(&family, "/api/welfare", &es9).await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        "/api/fetch-vehicle",
        "/api/geofences",
        "/api/logout",
        "/api/visitors",
    ] {
        let (status, _) = house.write(&family, "POST", path, json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }

    // Changes records of the car, not the logins and settings.
    let driver = house.enter("does-things").await.unwrap();
    let headers = [("cookie", driver.as_str()), ("x-vehicle", l90.as_str())];
    let add = |path| house.send("POST", path, &headers, "{}".into());
    assert_eq!(add("/api/geofences").await.0, StatusCode::OK);
    for path in ["/api/fetch-checkin", "/api/logout", "/api/login/native"] {
        assert_eq!(add(path).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    std::fs::remove_dir_all(&house.root).unwrap();
}

#[tokio::test]
async fn a_new_password_or_leaving_signs_every_device_of_a_visitor_out() {
    let house = House::new();
    let admin = house.enter(ADMIN).await.unwrap();
    let body = visitor("all", "first-password", &["es9"], &[]);
    let (_, body) = house.write(&admin, "POST", "/api/visitors", body).await;
    assert!(!body.to_string().contains("password"));
    let id = body["visitors"][0]["id"].as_str().unwrap().to_string();
    let taken = visitor("all", "first-password", &["et7"], &[]);
    let (status, _) = house.write(&admin, "POST", "/api/visitors", taken).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "the password tells who it is"
    );

    let phone = house.enter("first-password").await.unwrap();
    let route = format!("/api/visitors/{id}");
    // Other rights apply at once, on the same login.
    let less = visitor("status", "", &["es9"], &[]);
    house.write(&admin, "PUT", &route, less).await;
    let es9 = vehicle_key("me", "es9");
    assert_eq!(
        house.ask(&phone, "/api/drives", &es9).await.0,
        StatusCode::FORBIDDEN
    );
    let changed = visitor("all", "second-password", &["es9"], &[]);
    house.write(&admin, "PUT", &route, changed).await;
    assert_eq!(
        house.ask(&phone, "/api/session", "").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(house.enter("first-password").await, None);

    let phone = house.enter("second-password").await.unwrap();
    let file = std::fs::read_to_string(house.root.join("visitors.json")).unwrap();
    assert!(!file.contains("second-password"));
    // The visitors are still there after a restart.
    let house = House::open(house.root.clone());
    assert_eq!(
        house.ask(&phone, "/api/session", "").await.0,
        StatusCode::OK
    );
    house.write(&admin, "DELETE", &route, Value::Null).await;
    assert_eq!(
        house.ask(&phone, "/api/session", "").await.0,
        StatusCode::UNAUTHORIZED
    );
    std::fs::remove_dir_all(&house.root).unwrap();
}

#[tokio::test]
async fn alerts_reach_only_those_who_may_see_the_car() {
    let house = House::new();
    let admin = house.enter(ADMIN).await.unwrap();
    for body in [
        visitor("status", "sees-little", &["es9"], &[]),
        visitor("all", "sees-more", &["es9", "et7"], &[]),
    ] {
        house.write(&admin, "POST", "/api/visitors", body).await;
    }
    let (es9, et7) = (vehicle_key("me", "es9"), vehicle_key("me", "et7"));
    let notices = json!([
        {"id": 1, "title": "电量偏低", "tag": "vehicle", "cars": [es9], "level": "status"},
        {"id": 2, "title": "到达提醒", "tag": "vehicle", "cars": [es9], "level": "all"},
        {"id": 3, "title": "月报", "tag": "monthly-report", "cars": [es9, et7], "level": "all"},
        {"id": 4, "title": "登录失效", "tag": "session"},
    ]);
    std::fs::write(house.root.join("notices.json"), notices.to_string()).unwrap();
    for (password, heard) in [
        (ADMIN, vec![1, 2, 3, 4]),
        ("sees-more", vec![1, 2, 3]),
        ("sees-little", vec![1]),
    ] {
        let who = house.enter(password).await.unwrap();
        let (_, body) = house.ask(&who, "/api/notifications", "").await;
        let ids = body["items"].as_array().unwrap().iter();
        assert_eq!(
            ids.map(|item| item["id"].clone()).collect::<Vec<_>>(),
            heard
        );
    }
    std::fs::remove_dir_all(&house.root).unwrap();
}

#[tokio::test]
async fn an_administrator_among_the_family_is_not_the_owner() {
    let house = House::new();
    let owner = house.enter(ADMIN).await.unwrap();
    let body = visitor("admin", "family-password", &[], &[]);
    house.write(&owner, "POST", "/api/visitors", body).await;
    let family = house.enter("family-password").await.unwrap();

    // The backup holds the logins of every account.
    let route = "/api/auto-backup";
    let (status, body) = house.ask(&family, route, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"].is_string(), "says why");
    let (status, _) = house.write(&family, "POST", route, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        house.ask(&owner, route, "").await.0,
        StatusCode::NOT_FOUND,
        "asked, and this server has none"
    );

    // Adding somebody tells whether the password is the one of the owner.
    let guess = |who: String, n: usize| {
        let body = visitor("status", &format!("guess-number-{n}"), &["es9"], &[]);
        let house = &house;
        async move { house.write(&who, "POST", "/api/visitors", body).await.0 }
    };
    let body = visitor("admin", "second-password", &[], &[]);
    house.write(&family, "POST", "/api/visitors", body).await;
    let mut guessed = 1;
    while guess(family.clone(), guessed).await == StatusCode::OK {
        guessed += 1;
        assert!(guessed < 20, "never stops");
    }
    assert_eq!(guessed, 10);
    let body = visitor("status", ADMIN, &["es9"], &[]);
    let (status, _) = house.write(&family, "POST", "/api/visitors", body).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // Neither does it start again as somebody they just added.
    let second = house.enter("second-password").await.unwrap();
    assert_eq!(guess(second, 40).await, StatusCode::TOO_MANY_REQUESTS);
    // The owner does not have to wait for that, and a form that is refused anyway tells nothing.
    for _ in 0..12 {
        let short = visitor("status", "short", &["es9"], &[]);
        let (status, _) = house.write(&owner, "POST", "/api/visitors", short).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(guess(owner, 30).await, StatusCode::OK);
    assert!(house.enter(ADMIN).await.is_some());
}
