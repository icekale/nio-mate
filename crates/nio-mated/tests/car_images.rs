use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use nio_api::{build_state, router, SessionCore, StoreWorkspace};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

macro_rules! call {
    ($a:expr, $m:expr, $u:expr, $k:expr, $b:expr) => {
        call($a, $m, $u, $k, $b).await
    };
}

fn root(name: &str) -> PathBuf {
    let r = std::env::temp_dir().join(format!("nio-car-images-{name}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(r.join("data")).unwrap();
    r
}

async fn call(
    a: &Router,
    m: &str,
    u: &str,
    k: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut b = Request::builder()
        .method(Method::from_bytes(m.as_bytes()).unwrap())
        .uri(u)
        .header("host", "127.0.0.1:17861")
        .header("origin", "http://127.0.0.1:17861");
    if let Some(k) = k {
        b = b.header("x-vehicle", k);
    }
    let r = a
        .clone()
        .oneshot(b.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let (s, h) = (r.status(), r.headers().clone());
    let b = r.into_body().collect().await.unwrap().to_bytes().to_vec();
    (s, h, b)
}

fn j(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap()
}

#[tokio::test]
async fn every_car_in_the_list_shows_its_own_picture() {
    let r = root("car-image");
    let source = "https://cdn-app.nio.com/silver.png";
    let data = r.join("data");
    let store = Store::open_file(&data.join("nio-mate.db")).unwrap();
    let ws = Arc::new(DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p1", "car-1")),
        r.join("config.env"),
        r.join("card-layout.json"),
        data.clone(),
    ));
    let acct: nio_auth::SavedAccount = serde_json::from_value(json!({
        "login": {"token": "t", "expiresAt": null, "userId": "u", "deviceId": "d",
            "profile": "p1", "vehicleId": "car-1",
            "cars": [{"id": "car-1", "name": "A"}, {"id": "car-2", "name": "B", "image": source}]},
        "state": {}, "nextAt": 0, "result": "initial"
    }))
    .unwrap();
    let session = SessionCore::memory(Some(acct));
    let app = router(build_state(session, "", ws, r.join("web"), data));
    let dir = r.join("profiles/p1/car-2");
    std::fs::create_dir_all(&dir).unwrap();
    let version = nio_auth::image_version(source);
    std::fs::write(dir.join(format!("car-image-{version}-small.webp")), b"B").unwrap();

    let (_, _, b) = call!(&app, "GET", "/api/session", None, vec![]);
    let cars = &j(&b)["session"]["vehicles"];
    assert_eq!(cars[0].get("image"), None);
    // car-2 is not the selected car, and an <img> cannot send X-Vehicle.
    let uri = format!("{}&size=small", cars[1]["image"].as_str().unwrap());
    let (s, h, b) = call!(&app, "GET", &uri, None, vec![]);
    assert_eq!((s, b.as_slice()), (StatusCode::OK, b"B".as_slice()));
    assert_eq!(h["content-type"], "image/webp");
    let other = format!("/api/car-images/{}", nio_auth::vehicle_key("p2", "car-2"));
    let (s, _, _) = call!(&app, "GET", &other, None, vec![]);
    assert_eq!(s, StatusCode::NOT_FOUND);
    std::fs::remove_dir_all(r).unwrap();
}
