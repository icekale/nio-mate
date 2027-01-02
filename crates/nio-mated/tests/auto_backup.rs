//! The whole way with the real program: one installation backs up to a folder and to a WebDAV
//! server, and a new one gets everything back from there. The same with an S3 bucket.

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PASSWORD: &str = "备份密码 12345";

/// Files and folders of a WebDAV server that wants a login.
#[derive(Default)]
struct Dav {
    folders: Vec<String>,
    files: BTreeMap<String, Vec<u8>>,
}

async fn dav(store: Arc<Mutex<Dav>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    // me:secret
    if parts.headers.get("authorization").map(|v| v.as_bytes()) != Some(b"Basic bWU6c2VjcmV0") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let path = parts.uri.path().to_string();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let mut store = store.lock().unwrap();
    let parent = |path: &str| {
        let path = path.trim_end_matches('/');
        path[..=path.rfind('/').unwrap()].to_string()
    };
    match parts.method.as_str() {
        "PROPFIND" if store.folders.contains(&path) => {
            let files = store.files.iter().filter(|(name, _)| parent(name) == path);
            let files = files.map(|(name, bytes)| {
                let size = bytes.len();
                format!("<d:response><d:href>{name}</d:href><d:propstat><d:prop><d:getcontentlength>{size}</d:getcontentlength></d:prop></d:propstat></d:response>")
            });
            let files: String = files.collect();
            let text = format!("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{path}</d:href></d:response>{files}</d:multistatus>");
            (StatusCode::MULTI_STATUS, text).into_response()
        }
        "MKCOL" if store.folders.contains(&parent(&path)) => {
            store.folders.push(path);
            StatusCode::CREATED.into_response()
        }
        "PUT" if store.folders.contains(&parent(&path)) => {
            store.files.insert(path, body.to_vec());
            StatusCode::CREATED.into_response()
        }
        "GET" => match store.files.get(&path) {
            Some(bytes) => Body::from(bytes.clone()).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "DELETE" => match store.files.remove(&path) {
            Some(_) => StatusCode::NO_CONTENT.into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

struct Installation {
    url: String,
    process: Child,
}

impl Installation {
    /// Docker keeps the settings with the account, the Mac app next to its data.
    async fn start(root: &Path, mac: bool) -> Self {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let mut program = Command::new(env!("CARGO_BIN_EXE_nio-mated"));
        program
            .env_remove("NIO_ENV_FILE")
            .env("NIO_FETCH_ENABLED", "0")
            .env("NIO_BIND_HOST", "127.0.0.1")
            .env("NIO_PORT", port.to_string())
            .env("NIO_DATA_DIR", root.join("data"))
            .env("NIO_KEYS_DIR", root.join("keys"))
            .env("NIO_WEB_DIR", root)
            .stdout(Stdio::null());
        if mac {
            program.env("NIO_ENV_FILE", root.join("data/config.env"));
        }
        let this = Self {
            process: program.spawn().unwrap(),
            url: format!("http://127.0.0.1:{port}"),
        };
        this.until("it answers", |_| true).await;
        this
    }

    async fn ask(&self, input: Value) -> Value {
        let request = reqwest::Client::new().post(format!("{}/api/auto-backup", self.url));
        let request = request.header("origin", &self.url).json(&input);
        request.send().await.unwrap().json().await.unwrap()
    }

    /// Waits for this state of the backup.
    async fn until(&self, what: &str, reached: impl Fn(&Value) -> bool) -> Value {
        let mut last = Value::Null;
        for _ in 0..600 {
            if let Ok(answer) = reqwest::get(format!("{}/api/auto-backup", self.url)).await {
                last = answer.json::<Value>().await.unwrap()["backup"].take();
                if reached(&last) {
                    return last;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never: {what}, last {last}");
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn put(root: &Path, name: &str, text: &str) {
    let file = root.join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn soc_of(root: &Path, car: &str) -> Option<f64> {
    let store = Store::open_data_dir(&root.join("data/data")).unwrap();
    let soc = "SELECT soc FROM positions WHERE vehicle_id = ?1";
    let found = store
        .connection()
        .query_row(soc, [car], |row| row.get::<_, f64>(0));
    found.ok()
}

fn record(root: &Path, car: &str, soc: f64) {
    let store = Store::open_data_dir(&root.join("data/data")).unwrap();
    let position = serde_json::from_value(json!({
        "profile": "default", "vehicleId": car, "ts": 1_800_000_000_000_i64, "soc": soc,
    }));
    store.record_vehicle_log(&position.unwrap()).unwrap();
}

#[tokio::test]
async fn a_new_installation_gets_everything_back() {
    let server = Arc::new(Mutex::new(Dav {
        folders: vec!["/dav/".to_string()],
        ..Default::default()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/dav/car/nio-mate", listener.local_addr().unwrap());
    let files = server.clone();
    let app = axum::Router::new().fallback(move |request| dav(files.clone(), request));
    tokio::spawn(async move { axum::serve(listener, app).await });

    let root = std::env::temp_dir().join(format!("nio-auto-backup-{}", nio_auth::random_uuid()));
    let (nas, mac, folder) = (
        root.join("nas"),
        root.join("mac"),
        root.join("disk/backups"),
    );
    record(&nas, "old-car", 66.0);
    put(
        &nas,
        "data/profiles/default/config.env",
        "NIO_ALERT_LOW_SOC=33\n",
    );
    put(
        &nas,
        "data/profiles/default/old-car/vehicle-photos/side.png",
        "photo",
    );
    put(&nas, "data/terrain/N36.bin", "downloaded again");
    let old = Installation::start(&nas, false).await;
    // Nobody could sign in to the new installation with the account of the old one.
    put(&nas, "data/owner.json", "of the old one");
    // Nor should an assistant go on reading there with a key for the old one.
    put(&nas, "data/reader.json", "of the old one");

    let webdav = json!({"kind": "webdav", "url": url, "user": "me", "password": "secret"});
    let with = |place: &Value, more: Value| {
        let mut input = place.clone();
        let more = more.as_object().unwrap().clone();
        input.as_object_mut().unwrap().extend(more);
        input
    };
    let refused = old.ask(with(&webdav, json!({"action": "save"}))).await;
    assert!(refused["error"].as_str().unwrap().contains("备份密码"));
    let set = json!({"action": "password", "password": PASSWORD});
    assert_eq!(old.ask(set).await["backup"]["hasPassword"], true);
    let inside = json!({"action": "save", "kind": "folder", "path": nas.join("data/backups")});
    assert_eq!(old.ask(inside).await["ok"], false, "inside the data itself");
    let wrong = with(&webdav, json!({"action": "save", "password": "wrong"}));
    let wrong = old.ask(wrong).await;
    assert!(wrong["error"].as_str().unwrap().contains("账号或密码不对"));

    let disk = json!({"action": "save", "kind": "folder", "path": folder});
    assert_eq!(old.ask(disk).await["ok"], true);
    let kept = |place: &'static str| move |state: &Value| state[place]["doneAt"] != 0;
    old.until("a backup in the folder", kept("folder")).await;
    old.until("it is idle", |state| state["running"].is_null())
        .await;
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

    // Too many of its own, and files of others next to them.
    let own = old.until("a name", |_| true).await["own"].clone();
    {
        let mut server = server.lock().unwrap();
        server.folders.push("/dav/car/".to_string());
        server.folders.push("/dav/car/nio-mate/".to_string());
        for (own, day) in (0..31)
            .map(|day| (own.as_str().unwrap(), day))
            .chain([("ffffff", 0)])
        {
            let name = format!(
                "/dav/car/nio-mate/nio-mate-{own}-202001{:02}-040000.nmb",
                day + 1
            );
            server.files.insert(name, b"old".to_vec());
        }
        server
            .files
            .insert("/dav/car/nio-mate/holiday.jpg".into(), b"x".to_vec());
    }
    let saved = old.ask(with(&webdav, json!({"action": "save"}))).await;
    assert_eq!(saved["ok"], true, "{saved}");
    assert!(!saved.to_string().contains("secret"));
    old.until("a backup on the server", kept("webdav")).await;
    {
        let server = server.lock().unwrap();
        assert_eq!(server.files.len(), 30 + 2, "30 of its own, the others stay");
        for bytes in server.files.values() {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("old-car") && !text.contains("SQLite"));
        }
    }

    record(&mac, "new-car", 12.0);
    let new = Installation::start(&mac, true).await;
    let process = new.process.id();
    let found = new.ask(with(&webdav, json!({"action": "list"}))).await;
    let latest = found["backup"][0].clone();
    assert_eq!(latest["own"], false);
    let restore = |password: &str| {
        let chosen =
            json!({"action": "restore", "name": latest["name"], "backupPassword": password});
        with(&webdav, chosen)
    };
    assert_eq!(new.ask(restore("not this one")).await["ok"], true);
    let failed = new
        .until("a refusal", |state| state["restoreError"] != "")
        .await;
    assert!(failed["restoreError"]
        .as_str()
        .unwrap()
        .contains("密码不对"));
    assert_eq!(soc_of(&mac, "new-car"), Some(12.0), "nothing changed");

    assert_eq!(new.ask(restore(PASSWORD)).await["ok"], true);
    let state = new.until("the restore", |state| !state["restored"].is_null());
    let state = state.await;
    assert_eq!(new.process.id(), process);
    assert_eq!(soc_of(&mac, "old-car"), Some(66.0));
    assert_eq!(soc_of(&mac, "new-car"), None);
    let read = |name: &str| std::fs::read_to_string(mac.join(name)).unwrap();
    assert_eq!(read("data/config.env"), "NIO_ALERT_LOW_SOC=33\n");
    assert_eq!(
        read("data/profiles/default/old-car/vehicle-photos/side.png"),
        "photo"
    );
    let key = |root: &Path| std::fs::read(root.join("keys/session.key")).unwrap();
    assert_eq!(key(&mac), key(&nas));
    assert!(!mac.join("data/terrain").exists());
    assert!(!mac.join("data/owner.json").exists());
    assert!(!mac.join("data/reader.json").exists());
    assert!(mac
        .join("data/before-restore/files/data/nio-mate.db")
        .exists());
    assert_eq!(state["webdav"]["on"], true, "goes on backing up there");
    assert_ne!(state["own"], own, "apart from the old installation");
    drop((old, new));
    std::fs::remove_dir_all(root).unwrap();
}

/// A bucket called `car` that gives its listing out in pages of 20.
async fn s3(files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let refuse = |status: StatusCode, code: &str| {
        (status, format!("<Error><Code>{code}</Code></Error>")).into_response()
    };
    let proof = parts.headers.get("authorization");
    let proof = proof.and_then(|value| value.to_str().ok()).unwrap_or("");
    if !proof.starts_with("AWS4-HMAC-SHA256 Credential=me/") || !proof.contains("/cn-test/s3/") {
        return refuse(StatusCode::FORBIDDEN, "InvalidAccessKeyId");
    }
    let Some(name) = parts.uri.path().strip_prefix("/car/") else {
        return refuse(StatusCode::NOT_FOUND, "NoSuchBucket");
    };
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let mut files = files.lock().unwrap();
    match parts.method.as_str() {
        "GET" if name.is_empty() => {
            let query = parts.uri.query().unwrap();
            let token = query.strip_prefix("continuation-token=");
            let from = token.map_or(0, |rest| {
                let (from, _) = rest.split_once("%2F%2B%3D&list-type=2&").unwrap();
                from.parse().unwrap()
            });
            let page = files.iter().skip(from).take(20).map(|(name, bytes)| {
                let size = bytes.len();
                format!("<Contents><Key>{name}</Key><Size>{size}</Size></Contents>")
            });
            let page: String = page.collect();
            let next = match from + 20 < files.len() {
                true => format!(
                    "<NextContinuationToken>{}/+=</NextContinuationToken>",
                    from + 20
                ),
                false => String::new(),
            };
            format!("<ListBucketResult>{page}{next}</ListBucketResult>").into_response()
        }
        "GET" => match files.get(name) {
            Some(bytes) => Body::from(bytes.clone()).into_response(),
            None => refuse(StatusCode::NOT_FOUND, "NoSuchKey"),
        },
        "PUT" => {
            files.insert(name.to_string(), body.to_vec());
            StatusCode::OK.into_response()
        }
        "DELETE" => {
            files.remove(name);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

#[tokio::test]
async fn a_bucket_keeps_backups_too() {
    let files = Arc::new(Mutex::new(BTreeMap::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let kept = files.clone();
    let app = axum::Router::new().fallback(move |request| s3(kept.clone(), request));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let ask = |action: &str, bucket: &str, password: &str| {
        json!({"action": action, "kind": "s3", "url": format!("{server}/{bucket}"),
            "region": "cn-test", "user": "me", "password": password})
    };

    let root = std::env::temp_dir().join(format!("nio-s3-backup-{}", nio_auth::random_uuid()));
    let (nas, mac) = (root.join("nas"), root.join("mac"));
    record(&nas, "old-car", 66.0);
    let old = Installation::start(&nas, false).await;
    old.ask(json!({"action": "password", "password": PASSWORD}))
        .await;
    let wrong = old.ask(ask("save", "other", "secret")).await;
    assert!(wrong["error"].as_str().unwrap().contains("没有这个存储桶"));
    assert_eq!(old.ask(ask("save", "car", "secret")).await["ok"], true);
    let first = old
        .until("a backup", |state| state["s3"]["doneAt"] != 0)
        .await;
    old.until("it is idle", |state| state["running"].is_null())
        .await;
    assert!(!first.to_string().contains("secret"));
    {
        let mut files = files.lock().unwrap();
        for (own, day) in (1..=31)
            .map(|day| (first["own"].as_str().unwrap(), day))
            .chain([("ffffff", 1)])
        {
            files.insert(
                format!("nio-mate-{own}-202001{day:02}-040000.nmb"),
                b"old".to_vec(),
            );
        }
    }
    // The saved secret goes on being used.
    assert_eq!(old.ask(ask("save", "car", "")).await["ok"], true);
    old.until("the second backup", |state| {
        state["running"].is_null() && state["s3"]["doneAt"] != first["s3"]["doneAt"]
    })
    .await;
    assert_eq!(files.lock().unwrap().len(), 30 + 1, "the other one stays");

    let new = Installation::start(&mac, true).await;
    let found = new.ask(ask("list", "car", "secret")).await;
    let mut restore = ask("restore", "car", "secret");
    restore["name"] = found["backup"][0]["name"].clone();
    restore["backupPassword"] = json!(PASSWORD);
    assert_eq!(new.ask(restore).await["ok"], true);
    let state = new
        .until("the restore", |state| !state["restored"].is_null())
        .await;
    assert_eq!(soc_of(&mac, "old-car"), Some(66.0));
    assert_eq!(state["s3"]["on"], true, "goes on backing up there");
    drop((old, new));
    std::fs::remove_dir_all(root).unwrap();
}
