use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::fetch_log::{append, clean_detail, read_logs, snapshot, MAX_LOGS, MAX_RAW};
use nio_mated::vehicle_alerts::{evaluate_and_dispatch, AlertConfig, DispatchOptions};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn temp_root(tag: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("nio-fetch-log-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn schedule() -> Value {
    json!({
        "vehicle": {"nextAt": null, "intervalSec": null, "detail": null},
        "change": {"nextAt": null, "intervalSec": null, "detail": null},
        "checkin": {"nextAt": null, "intervalSec": null, "detail": null},
        "stock_watch": {"nextAt": null, "intervalSec": null, "detail": null},
        "welfare": {"nextAt": null, "intervalSec": null, "detail": null},
    })
}

fn cleaned(detail: Value) -> Value {
    Value::Object(clean_detail(detail.as_object().unwrap()))
}

#[test]
fn logins_never_get_into_the_log() {
    let login = "abc.DEF-123";
    let out = cleaned(json!({
        "accessToken": login, "Authorization": 1, "password": login, "clientSecret": login,
        "cookie": [login], "BearerField": login,
        "said": format!("Authorization: bearer {login} tail, BeArEr\t{login}"),
        "harmless": "bearer",
        "inside": [{"apiToken": login, "kept": 1}],
        "apiRequest": {
            "method": "POST",
            "url": format!("https://example.test/api?sign={login}&x-key={login}&foo=2"),
            "body": format!("a=1&SIGN={login}&x_token={login}?{login} &keep=1"),
        },
        "rawResponse": {"Authorization": login, "said": format!("Bearer {login}"), "list": [1, 2]},
    }));
    assert!(!out.to_string().contains(login), "{out}");
    assert_eq!(
        out["said"],
        "Authorization: Bearer [redacted] tail, Bearer [redacted]"
    );
    assert_eq!(out["harmless"], "bearer");
    assert_eq!(
        out["inside"][0],
        json!({"apiToken": "[redacted]", "kept": 1})
    );
    let request = &out["apiRequest"];
    assert_eq!(request["method"], "POST");
    assert_eq!(
        request["url"],
        "https://example.test/api?sign=[redacted]&x-key=[redacted]&foo=2"
    );
    assert_eq!(
        request["body"],
        "a=1&SIGN=[redacted]&x_token=[redacted] &keep=1"
    );
    assert_eq!(out["rawResponse"]["list"], json!([1, 2]));
}

#[test]
fn notes_are_cut_short_and_answers_are_not() {
    let list: Vec<_> = (0..40).collect();
    let mut deep = json!("leaf");
    for _ in 0..70 {
        deep = json!([deep]);
    }
    let out = cleaned(json!({
        "list": list, "text": "中".repeat(3000), "deep": deep,
        "rawResponse": {"list": list, "text": "中".repeat(3000), "deep": deep},
    }));
    let size = |value: &Value| {
        let text = value["text"].as_str().unwrap().chars().count();
        (value["list"].as_array().unwrap().len(), text)
    };
    assert_eq!(size(&out), (30, 500));
    assert_eq!(size(&out["rawResponse"]), (40, 3000));
    // Reading the file must end somewhere, whatever NIO sends.
    for value in [&out["deep"], &out["rawResponse"]["deep"]] {
        assert!(value.to_string().contains("[truncated]"));
    }
    assert!(cleaned(json!({})).as_object().unwrap().is_empty());
}

#[test]
fn a_very_long_answer_shows_its_beginning() {
    // Quotes and backslashes take up twice the room once the answer is text inside the log.
    for fill in ["x", "\"", "\\", "中"] {
        let text = fill.repeat(900_000);
        let out = cleaned(json!({"rawResponse": {"text": text, "end": "Bearer secret"}}));
        let out = &out["rawResponse"];
        assert_eq!(out["_truncated"], true);
        assert!(out["originalSizeChars"].as_u64().unwrap() > 900_000);
        let size = out.to_string().chars().count();
        assert!((790_000..=800_000).contains(&size), "{fill}: {size}");
        assert!(out["preview"].as_str().unwrap().starts_with("{\"end\":"));
        assert!(!out["preview"].as_str().unwrap().contains("secret"));
    }
}

#[test]
fn append_persists_reloads_and_tolerates_missing_or_corrupt_files() {
    let root = temp_root("persist");
    assert!(read_logs(&root).is_empty());
    let entry_id = append(
        &root,
        "change",
        "success",
        "换电 · Bearer tok_secret",
        Some(&json!({"apiToken": "tok_value", "n": 1})),
    );
    assert!(!entry_id.is_empty());
    let persisted = read_json(&root.join("fetch-log.json"));
    let persisted = persisted.as_array().unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0]["id"], entry_id);
    assert_eq!(persisted[0]["slot"], "change");
    assert_eq!(persisted[0]["level"], "success");
    assert_eq!(persisted[0]["message"], "换电 · Bearer [redacted]");
    assert_eq!(persisted[0]["detail"]["apiToken"], "[redacted]");
    assert_eq!(persisted[0]["detail"]["n"], 1);
    assert!(persisted[0]["at"].as_i64().unwrap() > 0);

    // A second append (fresh read) keeps the first entry and adds the next.
    append(&root, "vehicle", "info", "提醒 · 电量低：10%", None);
    let persisted = read_json(&root.join("fetch-log.json"));
    let persisted = persisted.as_array().unwrap();
    assert_eq!(persisted.len(), 2);
    assert_eq!(persisted[1]["detail"], Value::Null);

    // Corrupt or non-array files are treated as empty.
    std::fs::write(root.join("fetch-log.json"), "{not-an-array").unwrap();
    assert!(read_logs(&root).is_empty());
    std::fs::write(root.join("fetch-log.json"), r#"{"not":"an array"}"#).unwrap();
    assert!(read_logs(&root).is_empty());
    append(&root, "welfare", "error", "福利检查失败", None);
    assert_eq!(read_logs(&root).len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn append_caps_at_max_logs_and_keeps_newest() {
    let root = temp_root("cap");
    for index in 0..(MAX_LOGS + 7) {
        append(&root, "vehicle", "info", &format!("entry-{index}"), None);
    }
    let logs = read_logs(&root);
    assert_eq!(logs.len(), MAX_LOGS);
    assert_eq!(logs[0]["message"], "entry-7");
    assert_eq!(
        logs[MAX_LOGS - 1]["message"],
        format!("entry-{}", MAX_LOGS + 6)
    );
    let snap = snapshot(&root, schedule(), json!({}), false);
    assert_eq!(snap["logCount"], MAX_LOGS);
    assert_eq!(
        snap["logs"].as_array().unwrap()[0]["message"],
        format!("entry-{}", MAX_LOGS + 6)
    );
    let ids: std::collections::HashSet<String> = logs
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), MAX_LOGS);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn snapshot_returns_node_shape_and_newest_first_logs() {
    let root = temp_root("snapshot");
    append(&root, "vehicle", "info", "first", None);
    append(&root, "change", "success", "second", None);
    let snap = snapshot(
        &root,
        schedule(),
        json!({"all": true, "vehicle": true, "change": false, "checkin": false, "stock_watch": false, "welfare": false}),
        false,
    );
    assert_eq!(snap["ok"], true);
    assert!(snap["at"].as_i64().unwrap() > 0);
    assert_eq!(snap["logCount"], 2);
    assert_eq!(snap["logLimit"], 500);
    for slot in ["vehicle", "change", "checkin", "stock_watch", "welfare"] {
        assert_eq!(snap["schedule"][slot]["nextAt"], Value::Null);
        assert_eq!(snap["schedule"][slot]["intervalSec"], Value::Null);
        assert_eq!(snap["schedule"][slot]["detail"], Value::Null);
    }
    assert_eq!(snap["running"]["all"], true);
    assert_eq!(snap["logs"][0]["message"], "second");
    assert_eq!(snap["logs"][1]["message"], "first");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn concurrent_appends_do_not_lose_entries() {
    let root = temp_root("concurrent");
    let threads: Vec<_> = (0..8)
        .map(|worker| {
            let dir = root.clone();
            std::thread::spawn(move || {
                for index in 0..10 {
                    append(&dir, "vehicle", "info", &format!("w{worker}-{index}"), None);
                }
            })
        })
        .collect();
    for handle in threads {
        handle.join().unwrap();
    }
    let logs = read_logs(&root);
    assert_eq!(logs.len(), 80);
    let ids: std::collections::HashSet<String> = logs
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 80);
    std::fs::remove_dir_all(root).unwrap();
}

struct WsFixture {
    root: PathBuf,
    base: PathBuf,
    ws: DaemonWorkspace,
}

fn ws_fixture(env_content: &str) -> WsFixture {
    let root = temp_root("ws");
    let base = root.join("data");
    std::fs::create_dir_all(&base).unwrap();
    let env_file = root.join("config.env");
    std::fs::write(&env_file, env_content).unwrap();
    let store = Store::open_file(&base.join("nio-mate.db")).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p", "v")),
        env_file,
        root.join("card-layout.json"),
        base.clone(),
    );
    WsFixture { root, base, ws }
}

impl Drop for WsFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn get_req(path: &str, scope: Option<WorkspaceScope>) -> WorkspaceRequest {
    WorkspaceRequest {
        method: "GET".into(),
        path: path.into(),
        query: String::new(),
        headers: vec![],
        body: vec![],
        scope,
    }
}

#[test]
fn http_routes_report_entries_and_schedules() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let f = ws_fixture("");
        append(&f.base, "stock_watch", "info", "库存 · 本地记录", None);

        let flags = nio_mated::workspace::triggers();
        flags
            .stock_watch_running
            .store(true, std::sync::atomic::Ordering::SeqCst);
        flags
            .stock_watch_next_at
            .store(1_900_000_000_000, std::sync::atomic::Ordering::SeqCst);
        flags
            .stock_watch_interval_sec
            .store(180, std::sync::atomic::Ordering::SeqCst);
        *flags.stock_watch_schedule_detail.lock().unwrap() = Some("换电券 + 驾享券".into());

        for path in ["/api/fetch-log", "/fetch-log"] {
            let res = f.ws.serve(get_req(path, None)).await;
            assert_eq!(res.status, 200);
            let body: Value = serde_json::from_slice(&res.body).unwrap();
            assert_eq!(body["ok"], true);
            assert_eq!(body["logLimit"], 500);
            assert_eq!(body["logCount"], 1);
            assert_eq!(body["logs"][0]["slot"], "stock_watch");
            assert_eq!(body["logs"][0]["message"], "库存 · 本地记录");
            assert_eq!(body["running"]["stock_watch"], true);
            assert_eq!(body["running"]["all"], true);
            assert_eq!(
                body["schedule"]["stock_watch"]["nextAt"],
                1_900_000_000_000i64
            );
            assert_eq!(body["schedule"]["stock_watch"]["intervalSec"], 180);
            assert_eq!(body["schedule"]["stock_watch"]["detail"], "换电券 + 驾享券");
            assert_eq!(
                body["schedule"]["vehicle"],
                json!({"nextAt": null, "intervalSec": null, "detail": null})
            );
        }

        flags
            .stock_watch_running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        flags
            .stock_watch_next_at
            .store(0, std::sync::atomic::Ordering::SeqCst);
        flags
            .stock_watch_interval_sec
            .store(0, std::sync::atomic::Ordering::SeqCst);
        flags.stock_watch_schedule_detail.lock().unwrap().take();
    });
}

#[test]
fn http_routes_resolve_scoped_vehicle_data_dir() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let f = ws_fixture("");
        let scoped = f.root.join("profiles/profile-1/vehicle-1");
        append(&scoped, "vehicle", "info", "scoped entry", None);
        append(&f.base, "vehicle", "info", "base entry", None);

        let scope = WorkspaceScope {
            profile: "profile-1".into(),
            vehicle_id: Some("vehicle-1".into()),
            cars: vec![],
            login: None,
            ..Default::default()
        };
        let res = f.ws.serve(get_req("/api/fetch-log", Some(scope))).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["logCount"], 1);
        assert_eq!(body["logs"][0]["message"], "scoped entry");

        let default_scope = WorkspaceScope {
            profile: "profile-1".into(),
            vehicle_id: None,
            cars: vec![],
            login: None,
            ..Default::default()
        };
        let default_dir = f.root.join("profiles/profile-1/default");
        append(
            &default_dir,
            "vehicle",
            "info",
            "default vehicle entry",
            None,
        );
        let res = f.ws.serve(get_req("/fetch-log", Some(default_scope))).await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["logs"][0]["message"], "default vehicle entry");

        // Unscoped workspaces read from their own data dir.
        let res = f.ws.serve(get_req("/api/fetch-log", None)).await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["logs"][0]["message"], "base entry");
    });
}

#[test]
fn vehicle_alert_dispatch_appends_fetch_log_entry() {
    let dir = temp_root("alerts");
    let payload = json!({
        "data": { "status": {
            "soc_status": {"soc": 10.0, "remaining_actual_range": 55.0, "charge_state": 0.0},
            "exterior_status": {"vehicle_state": 0.0},
            "door_status": {
                "vehicle_lock_status": 1.0,
                "door_ajar_front_left_status": 1,
                "engine_hood_ajar_status": 1,
                "tailgate_ajar_status": 1,
            },
            "tyre_status": {
                "front_left_wheel_press_bar": 2.5,
                "front_right_wheel_press_bar": 2.5,
                "rear_left_wheel_press_bar": 2.5,
                "rear_right_wheel_press_bar": 2.5,
                "front_left_wheel_temp": 40.0,
            },
        }}
    });
    let due = evaluate_and_dispatch(
        &dir,
        &payload,
        1_000,
        &AlertConfig::default(),
        &DispatchOptions::default(),
    );
    assert_eq!(due.len(), 1);
    let logs = read_json(&dir.join("fetch-log.json"));
    let logs = logs.as_array().unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0]["slot"], "vehicle");
    assert_eq!(logs[0]["level"], "info");
    assert_eq!(
        logs[0]["message"],
        "提醒 · 车辆电量偏低：当前电量 10%，实际续航 55 km"
    );
    assert_eq!(logs[0]["detail"], Value::Null);

    // Re-evaluating while the alert stays active does not append duplicates.
    evaluate_and_dispatch(
        &dir,
        &payload,
        2_000,
        &AlertConfig::default(),
        &DispatchOptions::default(),
    );
    assert_eq!(read_logs(&dir).len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_the_newest_answers_are_kept_whole() {
    let root = temp_root("answers");
    for n in 0..20 {
        let detail = json!({"kind": "vehicle", "socPercent": n, "rawResponse": {"n": n}});
        append(&root, "vehicle", "success", "read", Some(&detail));
    }
    let detail = json!({"kind": "stock_watch", "rawResponse": {"stock": 1}});
    append(&root, "stock_watch", "success", "stock", Some(&detail));

    let logs = read_logs(&root);
    let cars: Vec<_> = logs.iter().filter(|e| e["slot"] == "vehicle").collect();
    let whole = cars
        .iter()
        .filter(|e| e["detail"]["rawResponse"].is_object());
    assert_eq!(whole.count(), MAX_RAW);
    assert_eq!(cars[19]["detail"]["rawResponse"]["n"], 19);
    assert_eq!(cars[0]["detail"]["socPercent"], 0, "the rest stays");
    assert_eq!(cars[0]["detail"]["rawDropped"], true);
    assert_eq!(logs[20]["detail"]["rawResponse"]["stock"], 1);

    // The page about the tasks: the last entry of each.
    let brief = snapshot(&root, schedule(), json!({}), true);
    let shown = brief["logs"].as_array().unwrap();
    assert_eq!((shown.len(), brief["logCount"].clone()), (2, json!(21)));
    assert!(shown.iter().all(|entry| entry["detail"].is_null()));
    std::fs::remove_dir_all(root).unwrap();
}

/// A backup may bring anything that is a list.
#[test]
fn an_entry_that_is_no_entry_stops_nothing() {
    let root = temp_root("odd");
    std::fs::write(root.join("fetch-log.json"), r#"["old line", 7, null]"#).unwrap();
    append(&root, "vehicle", "success", "read", None);
    assert_eq!(read_logs(&root).len(), 4);
    for brief in [true, false] {
        let shown = snapshot(&root, schedule(), json!({}), brief);
        assert_eq!(shown["logs"][0]["message"], "read");
    }
    std::fs::remove_dir_all(root).unwrap();
}
