//! Settings routes served by the daemon itself, with the behaviour the Node service had.

use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

struct Fixture {
    root: PathBuf,
    ws: DaemonWorkspace,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-settings-{}", nio_auth::random_uuid()));
        let db = root.join("data");
        std::fs::create_dir_all(&db).unwrap();
        let ws = DaemonWorkspace::new_with_data_dir(
            Arc::new(StoreWorkspace::new(
                Store::open_data_dir(&db).unwrap(),
                "p1",
                "v1",
            )),
            root.join("config.env"),
            root.join("card-layout.json"),
            db,
        )
        .with_profiles_dir(Some(root.join("profiles")));
        Self { root, ws }
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let scope = WorkspaceScope {
            profile: "p1".into(),
            vehicle_id: Some("v1".into()),
            cars: vec![],
            login: None,
            ..Default::default()
        };
        let res = self
            .ws
            .serve(WorkspaceRequest {
                method: method.into(),
                path: path.into(),
                query: String::new(),
                headers: vec![],
                body: serde_json::to_vec(&body).unwrap(),
                scope: Some(scope),
            })
            .await;
        (res.status, serde_json::from_slice(&res.body).unwrap())
    }

    fn env_file(&self) -> PathBuf {
        self.root.join("profiles/p1/config.env")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn every_setting_in_the_contract_can_be_read_and_saved() {
    let f = Fixture::new();
    let schema: Value =
        serde_json::from_str(include_str!("../../../docs/contracts/env.schema.json")).unwrap();
    let (status, config) = f.call("GET", "/api/config", Value::Null).await;
    assert_eq!(status, 200);
    for section in ["vehicle", "change", "general", "map", "mqtt", "alerts"] {
        let expected: BTreeSet<&str> = schema["variables"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| {
                item["configSections"]
                    .as_array()
                    .is_some_and(|names| names.contains(&json!(section)))
            })
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        let served: BTreeSet<&str> = config[section]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(served, expected, "{section}");
    }

    let journey = json!({"NIO_JOURNEY_API_URL": "http://localhost/journey"});
    let (status, _) = f.call("PUT", "/api/config/vehicle", journey).await;
    assert_eq!(status, 200);
    let (_, config) = f.call("GET", "/api/config", Value::Null).await;
    assert_eq!(config["vehicle"]["NIO_JOURNEY_API_URL"], "••••••••");
    // The tray form may only change the tray setting.
    let (status, _) = f
        .call("PUT", "/api/config/tray", json!({"WEB_PORT": "1"}))
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn quoted_values_survive_saving_and_comments_are_kept() {
    let f = Fixture::new();
    std::fs::create_dir_all(f.env_file().parent().unwrap()).unwrap();
    std::fs::write(f.env_file(), "# mine\nNIO_CHANGE_API_MODE=raw\n").unwrap();
    let request_body = r#"{"path":"a\\b","note":"x, y"}"#;
    let update = json!({"NIO_CHANGE_API_BODY": request_body, "NIO_CHANGE_API_MODE": "params"});
    let (status, _) = f.call("PUT", "/api/config/change", update).await;
    assert_eq!(status, 200);

    let env = nio_mated::change::job_env(&f.env_file());
    assert_eq!(env["NIO_CHANGE_API_BODY"], request_body);
    assert_eq!(env["NIO_CHANGE_API_MODE"], "params");
    let text = std::fs::read_to_string(f.env_file()).unwrap();
    assert!(text.starts_with("# mine\nNIO_CHANGE_API_MODE=params\n"));
}

#[tokio::test]
async fn saving_one_setting_never_drops_the_others() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    std::fs::create_dir_all(f.env_file().parent().unwrap()).unwrap();
    // A comment written in GBK by another editor.
    let before = b"NIO_NOTIFY_WEBHOOK=https://example.com/hook\n# \xb1\xb8\xd7\xa2\n";
    std::fs::write(f.env_file(), before).unwrap();
    let quiet = json!({"NIO_ALERT_QUIET": "23:00-07:00"});
    let (status, _) = f.call("PUT", "/api/config/alerts", quiet.clone()).await;
    assert_eq!(status, 200);
    let after = [before.as_slice(), b"NIO_ALERT_QUIET=23:00-07:00\n"].concat();
    assert_eq!(std::fs::read(f.env_file()).unwrap(), after);
    let env = nio_mated::change::job_env(&f.env_file());
    assert_eq!(env["NIO_NOTIFY_WEBHOOK"], "https://example.com/hook");

    // Without permission to read it, there is no telling what else is in there.
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(f.env_file(), mode(0o200)).unwrap();
    let (status, answer) = f.call("PUT", "/api/config/alerts", quiet).await;
    assert_eq!(status, 500);
    assert!(answer["error"].as_str().unwrap().contains("没有保存"));
    std::fs::set_permissions(f.env_file(), mode(0o600)).unwrap();
    assert_eq!(std::fs::read(f.env_file()).unwrap(), after);
}

#[tokio::test]
async fn card_layout_belongs_to_the_account() {
    let f = Fixture::new();
    std::fs::write(f.root.join("card-layout.json"), r#"{"order":["old"]}"#).unwrap();
    let (_, layout) = f.call("GET", "/api/card-layout", Value::Null).await;
    assert_eq!(layout["order"][0], "old");

    let (status, _) = f
        .call("PUT", "/api/card-layout", json!({"order": ["new"]}))
        .await;
    assert_eq!(status, 200);
    let saved = f.root.join("profiles/p1/card-layout.json");
    assert!(std::fs::read_to_string(saved).unwrap().contains("new"));
    let (_, layout) = f.call("GET", "/api/card-layout", Value::Null).await;
    assert_eq!(layout["order"][0], "new");
    let (_, backup) = f.call("GET", "/api/backup", Value::Null).await;
    assert_eq!(backup["files"]["card-layout.json"]["order"][0], "new");
    let (_, storage) = f.call("GET", "/api/storage-files", Value::Null).await;
    let files = storage["files"].as_array().unwrap();
    let vehicle = files.iter().find(|file| file["id"] == "vehicle.json");
    assert_eq!(vehicle.unwrap()["label"], "最新车况");
}
