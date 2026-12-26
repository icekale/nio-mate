use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use nio_api::{build_state, router, SessionCore, StoreWorkspace};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

const PNG: [u8; 16] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0,
];
const JPG: [u8; 8] = [0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0];

macro_rules! call {
    ($a:expr, $m:expr, $u:expr, $k:expr, $b:expr) => {
        call($a, $m, $u, $k, $b).await
    };
}

fn root(name: &str) -> PathBuf {
    let r = std::env::temp_dir().join(format!("nio-photos-{name}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(r.join("data")).unwrap();
    r
}

fn app(r: &Path, profile: &str, vehicle: &str) -> Router {
    let data = r.join("data");
    let store = Store::open_file(&data.join("nio-mate.db")).unwrap();
    let ws = Arc::new(DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, profile, vehicle)),
        r.join("profiles").join(profile).join("config.env"),
        r.join("card-layout.json"),
        data.clone(),
    ));
    let acct: nio_auth::SavedAccount = serde_json::from_value(json!({
        "login": {"token": "t", "expiresAt": 1_900_000_000_000i64, "userId": "u",
            "deviceId": "d", "profile": profile, "vehicleId": vehicle,
            "cars": [{"id": "car-1", "name": "A"}, {"id": "car-2", "name": "B"}]},
        "state": {}, "nextAt": 0, "result": "initial"
    }))
    .unwrap();
    router(build_state(
        SessionCore::memory(Some(acct)),
        "",
        ws,
        r.join("web"),
        data,
    ))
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
fn blank() -> Value {
    json!({"side": null, "front45": null, "rear45": null, "front": null, "rear": null})
}
fn err(e: &str) -> Value {
    json!({"ok": false, "error": e})
}

#[tokio::test]
async fn vehicle_photos_flow_and_limits() {
    let r = root("flow");
    let app = app(&r, "p1", "car-1");
    let k = nio_auth::vehicle_key("p1", "car-1");
    let dir = r.join("profiles/p1/car-1/vehicle-photos");

    let (s, _, b) = call!(&app, "GET", "/api/vehicle-photos", Some(&k), vec![]);
    assert_eq!(
        (s, j(&b)),
        (StatusCode::OK, json!({"ok": true, "photos": blank()}))
    );
    let (s, _, b) = call!(&app, "GET", "/api/vehicle-photos/side", Some(&k), vec![]);
    assert_eq!((s, j(&b)), (StatusCode::NOT_FOUND, err("not_found")));
    let (s, _, b) = call!(&app, "GET", "/api/vehicle-photos/top", Some(&k), vec![]);
    assert_eq!((s, j(&b)), (StatusCode::NOT_FOUND, err("unknown_angle")));
    let (s, _, b) = call!(
        &app,
        "PUT",
        "/api/vehicle-photos/side",
        Some(&k),
        b"no".to_vec()
    );
    assert_eq!(
        (s, j(&b)),
        (StatusCode::BAD_REQUEST, err("只支持 PNG / JPG / WebP"))
    );

    let (s, _, b) = call!(
        &app,
        "PUT",
        "/api/vehicle-photos/side",
        Some(&k),
        PNG.to_vec()
    );
    assert_eq!(
        (s, j(&b)["photos"]["side"].is_i64()),
        (StatusCode::OK, true)
    );
    assert!(dir.join("side.png").exists());
    let uri = format!("/api/vehicle-photos/side?vehicle={k}");
    let (s, h, b) = call!(&app, "GET", &uri, None, vec![]);
    assert_eq!(
        (s, h["content-type"].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    assert_eq!(b, PNG);

    let (s, _, b) = call!(
        &app,
        "PUT",
        "/api/vehicle-photos/side",
        Some(&k),
        JPG.to_vec()
    );
    assert_eq!(
        (s, j(&b)["photos"]["side"].is_i64()),
        (StatusCode::OK, true)
    );
    assert!(!dir.join("side.png").exists() && dir.join("side.jpg").exists());
    let (s, h, b) = call!(&app, "GET", "/api/vehicle-photos/side", Some(&k), vec![]);
    assert_eq!(h["content-type"], "image/jpeg");
    assert_eq!((s, b.as_slice()), (StatusCode::OK, JPG.as_slice()));

    let (s, _, b) = call!(&app, "POST", "/api/vehicle-photos/side", Some(&k), vec![]);
    assert_eq!(
        (s, j(&b)),
        (StatusCode::METHOD_NOT_ALLOWED, err("method_not_allowed"))
    );
    let (s, _, b) = call!(&app, "DELETE", "/api/vehicle-photos/side", Some(&k), vec![]);
    assert_eq!(
        (s, j(&b)),
        (StatusCode::OK, json!({"ok": true, "photos": blank()}))
    );
    assert!(!dir.join("side.jpg").exists());

    let (s, _, _) = call!(&app, "GET", "/api/vehicle-photos", None, vec![]);
    assert_eq!(s, StatusCode::CONFLICT);
    let big = vec![0u8; 12 * 1024 * 1024 + 1];
    let (s, _, b) = call!(&app, "PUT", "/api/vehicle-photos/side", Some(&k), big);
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(j(&b)["error"].as_str().unwrap().contains("12 MB"));
    std::fs::remove_dir_all(r).unwrap();
}

#[tokio::test]
async fn photos_are_isolated_by_profile_and_vehicle() {
    let r = root("scope");
    let alice_car1 = app(&r, "alice", "car-1");
    let alice_car2 = app(&r, "alice", "car-2");
    let bob_car1 = app(&r, "bob", "car-1");
    let k = nio_auth::vehicle_key("alice", "car-1");
    let (s, _, _) = call!(
        &alice_car1,
        "PUT",
        "/api/vehicle-photos/front",
        Some(&k),
        PNG.to_vec()
    );
    assert_eq!(s, StatusCode::OK);
    assert!(r
        .join("profiles/alice/car-1/vehicle-photos/front.png")
        .exists());
    for (a, profile, vehicle) in [(&alice_car2, "alice", "car-2"), (&bob_car1, "bob", "car-1")] {
        let other = nio_auth::vehicle_key(profile, vehicle);
        let (s, _, b) = call!(a, "GET", "/api/vehicle-photos", Some(&other), vec![]);
        assert_eq!(
            (s, j(&b)),
            (StatusCode::OK, json!({"ok": true, "photos": blank()}))
        );
        let (s, _, b) = call!(a, "GET", "/api/vehicle-photos/front", Some(&other), vec![]);
        assert_eq!((s, j(&b)), (StatusCode::NOT_FOUND, err("not_found")));
    }
    std::fs::remove_dir_all(r).unwrap();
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
