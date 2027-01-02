//! Several accounts and brands signed in at once.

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

/// Answers with the account and car a request was for.
struct Echo;

impl WorkspaceHandler for Echo {
    fn serve(
        &self,
        request: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        let scope = request.scope.unwrap();
        let body =
            json!({"profile": scope.profile, "car": scope.vehicle_id, "settings": scope.settings});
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

struct Pages {
    app: axum::Router,
    state: Arc<AppState>,
    root: PathBuf,
}

impl Pages {
    fn new(accounts: Vec<SavedAccount>) -> Self {
        let root = std::env::temp_dir().join(format!("nio-accounts-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        let mut session = SessionCore::memory(None);
        for account in accounts {
            session.persist(Some(account)).unwrap();
        }
        let state = build_state(session, "", Arc::new(Echo), &root, &root);
        let app = router(state.clone());
        Self { app, state, root }
    }

    /// The answer and the car the browser remembers from now on.
    async fn ask(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, Value, Option<String>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("x-dash", "1");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let cookie = response.headers().get("set-cookie");
        let cookie = cookie.map(|value| value.to_str().unwrap().split(';').next().unwrap().into());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body, cookie)
    }

    async fn shown(&self, cookie: &str) -> Value {
        let (_, body, _) = self
            .ask("GET", "/api/session", &[("cookie", cookie)], "")
            .await;
        let cars = body["session"]["vehicles"].as_array().unwrap();
        cars.iter().find(|car| car["selected"] == true).unwrap()["id"].clone()
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn cars_of_every_account_are_in_one_list_and_each_device_looks_at_its_own() {
    let pages = Pages::new(vec![
        account("me", Brand::Nio, &["es9", "et7"]),
        account("me", Brand::Onvo, &["l90"]),
        // The family's login can see the ES9 too.
        account("family", Brand::Nio, &["es9", "et5"]),
    ]);
    let (_, body, phone) = pages.ask("GET", "/api/session", &[], "").await;
    let cars = body["session"]["vehicles"].as_array().unwrap();
    let ids: Vec<_> = cars.iter().map(|car| car["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["es9", "et7", "l90", "et5"],
        "the shared car is listed once"
    );
    assert_eq!(cars[2]["brand"], "onvo");
    assert_eq!(body["accounts"].as_array().unwrap().len(), 3);
    assert_eq!(body["accounts"][0]["title"], "蔚来 · 1");
    let phone = phone.expect("the phone remembers its car");

    // The laptop switches to the ONVO car; the phone keeps showing the ES9.
    let l90 = vehicle_key("me", "l90");
    let (status, _, laptop) = pages
        .ask("POST", "/api/select", &[("x-vehicle", &l90)], "")
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(pages.shown(&laptop.unwrap()).await, "l90");
    assert_eq!(pages.shown(&phone).await, "es9");

    // Pages of both cars get their data at the same time, without switching.
    for (profile, car) in [("me", "es9"), ("me", "l90"), ("family", "et5")] {
        let key = vehicle_key(profile, car);
        let (status, body, _) = pages
            .ask("GET", "/api/drives", &[("x-vehicle", &key)], "")
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (&body["profile"], &body["car"]),
            (&json!(profile), &json!(car))
        );
        assert_eq!(
            body["settings"], "me",
            "all accounts share the settings of the first"
        );
    }
    // Check-ins exist only for NIO accounts, also while an ONVO car is shown.
    let (_, body, _) = pages
        .ask("GET", "/api/welfare", &[("x-vehicle", &l90)], "")
        .await;
    assert_eq!(body["car"], "es9");
    let gone = vehicle_key("me", "sold");
    let (status, _, _) = pages
        .ask("GET", "/api/drives", &[("x-vehicle", &gone)], "")
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_records_stay_open_after_the_login_has_ended_or_the_account_was_unbound() {
    let mut ended = account("me", Brand::Nio, &["es9"]);
    let (token, user) = (ended.login.token.clone(), ended.login.user_id.clone());
    ended.result = nio_auth::AccountResult::Reauth;
    let pages = Pages::new(vec![ended]);
    let (_, body, _) = pages.ask("GET", "/api/session", &[], "").await;
    let car = &body["session"]["vehicles"][0];
    assert_eq!((&car["id"], &car["expired"]), (&json!("es9"), &json!(true)));

    let key = vehicle_key("me", "es9");
    let es9 = [("x-vehicle", key.as_str())];
    let (status, body, _) = pages.ask("GET", "/api/drives", &es9, "").await;
    assert_eq!((status, &body["car"]), (StatusCode::OK, &json!("es9")));
    // Notes and names are kept here too; only what NIO has to answer is refused.
    let (status, ..) = pages.ask("PUT", "/api/drives/labels", &es9, "{}").await;
    assert_eq!(status, StatusCode::OK);
    for path in ["/api/fetch-now", "/api/verify"] {
        let (status, ..) = pages.ask("POST", path, &es9, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }

    // An older app sends no body. The login is gone from the disk, the car and its records stay.
    let (_, body, _) = pages.ask("POST", "/api/logout", &es9, "").await;
    assert_eq!(body["session"]["unbound"], true);
    let car = &body["session"]["vehicles"][0];
    assert_eq!((&car["id"], &car["unbound"]), (&json!("es9"), &json!(true)));
    let saved = json!(pages.state.core.lock().unwrap().session.accounts()).to_string();
    assert!(!saved.contains(&token) && !saved.contains(&user), "{saved}");
    let (status, ..) = pages.ask("GET", "/api/drives", &es9, "").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body, _) = pages.ask("POST", "/api/fetch-now", &es9, "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].as_str().unwrap().contains("解除绑定"));
    let (status, ..) = pages.ask("POST", "/api/renew", &es9, "").await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "there is nothing to check"
    );

    // Taken off the list, nothing of it is shown any more.
    pages
        .ask("POST", "/api/logout", &es9, r#"{"forget":true}"#)
        .await;
    let (status, ..) = pages.ask("GET", "/api/drives", &es9, "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn one_account_can_expire_be_named_or_leave_without_touching_the_others() {
    let mut onvo = account("me", Brand::Onvo, &["l90"]);
    onvo.result = nio_auth::AccountResult::Reauth;
    let pages = Pages::new(vec![onvo, account("family", Brand::Nio, &["et5"])]);
    let (_, body, _) = pages.ask("GET", "/api/session", &[], "").await;
    let results = [0, 1].map(|i| body["accounts"][i]["result"].clone());
    assert_eq!(results, [json!("reauth"), json!("initial")]);
    // The one that works is shown, not a page that asks to sign in.
    assert_eq!(body["session"]["result"], "initial");
    let cars = body["session"]["vehicles"].as_array().unwrap();
    let shown: Vec<_> = cars
        .iter()
        .map(|car| (&car["id"], &car["selected"]))
        .collect();
    let expected = [("l90", false), ("et5", true)].map(|(id, on)| (json!(id), json!(on)));
    assert_eq!(shown, expected.each_ref().map(|(id, on)| (id, on)));

    let key = body["accounts"][1]["key"].as_str().unwrap().to_string();
    let named = [("x-account", key.as_str())];
    let name = r#"{"name":" 家人 "}"#;
    let (status, body, _) = pages.ask("POST", "/api/account-name", &named, name).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["accounts"][1]["title"], "家人");

    let expired = body["accounts"][0]["key"].as_str().unwrap().to_string();
    let (_, body, _) = pages
        .ask(
            "POST",
            "/api/logout",
            &[("x-account", &expired)],
            r#"{"forget":true}"#,
        )
        .await;
    assert_eq!(body["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(body["session"]["vehicles"][0]["id"], "et5");
    // The settings stay where they are when the first account leaves.
    let core = pages.state.core.lock().unwrap();
    assert_eq!(core.session.settings_profile(), Some("me"));
}

/// Settles it as the database does: whoever is listed with a car first keeps its records for good.
fn keep_records(pages: &Pages) {
    let known = std::sync::Mutex::new(Keepers::new());
    let settle: SettleKeepers = Arc::new(move |_, listed, _| {
        let mut known = known.lock().unwrap();
        for (profile, car) in listed {
            known.entry(car.clone()).or_insert(profile.clone());
        }
        Ok(known.clone())
    });
    let mut core = pages.state.core.lock().unwrap();
    core.session.keep_records_with(settle);
}

#[tokio::test]
async fn a_car_goes_on_with_another_account_that_has_it_and_keeps_its_records_and_key() {
    let mine = account("me", Brand::Nio, &["es6"]);
    let family = account("family", Brand::Nio, &["es6"]);
    let (me, other) = (mine.login.account_key(), family.login.account_key());
    let pages = Pages::new(vec![mine, family]);
    keep_records(&pages);
    let key = vehicle_key("me", "es6");
    let reader = || {
        let core = pages.state.core.lock().unwrap();
        let login = core.session.login_of_car("es6");
        login.map(|login| login.account_key())
    };
    assert_eq!(reader(), Some(me.clone()), "added first");

    // Its login ends: the car is not paused, and everything about it is where it was.
    let end = |ended: bool| {
        let mut core = pages.state.core.lock().unwrap();
        core.session.update(&me, |account| {
            account.result = match ended {
                true => nio_auth::AccountResult::Reauth,
                false => nio_auth::AccountResult::Initial,
            };
        });
    };
    end(true);
    assert_eq!(reader(), Some(other.clone()));
    let (_, body, _) = pages.ask("GET", "/api/session", &[], "").await;
    let cars = body["session"]["vehicles"].as_array().unwrap();
    assert_eq!(cars.len(), 1);
    assert_eq!(
        (&cars[0]["key"], &cars[0]["expired"]),
        (&json!(key), &Value::Null)
    );
    assert_eq!(cars[0]["account"], other);
    let es6 = [("x-vehicle", key.as_str())];
    let (status, body, _) = pages.ask("GET", "/api/drives", &es6, "").await;
    assert_eq!((status, &body["profile"]), (StatusCode::OK, &json!("me")));
    // A member of the family who may see the car still does.
    let rights: nio_auth::Rights = serde_json::from_value(json!({
        "name": "妈妈", "level": "all", "cars": [key], "accounts": [],
    }))
    .unwrap();
    {
        let core = pages.state.core.lock().unwrap();
        let seen = core.session.seen_by(&rights);
        assert_eq!(seen.garage().len(), 1);
        assert!(seen.login_by_key(&key).is_some());
    }

    // Signed in again, the first one reads it as before.
    end(false);
    assert_eq!(reader(), Some(me));
}

/// Another car that reads well says nothing about this one, but it does show that the network works.
#[test]
fn a_failed_refresh_is_over_when_the_same_car_or_the_network_is_back() {
    let mut core = nio_api::SessionCore::memory(None);
    let read = |core: &mut nio_api::SessionCore, car: &str| {
        core.set_reading("p1", car, serde_json::json!({}));
        core.notice.clone()
    };
    let this = nio_auth::vehicle_key("p1", "this");
    core.refresh_failed("车况更新失败：HTTP 500".into(), Some(this));
    assert_eq!(read(&mut core, "other"), "车况更新失败：HTTP 500");
    assert_eq!(read(&mut core, "this"), "");

    core.refresh_failed("车况更新失败：连不上".into(), None);
    assert_eq!(read(&mut core, "other"), "");

    // Something else was said since.
    core.refresh_failed("车况更新失败：连不上".into(), None);
    core.notice = "无法保存会话：磁盘已满".into();
    assert_eq!(read(&mut core, "this"), "无法保存会话：磁盘已满");
}
