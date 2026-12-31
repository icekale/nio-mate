//! Settings of a version that kept them with the account that was added first.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_auth::{derive_profile, DockerAccountStore, SavedAccount, SavedAccounts};
use nio_mated::{build_daemon_state, DaemonConfig};
use serde_json::{json, Value};
use std::path::Path;
use tower::ServiceExt;

fn account(user: &str) -> SavedAccount {
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let saved = vectors["shapes"]["savedAccount"].clone();
    let mut account: SavedAccount = serde_json::from_value(saved).unwrap();
    account.login.user_id = user.into();
    account.login.profile = derive_profile(user);
    let car = json!([{"id": format!("car-of-{user}"), "name": user}]);
    account.login.cars = serde_json::from_value(car).unwrap();
    account.login.vehicle_id = Some(format!("car-of-{user}"));
    account
}

fn config(root: &Path) -> DaemonConfig {
    DaemonConfig {
        port: 17861,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: "default".into(),
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
    }
}

/// Whether it checks in by itself, and how often it reads: a switch and a setting.
async fn shown(state: &std::sync::Arc<nio_api::AppState>, of: &SavedAccount) -> [Value; 2] {
    let login = &of.login;
    let car = login.vehicle_id.as_deref().unwrap();
    let request = Request::builder()
        .uri("/api/config")
        .header("host", "127.0.0.1:17861")
        .header("x-vehicle", nio_auth::vehicle_key(&login.profile, car))
        .header("x-account", login.account_key());
    let app = nio_api::router(state.clone());
    let answer = app.oneshot(request.body(Body::empty()).unwrap()).await;
    let bytes = answer.unwrap().into_body().collect().await.unwrap();
    let body: Value = serde_json::from_slice(&bytes.to_bytes()).unwrap();
    ["NIO_CHECKIN_AUTO", "NIO_VEHICLE_POLL_DAY_SEC"].map(|key| body["vehicle"][key].clone())
}

#[tokio::test]
async fn the_settings_stay_with_the_owner_whatever_accounts_come_and_go() {
    let root = std::env::temp_dir().join(format!("nio-settings-{}", nio_auth::random_uuid()));
    let (me, family, later) = (account("me"), account("family"), account("later"));
    let file = |of: &SavedAccount, name: &str| {
        let dir = root.join("data/profiles").join(&of.login.profile);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    };
    let old =
        "# mine\nNIO_CHECKIN_AUTO=1\nNIO_VEHICLE_POLL_DAY_SEC=1234\nNIO_MQTT_PASSWORD='a b'\n";
    std::fs::write(file(&me, "config.env"), old).unwrap();
    // From the time when it was not the first one.
    std::fs::write(file(&me, "account.env"), "NIO_CHECKIN_AUTO=0\n").unwrap();
    std::fs::write(file(&family, "account.env"), "NIO_CHECKIN_AUTO=0\n").unwrap();
    let store =
        DockerAccountStore::open(root.join("data/session.enc"), root.join("keys/session.key"));
    let accounts = SavedAccounts::new(&[me.clone(), family.clone()], None);
    store.unwrap().write_all(&accounts).unwrap();

    let state = build_daemon_state(&config(&root)).unwrap();
    assert_eq!(shown(&state, &me).await, [json!("1"), json!("1234")]);
    assert_eq!(shown(&state, &family).await, [json!("0"), json!("1234")]);
    let settings = std::fs::read_to_string(root.join("data/settings.env")).unwrap();
    let rest = "# mine\nNIO_VEHICLE_POLL_DAY_SEC=1234\nNIO_MQTT_PASSWORD='a b'\n";
    assert_eq!(settings, rest);
    let kept = std::fs::read_to_string(file(&me, "config.env")).unwrap();
    assert_eq!(kept, old, "for whoever goes back to the earlier version");

    // Everybody leaves and somebody else comes: the settings are still there, the switches are not.
    {
        let session = &mut state.core.lock().unwrap().session;
        session.remove(&me.login.account_key()).unwrap();
        session.remove(&family.login.account_key()).unwrap();
        session.persist(Some(later.clone())).unwrap();
    }
    assert_eq!(shown(&state, &later).await, [json!(""), json!("1234")]);
    drop(state);
    let state = build_daemon_state(&config(&root)).unwrap();
    assert_eq!(shown(&state, &later).await, [json!(""), json!("1234")]);
    std::fs::remove_dir_all(root).unwrap();
}
