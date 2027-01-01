use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::fetch_log::{
    append, read_logs, sanitize_detail, sanitize_detail_value, sanitize_log_message,
    sanitize_raw_payload, snapshot, MAX_LOGS, MAX_RAW,
};
use nio_mated::vehicle_alerts::{evaluate_and_dispatch, AlertConfig, DispatchOptions};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Map, Value};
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

#[test]
fn sanitize_log_message_redacts_bearer_and_caps_at_500() {
    assert_eq!(
        sanitize_log_message("Authorization: bearer tok_secret_123 tail"),
        "Authorization: Bearer [redacted] tail"
    );
    assert_eq!(
        sanitize_log_message("a Bearer x b BeArEr y"),
        "a Bearer [redacted] b Bearer [redacted]"
    );
    let long = format!("{}{}", "x".repeat(600), "Bearer tok");
    let sanitized = sanitize_log_message(&long);
    assert_eq!(sanitized.chars().count(), 500);
    assert!(!sanitized.contains("Bearer tok"));
}

#[test]
fn sanitize_detail_value_applies_caps_redaction_and_depth() {
    let mut nested = json!(0);
    for _ in 0..12 {
        nested = json!({"level": nested});
    }
    let value = json!({
        "items": (0..40).collect::<Vec<_>>(),
        "long": "y".repeat(3000),
        "bearer": "Bearer tok_abc",
        "accessToken": "tok_value",
        "Authorization": "Bearer tok_header",
        "password": "pw",
        "clientSecret": "s",
        "cookie": "c",
        "BearerField": "b",
        "safe": {"keep": 1},
        "nested": nested,
    });
    let out = sanitize_detail_value(&value, 0);
    assert_eq!(out["items"].as_array().unwrap().len(), 30);
    assert!(out["long"].as_str().unwrap().chars().count() <= 500);
    assert_eq!(out["bearer"], "[redacted]");
    assert_eq!(out["accessToken"], "[redacted]");
    assert_eq!(out["Authorization"], "[redacted]");
    assert_eq!(out["password"], "[redacted]");
    assert_eq!(out["clientSecret"], "[redacted]");
    assert_eq!(out["cookie"], "[redacted]");
    assert_eq!(out["BearerField"], "[redacted]");
    assert_eq!(out["safe"]["keep"], 1);
    let mut cursor = &out["nested"];
    for _ in 0..8 {
        cursor = &cursor["level"];
    }
    assert_eq!(cursor, "[truncated]");
    assert_eq!(
        sanitize_detail_value(&json!("x"), 9),
        Value::String("[truncated]".to_string())
    );
}

#[test]
fn sanitize_raw_payload_redacts_and_truncates_within_cap() {
    let small = json!({
        "token": "tok",
        "header": "Bearer tok_small",
        "list": [1, 2, 3],
    });
    let sanitized = sanitize_raw_payload(&small);
    assert_eq!(sanitized["token"], "[redacted]");
    assert_eq!(sanitized["header"], "Bearer [redacted]");
    assert_eq!(sanitized["list"], json!([1, 2, 3]));

    let mut deep = json!("leaf");
    for _ in 0..70 {
        deep = json!([deep]);
    }
    let depth_out = sanitize_raw_payload(&deep);
    assert!(depth_out.to_string().contains("[max depth exceeded]"));

    let big = json!({"blob": format!("{}{}", "x".repeat(900_000), " Bearer tok_big")});
    let truncated = sanitize_raw_payload(&big);
    assert_eq!(truncated["_truncated"], true);
    let original = truncated["originalSizeChars"].as_u64().unwrap();
    assert!(original > 800_000);
    assert!(truncated["message"].as_str().unwrap().contains("截断预览"));
    let preview = truncated["preview"].as_str().unwrap();
    assert!(!preview.contains("Bearer tok_big"));
    let serialized = serde_json::to_string(&truncated).unwrap();
    assert!(serialized.chars().count() <= 800_000);
}

#[test]
fn sanitize_detail_handles_api_request_and_raw_response() {
    let detail = json!({
        "kind": "stock_watch",
        "apiRequest": {
            "method": "POST",
            "url": "https://example.test/api?sign=abc&access_token=xyz&apikey=key1&foo=2",
            "body": "a=1&sign=bodySign&x_token=bodyTok&keep=1",
        },
        "rawResponse": {"Authorization": "Bearer tok_raw", "ok": true},
        "tokenField": "secret",
    });
    let out = sanitize_detail(detail.as_object().unwrap());
    assert_eq!(out["tokenField"], "[redacted]");
    let request = &out["apiRequest"];
    assert_eq!(request["method"], "POST");
    assert_eq!(
        request["url"],
        "https://example.test/api?sign=[redacted]&access_token=[redacted]&apikey=[redacted]&foo=2"
    );
    assert_eq!(
        request["body"],
        "a=1&sign=[redacted]&x_token=[redacted]&keep=1"
    );
    assert_eq!(out["rawResponse"]["Authorization"], "[redacted]");
    assert_eq!(out["rawResponse"]["ok"], true);

    let fallback = json!({"apiRequest": {"url": "/x", "bodyPreview": "?key=abc"}});
    let out = sanitize_detail(fallback.as_object().unwrap());
    assert_eq!(out["apiRequest"]["method"], "GET");
    assert_eq!(out["apiRequest"]["body"], "?key=[redacted]");

    let none = Map::new();
    let out = sanitize_detail(&none);
    assert!(out.is_empty());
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
