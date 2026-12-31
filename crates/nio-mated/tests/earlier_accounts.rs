//! Records of accounts that are not listed any more: shown again, or deleted without a trace.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use nio_auth::{derive_profile, vehicle_key, DockerAccountStore, SavedAccount, SavedAccounts};
use nio_mated::{build_daemon_state, DaemonConfig};
use nio_store::companions::ListedCar;
use nio_store::trip_answers::TripAnswers;
use nio_store::{Connection, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tower::ServiceExt;

const AT: i64 = 1_767_196_800_000;

fn account(user: &str, brand: &str, car: &str) -> SavedAccount {
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let mut saved = vectors["shapes"]["savedAccount"].clone();
    saved["login"]["brand"] = json!(brand);
    saved["login"]["userId"] = json!(user);
    saved["login"]["profile"] = json!(derive_profile(user));
    saved["login"]["cars"] = json!([{"id": car, "name": car}]);
    saved["login"]["vehicleId"] = json!(car);
    serde_json::from_value(saved).unwrap()
}

struct Installation {
    app: axum::Router,
    root: PathBuf,
    store: Store,
}

impl Installation {
    /// Only these accounts are listed; the records come from `record`.
    fn new(accounts: &[SavedAccount], record: impl Fn(&Path, &Store)) -> Self {
        let root = std::env::temp_dir().join(format!("nio-earlier-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&root.join("data/data")).unwrap();
        let login =
            DockerAccountStore::open(root.join("data/session.enc"), root.join("keys/session.key"));
        let saved = SavedAccounts::new(accounts, None);
        login.unwrap().write_all(&saved).unwrap();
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
        let app = nio_api::router(build_daemon_state(&config).unwrap());
        // Not before: at the start the trips are worked out again from the positions.
        record(&root.join("data"), &store);
        Self { app, root, store }
    }

    async fn ask(&self, method: &str, path: &str, car: &str, body: Value) -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("x-vehicle", car)
            .body(Body::from(body.to_string()))
            .unwrap();
        let answer = self.app.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// Unbinds an account and takes it off the list, as the owner does it.
    async fn forget(&self, user: &str) {
        let (_, session) = self.ask("GET", "/api/session", "", Value::Null).await;
        let key = account(user, "nio", "").login.account_key();
        assert!(session["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["key"] == key));
        let request = Request::builder()
            .method("POST")
            .uri("/api/logout")
            .header("host", "127.0.0.1:17861")
            .header("origin", "http://127.0.0.1:17861")
            .header("x-dash", "1")
            .header("x-account", key)
            .body(Body::from(json!({"forget": true}).to_string()))
            .unwrap();
        let answer = self.app.clone().oneshot(request).await.unwrap();
        assert_eq!(answer.status().as_u16(), 202);
    }

    /// Everything kept about one car, wherever it is.
    fn about(&self, car: &str) -> Vec<(String, String)> {
        let answers = TripAnswers::beside(&self.store).unwrap();
        let mut found = Vec::new();
        for conn in [self.store.connection(), answers.connection()] {
            for (table, columns) in tables(conn) {
                let by_car = columns.iter().any(|(name, _)| name == "vehicle_id");
                let whose = match by_car {
                    true => "vehicle_id",
                    false if table == "orders" => "json ->> '$.vehicleId'",
                    false => continue,
                };
                let all: Vec<_> = columns
                    .iter()
                    .map(|(name, _)| format!("quote({name})"))
                    .collect();
                let sql = format!(
                    "SELECT {} FROM {table} WHERE {whose} = ?1",
                    all.join(" || ',' || ")
                );
                let mut stmt = conn.prepare(&sql).unwrap();
                let rows = stmt
                    .query_map([car], |row| row.get::<_, String>(0))
                    .unwrap();
                found.extend(rows.map(|row| (table.clone(), row.unwrap())));
            }
        }
        found.sort();
        found
    }

    async fn earlier(&self) -> Vec<Value> {
        let (status, body) = self
            .ask("GET", "/api/earlier-accounts", "", Value::Null)
            .await;
        assert_eq!(status, 200);
        body["accounts"].as_array().unwrap().clone()
    }

    /// How many rows of this person each table has, in both databases.
    fn rows(&self, user: &str) -> Vec<(String, i64)> {
        let answers = TripAnswers::beside(&self.store).unwrap();
        let answers = answers.connection();
        let mut found = Vec::new();
        for conn in [self.store.connection(), answers] {
            for (table, _) in tables(conn) {
                let sql = format!("SELECT COUNT(*) FROM {table} WHERE profile = ?1");
                let rows = conn.query_row(&sql, [derive_profile(user)], |row| row.get(0));
                found.push((table, rows.unwrap()));
            }
        }
        found
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The tables with rows of an account, each with its columns.
fn tables(conn: &Connection) -> Vec<(String, Vec<(String, String)>)> {
    let read = |sql: &str| -> Vec<(String, String)> {
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    };
    let names = read("SELECT name, type FROM sqlite_master WHERE type = 'table'");
    let all = names.into_iter().map(|(table, _)| {
        let columns = format!("SELECT name, type FROM pragma_table_info('{table}')");
        (table, read(&columns))
    });
    all.filter(|(_, columns)| columns.iter().any(|(name, _)| name == "profile"))
        .collect()
}

/// One row about this car in every table that has any of an account, and its files.
fn fill(data: &Path, store: &Store, user: &str, brand: &str, car: &str) {
    let profile = derive_profile(user);
    let answers = TripAnswers::beside(store).unwrap();
    for conn in [store.connection(), answers.connection()] {
        for (table, columns) in tables(conn) {
            let values = columns.iter().map(|(name, kind)| match name.as_str() {
                "profile" | "account" => format!("'{profile}'"),
                "vehicle_id" => format!("'{car}'"),
                "json" => format!("'{{\"vehicleId\":\"{car}\"}}'"),
                "kind" => "'charge'".to_string(),
                "energy_source" | "cost_source" => "'none'".to_string(),
                "source" => "'positions'".to_string(),
                "confidence" => "'high'".to_string(),
                "start_at" | "sampled_at" => AT.to_string(),
                "end_at" => (AT + 60_000).to_string(),
                "reading" | "route" | "details" | "answer" => "NULL".to_string(),
                _ if kind == "TEXT" => format!("'{user}-{car}'"),
                _ => "1".to_string(),
            });
            let values: Vec<_> = values.collect();
            // The service has settled where the records of a listed car are when it started.
            let how = match table.as_str() {
                "record_keepers" => "INSERT OR IGNORE",
                _ => "INSERT",
            };
            let sql = format!("{how} INTO {table} VALUES ({})", values.join(", "));
            conn.execute(&sql, []).unwrap();
        }
    }
    let listed = ListedCar {
        id: car.into(),
        name: format!("{user} 的 {car}"),
        model: None,
        image: None,
    };
    store
        .remember_cars(&profile, brand, &[listed], false, AT)
        .unwrap();
    let own = data.join("profiles").join(&profile);
    std::fs::create_dir_all(own.join(car).join("vehicle-photos")).unwrap();
    for file in [
        "card-layout.json",
        &format!("{car}/vehicle-photos/left.jpg"),
    ] {
        std::fs::write(own.join(file), "{}").unwrap();
    }
}

#[tokio::test]
async fn deleting_an_earlier_account_leaves_nothing_of_it_and_everything_else() {
    let me = account("me", "nio", "es9");
    let place = Installation::new(&[me], |data, store| {
        fill(data, store, "me", "nio", "es9");
        fill(data, store, "me", "onvo", "l90");
        fill(data, store, "ex", "nio", "et5");
        let about = |user: &str, car: &str| json!([vehicle_key(&derive_profile(user), car)]);
        let notices = json!([
            {"id": 1, "title": "et5", "cars": about("ex", "et5")},
            {"id": 2, "title": "es9", "cars": about("me", "es9")}, {"id": 3, "title": "all"},
        ]);
        std::fs::write(data.join("data/notices.json"), notices.to_string()).unwrap();
    });
    let rows = place.rows("ex");
    assert!(rows.len() > 18, "{rows:?}");
    assert!(rows.iter().all(|(_, count)| *count > 0), "{rows:?}");

    // One person, two brands: only the ONVO car is without an account.
    let earlier = place.earlier().await;
    let cars = |account: &Value| account["cars"].as_array().unwrap().len();
    let shared: Vec<_> = earlier.iter().map(|a| (&a["shared"], cars(a))).collect();
    assert_eq!(earlier.len(), 2);
    assert!(shared.contains(&(&json!(true), 1)) && shared.contains(&(&json!(false), 1)));
    let find = |shared: bool| {
        let found = earlier.iter().find(|a| a["shared"] == shared);
        found.unwrap()["key"].as_str().unwrap().to_string()
    };

    let path = format!("/api/earlier-accounts/{}", find(false));
    let before = place.rows("me");
    let (status, _) = place.ask("DELETE", &path, "", Value::Null).await;
    assert_eq!(status, 200);
    assert!(place.rows("ex").iter().all(|(_, count)| *count == 0));
    assert_eq!(place.rows("me"), before);
    let profiles = place.root.join("data/profiles");
    assert!(!profiles.join(derive_profile("ex")).exists());
    let notices = std::fs::read_to_string(place.root.join("data/data/notices.json")).unwrap();
    assert!(!notices.contains("et5") && notices.contains("es9") && notices.contains("all"));

    let path = format!("/api/earlier-accounts/{}", find(true));
    let (status, body) = place.ask("DELETE", &path, "", Value::Null).await;
    assert_eq!((status, &body["accounts"]), (200, &json!([])));
    let own = profiles.join(derive_profile("me"));
    assert!(!own.join("l90").exists() && own.join("es9/vehicle-photos/left.jpg").exists());
    let es9 = vehicle_key(&derive_profile("me"), "es9");
    let (_, body) = place.ask("GET", "/api/drives", &es9, Value::Null).await;
    assert_eq!(body["drives"].as_array().unwrap().len(), 1);
    for (table, count) in place.rows("me") {
        assert!(count > 0, "{table} lost what the NIO account needs");
    }
}

#[tokio::test]
async fn records_of_an_earlier_account_can_be_seen_again() {
    let me = account("me", "nio", "es9");
    let place = Installation::new(&[me], |data, store| {
        fill(data, store, "ex", "onvo", "l90");
        // From before the name and the brand of a car were kept.
        fill(data, store, "old", "nio", "es8");
        let sql = "DELETE FROM vehicle_documents WHERE name = 'companion' AND vehicle_id = 'es8'";
        store.connection().execute(sql, []).unwrap();
        // The token in the settings is no account.
        let sql = "INSERT INTO orders VALUES ('default', '1', 1, '{}', 1)";
        store.connection().execute(sql, []).unwrap();
    });
    let l90 = vehicle_key(&derive_profile("ex"), "l90");
    let (status, _) = place.ask("GET", "/api/drives", &l90, Value::Null).await;
    assert_eq!(status, 409, "not shown before the owner wants it");

    let earlier = place.earlier().await;
    assert_eq!(earlier.len(), 2);
    let find = |brands: Value| {
        let found = earlier.iter().find(|account| account["brands"] == brands);
        format!(
            "/api/earlier-accounts/{}",
            found.unwrap()["key"].as_str().unwrap()
        )
    };
    let (status, _) = place
        .ask("POST", &find(json!(["onvo"])), "", json!({}))
        .await;
    assert_eq!(status, 200);
    let (_, body) = place.ask("GET", "/api/drives", &l90, Value::Null).await;
    assert_eq!(body["drives"].as_array().unwrap().len(), 1);

    // Nobody but the owner knows what this one was.
    let path = find(json!([]));
    let (status, _) = place.ask("POST", &path, "", json!({})).await;
    assert_eq!(status, 400);
    let (status, body) = place.ask("POST", &path, "", json!({"brand": "nio"})).await;
    assert_eq!((status, &body["accounts"]), (200, &json!([])));
    let (_, body) = place.ask("GET", "/api/session", "", Value::Null).await;
    let former = vehicle_key(&derive_profile("old"), "es8");
    assert_eq!(body["session"]["companions"][0]["key"], former);
    let unbound = body["accounts"].as_array().unwrap().iter();
    assert_eq!(unbound.filter(|a| a["unbound"] == true).count(), 2);
}

/// The ES9 was in the account of `ex` first and is in the one of `me` now; its records stayed where
/// they were. `ex` also had an ET5 of its own.
fn handed_on() -> Installation {
    let mut ex = account("ex", "nio", "es9");
    ex.login.cars = serde_json::from_value(json!([
        {"id": "es9", "name": "es9"}, {"id": "et5", "name": "et5"}
    ]))
    .unwrap();
    Installation::new(&[ex, account("me", "nio", "es9")], |data, store| {
        fill(data, store, "ex", "nio", "et5");
        store
            .connection()
            .execute("DELETE FROM checkin_records", [])
            .unwrap();
        store
            .connection()
            .execute("DELETE FROM orders", [])
            .unwrap();
        fill(data, store, "ex", "nio", "es9");
        let order = r#"{"vehicleId":"et5"}"#;
        let row = (derive_profile("ex"), "et5-order", order);
        let sql = "INSERT INTO orders VALUES (?1, ?2, 1, ?3, 1)";
        store.connection().execute(sql, row).unwrap();
        for bills in ["battery_rent", "swap_payments"] {
            let bills_of = derive_profile("ex");
            store
                .write_document(&bills_of, "default", bills, Some(&json!({})), AT)
                .unwrap();
        }
    })
}

#[tokio::test]
async fn deleting_an_earlier_account_spares_the_car_another_account_goes_on_with() {
    let place = handed_on();
    let ex = derive_profile("ex");
    let key = vehicle_key(&ex, "es9");
    let (_, body) = place.ask("GET", "/api/drives", &key, Value::Null).await;
    assert_eq!(body["drives"].as_array().unwrap().len(), 1);
    place.forget("ex").await;

    // The car is still there under the same key, with all its trips.
    let (_, session) = place.ask("GET", "/api/session", "", Value::Null).await;
    let cars = session["session"]["vehicles"].as_array().unwrap();
    assert_eq!(cars.len(), 1);
    assert_eq!(
        (&cars[0]["id"], &cars[0]["key"]),
        (&json!("es9"), &json!(key))
    );

    // It is not among what can be deleted.
    let earlier = place.earlier().await;
    assert_eq!(earlier.len(), 1);
    let listed = earlier[0]["cars"].as_array().unwrap().iter();
    let listed: Vec<_> = listed.map(|car| car["name"].as_str().unwrap()).collect();
    assert_eq!(listed, ["ex 的 et5"]);

    let before = place.about("es9");
    assert!(before.len() > 18, "{before:?}");
    assert!(!place.about("et5").is_empty());
    let path = format!(
        "/api/earlier-accounts/{}",
        earlier[0]["key"].as_str().unwrap()
    );
    let (status, body) = place.ask("DELETE", &path, "", Value::Null).await;
    assert_eq!((status, &body["accounts"]), (200, &json!([])));

    // Not a single row of the ES9 is gone, nor its files, nor the bills that name it.
    assert_eq!(place.about("es9"), before);
    let own = place.root.join("data/profiles").join(&ex);
    assert!(own.join("es9/vehicle-photos/left.jpg").exists());
    for bills in ["battery_rent", "swap_payments"] {
        let kept = place.store.read_document(&ex, "default", bills).unwrap();
        assert!(kept.is_some(), "{bills}");
    }
    let (status, body) = place.ask("GET", "/api/drives", &key, Value::Null).await;
    assert_eq!((status, body["drives"].as_array().unwrap().len()), (200, 1));

    // Everything else of that account is gone.
    assert!(place.about("et5").is_empty());
    assert!(!own.join("et5").exists() && !own.join("card-layout.json").exists());
    let sql = "SELECT COUNT(*) FROM checkin_records WHERE profile = ?1";
    let rows = place
        .store
        .connection()
        .query_row(sql, [&ex], |row| row.get(0));
    assert_eq!(rows, Ok(0));
}

#[tokio::test]
async fn the_records_can_be_deleted_once_no_account_has_the_car_any_more() {
    let place = handed_on();
    place.forget("ex").await;
    place.forget("me").await;
    let earlier = place.earlier().await;
    let holds = |account: &&Value| {
        let mut cars = account["cars"].as_array().unwrap().iter();
        cars.any(|car| car["name"] == "ex 的 es9")
    };
    let with_es9 = earlier.iter().find(holds).expect("found with its records");
    let path = format!(
        "/api/earlier-accounts/{}",
        with_es9["key"].as_str().unwrap()
    );
    let (status, _) = place.ask("DELETE", &path, "", Value::Null).await;
    assert_eq!(status, 200);
    assert!(place.about("es9").is_empty());
    let own = place.root.join("data/profiles").join(derive_profile("ex"));
    assert!(!own.exists());
}
